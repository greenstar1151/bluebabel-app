//! Exercises the transport from a terminal, one step at a time.
//!
//! ```text
//! probe list                               the paired devices; contacts none of them
//! probe services <address>                 the device's services and Device ID
//! probe open <address> <channel> [s] [n]   holds the channel open for s seconds (5),
//!                                          n times in a row (1)
//! ```
//!
//! `services` and `open` connect to the device, which can move a headset's audio to
//! this computer. `open` sends nothing and prints how many bytes arrive, not the bytes.
//!
//! The probe runs where the backend needs no run loop, which is Windows and Linux.

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;

    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let outcome = match arguments[..] {
        ["list"] => probe::list(),
        ["services", address] => probe::services(address),
        ["open", address, channel] => probe::open(address, channel, "5", "1"),
        ["open", address, channel, seconds] => probe::open(address, channel, seconds, "1"),
        ["open", address, channel, seconds, times] => probe::open(address, channel, seconds, times),
        _ => Err(
            "usage: probe list | services <address> | open <address> <channel> [seconds] [times]"
                .to_owned(),
        ),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    eprintln!("the probe runs on Windows and Linux");
    std::process::ExitCode::FAILURE
}

#[cfg(not(target_os = "macos"))]
mod probe {
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use bluebabel_rfcomm::{Channel, ChannelEvent, Discovery, DiscoverySource, paired_devices};

    const POLL: Duration = Duration::from_millis(20);

    fn text(error: impl ToString) -> String {
        error.to_string()
    }

    pub fn list() -> Result<(), String> {
        let devices = paired_devices().map_err(text)?;
        if devices.is_empty() {
            println!("no paired devices");
        }
        for device in devices {
            let kind = match device.class_of_device {
                Some(class) if device.is_speaker() => format!("{class:#08x} speaker"),
                Some(class) if device.is_audio_device() => format!("{class:#08x} audio"),
                Some(class) => format!("{class:#08x}"),
                None => "unclassified".to_owned(),
            };
            println!("{}  {kind}  {}", device.address, device.name);
        }
        Ok(())
    }

    pub fn services(address: &str) -> Result<(), String> {
        let started = Instant::now();
        let discovery = Discovery::start(address).map_err(text)?;
        let found = loop {
            if let Some(found) = discovery.try_result().map_err(text)? {
                break found;
            }
            sleep(POLL);
        };
        let source = match found.source {
            DiscoverySource::Fresh => "read from the device",
            DiscoverySource::CachedAfterTimeout => "stored by the system",
        };
        println!("{source} in {:.1} s", started.elapsed().as_secs_f32());
        match found.pnp {
            Some((source, vendor, product)) => {
                println!(
                    "device id: source {source}, vendor {vendor:#06x}, product {product:#06x}"
                );
            }
            None => println!("device id: none"),
        }
        for (service, channel) in found.services {
            println!("channel {channel:>2}  {service}");
        }
        Ok(())
    }

    pub fn open(address: &str, channel: &str, seconds: &str, times: &str) -> Result<(), String> {
        let channel = channel.parse().map_err(|_| "the channel is a number")?;
        let seconds = seconds
            .parse()
            .map_err(|_| "the time is in whole seconds")?;
        let times: u32 = times.parse().map_err(|_| "the count is a number")?;
        // Each round opens the channel as soon as the one before has let go of it.
        (0..times).try_for_each(|_| hold(address, channel, seconds))
    }

    fn hold(address: &str, channel_id: u8, seconds: u64) -> Result<(), String> {
        let started = Instant::now();
        let mut channel = Channel::open(address, channel_id).map_err(text)?;
        let mut deadline = None;
        let mut received = 0;
        loop {
            match channel.try_event().map_err(text)? {
                Some(ChannelEvent::Opened) => {
                    println!("opened in {:.1} s", started.elapsed().as_secs_f32());
                    deadline = Some(Instant::now() + Duration::from_secs(seconds));
                }
                Some(ChannelEvent::Data(bytes)) => {
                    received += bytes.len();
                    println!("received {} bytes", bytes.len());
                }
                Some(ChannelEvent::Writable) => {}
                Some(ChannelEvent::Closed(0)) => {
                    println!("closed by the device after {received} bytes");
                    return Ok(());
                }
                Some(ChannelEvent::Closed(code)) => {
                    return Err(format!("closed with code {code}"));
                }
                None if deadline.is_some_and(|deadline| deadline <= Instant::now()) => {
                    println!("closing after {received} bytes");
                    return Ok(());
                }
                None => sleep(POLL),
            }
        }
    }
}
