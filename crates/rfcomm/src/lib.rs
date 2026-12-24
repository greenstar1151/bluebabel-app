//! Paired-device enumeration, service discovery and RFCOMM streams.
//!
//! Each supported system has a backend with the same surface: `bluetooth_authorization`,
//! `paired_devices`, `Discovery` and `Channel`. A discovery and a channel work in the
//! background. Each signals activity, and the caller then polls it for its result or its
//! events.
//!
//! On macOS the native handles belong to the main thread and require its run loop to
//! run. On Windows and Linux a discovery and a channel each work on threads of their own
//! and can be used from any thread.

use std::fmt;
use std::io;
use uuid::Uuid;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(not(target_os = "macos"), test))]
mod sdp;
#[cfg(any(target_os = "linux", test))]
mod sdp_search;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "linux")]
pub use linux::{Channel, Discovery, bluetooth_authorization, paired_devices};
#[cfg(target_os = "macos")]
pub use macos::{Channel, Discovery, bluetooth_authorization, paired_devices};
#[cfg(target_os = "windows")]
pub use windows::{Channel, Discovery, bluetooth_authorization, paired_devices};

/// Whether the system lets this app use Bluetooth, read without prompting the user.
///
/// Windows and Linux ask for no consent per app, so their backends always report
/// `Allowed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BluetoothAuthorization {
    NotDetermined,
    Allowed,
    Denied,
    Restricted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDevice {
    pub address: String,
    /// Empty when the system has no cached name.
    pub name: String,
    /// Bluetooth Class of Device when available (`None` for LE-only or unclassified devices).
    pub class_of_device: Option<u32>,
}

impl PairedDevice {
    /// Returns whether Bluetooth Class of Device identifies an Audio/Video device (major class 4).
    pub fn is_audio_device(&self) -> bool {
        self.class_of_device
            .is_some_and(|cod| (cod >> 8) & 0x1f == 0x04)
    }

