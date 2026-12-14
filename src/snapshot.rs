use std::{error::Error, fmt, io};

use bluebabel_device_contract::{
    Battery, CloseReason, Engine, Identity, Noise, Placement, Section,
};

use crate::registry::{Registry, Selection};
use crate::session::Session;

/// Discovery facts in TOML and a recording of the opened device's receive stream.
pub struct Recording<'a> {
    pub discovery: &'a str,
    pub frames: &'a str,
}

impl Recording<'_> {
    /// Replays the captured receive chunks and returns the last published value of each section.
    /// Lines beginning with `#` after trimming are comments. Each other nonempty line holds
    /// one hex-encoded chunk.
    /// Replay discards outbound bytes and leaves scheduled timers unfired.
    pub fn replay(&self, registry: &Registry) -> Result<DeviceSnapshot, Box<dyn Error>> {
        let device = toml::from_str(self.discovery)?;
        let profile = match registry.select(&device) {
            Selection::Matched(profile) => profile,
            Selection::NoMatch => return Err("no plugin matches the recorded device".into()),
            Selection::Ambiguous => {
                return Err("multiple profiles match the recorded device equally well".into());
            }
        };
        let engine = profile.create_engine().ok_or_else(|| {
            format!(
                "plugin {} has no engine for model {}",
                profile.plugin_id(),
                profile.model_id()
            )
        })?;
        Ok(Self::replay_frames(engine, self.frames)?)
    }

    fn replay_frames(engine: Box<dyn Engine>, frames: &str) -> Result<DeviceSnapshot, ReplayError> {
        let mut session = Session::open(engine);
        let generation = session.generation();
        Self::discard_writes(&mut session);

        for (index, line) in frames.lines().enumerate() {
            if session.close_reason().is_some() {
                break;
            }
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let chunk = match hex::decode(line) {
                Ok(chunk) => chunk,
                Err(source) => {
                    session.close(generation, CloseReason::IoError);
                    return Err(ReplayError {
                        line: index + 1,
                        source,
                    });
                }
            };
            session.receive(generation, &chunk);
            Self::discard_writes(&mut session);
        }

        Ok(session.into_snapshot())
    }

    fn discard_writes(session: &mut Session) {
        let generation = session.generation();
        let mut sink = io::sink();
        while session
            .write_to(generation, &mut sink)
            .expect("writing to an I/O sink cannot fail")
            != 0
        {}
    }
}

#[derive(Clone, Debug, Default)]
pub struct DeviceSnapshot {
    pub identity: Identity,
    pub battery: Battery,
    pub noise: Noise,
    pub placement: Placement,
}

#[derive(Debug)]
struct ReplayError {
    line: usize,
    source: hex::FromHexError,
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid hex in recorded capture at line {} ({})",
            self.line, self.source
        )
    }
}

impl Error for ReplayError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.source)
    }
}

impl DeviceSnapshot {
    pub fn noise_mode_label(&self) -> Option<&str> {
        let current = self.noise.current.as_deref()?;
        self.noise
            .options
            .iter()
            .find(|option| option.id == current)
            .map(|option| option.label.as_str())
    }

    pub(crate) fn publish(&mut self, section: Section) {
        match section {
            Section::Identity(identity) => self.identity = identity,
            Section::Battery(battery) => self.battery = battery,
            Section::Noise(noise) => self.noise = noise,
            Section::Placement(placement) => self.placement = placement,
        }
    }
}

#[cfg(test)]
mod tests;
