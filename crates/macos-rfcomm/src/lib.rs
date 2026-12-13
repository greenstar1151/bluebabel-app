//! Paired-device enumeration, service discovery and RFCOMM streams on macOS.
//! The native handles belong to the main thread and require its run loop to run.

use std::fmt;
use uuid::Uuid;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{Channel, Discovery, paired_devices};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDevice {
    pub address: String,
    /// Empty when the system has no cached name.
    pub name: String,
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
    /// macOS's stored service records after SDP timed out.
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
    /// Zero indicates an orderly disconnect. Other values carry the native error.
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
            Self::Platform(code) => write!(f, "Bluetooth operation failed ({code:#010x})"),
            Self::ConnectDevice(code) => {
                write!(
                    f,
                    "Could not connect to the Bluetooth device ({code:#010x})"
                )
            }
            Self::ReadServices(code) => {
                write!(
                    f,
                    "Could not read the device’s Bluetooth services ({code:#010x})"
                )
            }
            Self::Closed => f.write_str("Bluetooth operation has ended"),
            Self::WouldBlock => f.write_str("RFCOMM channel is busy"),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(target_os = "macos")]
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