    /// Returns whether an audio device's minor class identifies a loudspeaker (minor class 5).
    pub fn is_speaker(&self) -> bool {
        self.is_audio_device()
            && self
                .class_of_device
                .is_some_and(|cod| (cod >> 2) & 0x3f == 5)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceDiscovery {
    pub source: DiscoverySource,
    /// Advertised service classes and their RFCOMM channels from the same device.
    pub services: Vec<(Uuid, u8)>,
    /// Vendor ID source, vendor ID and product ID from the Device ID profile.
    pub pnp: Option<(u16, u16, u16)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DiscoverySource {
    #[default]
    Fresh,
    /// The service records the system has stored, read after a device that was reached
    /// did not answer the query in time. Only the macOS backend reports it. Windows
    /// gives the same failure for an absent device, and keeps stored records for it too.
    /// On Linux an ordinary user cannot read the stored records.
    CachedAfterTimeout,
}

impl ServiceDiscovery {
    /// A service may appear in multiple records. They must agree on one usable channel.
    pub fn channel_for(&self, service: Uuid) -> Result<u8, Error> {
        let mut usable = self.services.iter().filter_map(|&(uuid, channel)| {
            (uuid == service && (1..=30).contains(&channel)).then_some(channel)
        });
        let first = usable.next().ok_or(Error::InvalidChannel)?;
        if usable.all(|channel| channel == first) {
            Ok(first)
        } else {
            Err(Error::InvalidChannel)
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ChannelEvent {
    Opened,
    Data(Vec<u8>),
    /// The preceding write completed and another chunk can be submitted.
    Writable,
    /// Zero is a disconnect without an error. Other values carry the native error.
    Closed(i32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    WrongThread,
    InvalidAddress,
    InvalidChannel,
    Unavailable,
    Platform(i32),
    ConnectDevice(i32),
    ReadServices(i32),
    Closed,
    WouldBlock,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongThread => f.write_str("Bluetooth access requires the main thread"),
            Self::InvalidAddress => f.write_str("invalid Bluetooth device address"),
            Self::InvalidChannel => f.write_str("expected one usable RFCOMM channel"),
            Self::Unavailable => f.write_str("Bluetooth device or service unavailable"),
            Self::Platform(code) => {
                write!(f, "Bluetooth operation failed ({})", NativeCode(*code))
            }
            Self::ConnectDevice(code) => write!(
                f,
                "Could not connect to the Bluetooth device ({})",
                NativeCode(*code)
            ),
            Self::ReadServices(code) => write!(
                f,
                "Could not read the device’s Bluetooth services ({})",
                NativeCode(*code)
            ),
            Self::Closed => f.write_str("Bluetooth operation has ended"),
            Self::WouldBlock => f.write_str("RFCOMM channel is busy"),
        }
    }
}

impl std::error::Error for Error {}

/// A native error code in the notation the system documents it with.
struct NativeCode(i32);

impl fmt::Display for NativeCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if cfg!(target_os = "linux") {
            write!(f, "errno {}", self.0)
        } else {
            write!(f, "{:#010x}", self.0)
        }
    }
}

/// Reads an address written as six pairs of hexadecimal digits, all separated by colons
/// or all by hyphens. The most significant byte comes first.
fn parse_address(address: &str) -> Result<[u8; 6], Error> {
    let bytes = address.as_bytes();
    if bytes.len() != 17 || !matches!(bytes[2], b':' | b'-') {
        return Err(Error::InvalidAddress);
    }
    let separator = bytes[2];
    let mut parsed = [0; 6];
    for (index, chunk) in bytes.chunks(3).enumerate() {
        let digit = |byte: u8| (byte as char).to_digit(16).ok_or(Error::InvalidAddress);
        if chunk.get(2).is_some_and(|&byte| byte != separator) {
            return Err(Error::InvalidAddress);
        }
        parsed[index] = (digit(chunk[0])? << 4 | digit(chunk[1])?) as u8;
    }
    Ok(parsed)
}

#[derive(PartialEq, Eq)]
enum ChannelState {
    Opening,
    Ready,
    Writing,
    Closed,
}

/// What became of the bytes the caller last handed to a channel.
#[derive(Clone, Copy)]
enum OutputState {
    Idle,
    Pending,
    Closed(i32),
}

impl OutputState {
    fn flush(self) -> io::Result<()> {
        match self {
            Self::Idle => Ok(()),
            Self::Pending => Err(io::ErrorKind::WouldBlock.into()),
            Self::Closed(0) => Err(io::ErrorKind::BrokenPipe.into()),
            Self::Closed(status) => Err(io::Error::other(Error::Platform(status))),
        }
    }
}

impl std::io::Write for Channel {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Channel::write(self, buf).map_err(|e| match e {
            Error::WouldBlock => std::io::ErrorKind::WouldBlock.into(),
            Error::Closed => std::io::ErrorKind::BrokenPipe.into(),
            error => std::io::Error::other(error),
        })
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.flush_output()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_device_classification_uses_major_and_minor_cod() {
        let headset = PairedDevice {
            address: "AA".into(),
            name: "Headphones".into(),
            class_of_device: Some(0x240418),
        };
        let speaker = PairedDevice {
            address: "BB".into(),
            name: "Speaker".into(),
            class_of_device: Some(0x240414),
        };
        let keyboard = PairedDevice {
            address: "CC".into(),
            name: "Keyboard".into(),
            class_of_device: Some(0x002540),
        };
        let le_only = PairedDevice {
            address: "DD".into(),
            name: "Earbuds".into(),
            class_of_device: None,
        };
        assert!(headset.is_audio_device() && !headset.is_speaker());
        assert!(speaker.is_audio_device() && speaker.is_speaker());
        assert!(!keyboard.is_audio_device() && !keyboard.is_speaker());
        assert!(!le_only.is_audio_device() && !le_only.is_speaker());
    }

    #[test]
    fn reads_addresses_with_either_separator() {
        for address in ["0a:1b:2c:3d:4e:5f", "0A-1b-2C-3d-4E-5f"] {
            assert_eq!(
                parse_address(address),
                Ok([0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f])
            );
        }
        for address in [
            "0a:1b-2c:3d:4e:5f",
            "0a:1b:2c:3d:4e:5g",
            "0a:1b:2c:3d:4e",
            "0a:1b:2c:3d:4e:5f:",
            "+a:1b:2c:3d:4e:5f",
        ] {
            assert_eq!(parse_address(address), Err(Error::InvalidAddress));
        }
    }

    #[test]
    fn resolves_one_usable_channel_across_records_for_the_selected_uuid() {
        let (selected, other) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut discovery = ServiceDiscovery {
            services: vec![(other, 2), (selected, 0), (selected, 31)],
            ..Default::default()
        };
        assert_eq!(discovery.channel_for(selected), Err(Error::InvalidChannel));
        discovery.services.extend([(selected, 30), (selected, 30)]);
        assert_eq!(discovery.channel_for(selected), Ok(30));
        discovery.services.push((selected, 1));
        assert_eq!(discovery.channel_for(selected), Err(Error::InvalidChannel));
    }
}
