use std::{error::Error, fmt, ops::ControlFlow};

use bluebabel_device_contract::{
    Battery, CloseReason, Effect, Engine, Identity, Input, Noise, Section,
};

use crate::registry::{Registry, Selection};

/// Discovery facts in TOML and a recording of the opened device's receive stream.
pub struct Recording<'a> {
    pub discovery: &'a str,
    pub frames: &'a str,
}

impl Recording<'_> {
    pub fn replay(&self, registry: &Registry) -> Result<DeviceSnapshot, Box<dyn Error>> {
        let device = toml::from_str(self.discovery)?;
        let profile = match registry.select(&device) {
            Selection::Matched(profile) => profile,
            Selection::NoMatch => return Err("no plugin matches the recorded device".into()),
            Selection::Ambiguous => {
                return Err("multiple profiles match the recorded device equally well".into());
            }
        };
        let mut engine = profile.create_engine().ok_or_else(|| {
            format!(
                "plugin {} has no engine for model {}",
                profile.plugin_id(),
                profile.model_id()
            )
        })?;
        Ok(DeviceSnapshot::replay(engine.as_mut(), self.frames)?)
    }
}

#[derive(Debug, Default)]
pub struct DeviceSnapshot {
    pub identity: Identity,
    pub battery: Battery,
    pub noise: Noise,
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
    /// Runs a fresh engine for the recorded model using only captured receive chunks.
    /// Each nonempty line outside of `#` comments holds one hex-encoded chunk.
    /// Outbound bytes and timers are inert during replay. The returned snapshot
    /// holds the last published value of each section before the session closed.
    fn replay(engine: &mut dyn Engine, frames: &str) -> Result<Self, ReplayError> {
        let mut snapshot = Self::default();
        let result = snapshot.replay_inputs(engine, frames);
        let reason = result.as_ref().copied().unwrap_or(CloseReason::IoError);
        engine.step(Input::Closed(reason));
        result.map(|_| snapshot)
    }

    pub fn noise_mode_label(&self) -> Option<&str> {
        let current = self.noise.current.as_deref()?;
        self.noise
            .options
            .iter()
            .find(|option| option.id == current)
            .map(|option| option.label.as_str())
    }

    fn replay_inputs(
        &mut self,
        engine: &mut dyn Engine,
        frames: &str,
    ) -> Result<CloseReason, ReplayError> {
        if self.apply_effects(engine.step(Input::Opened)).is_break() {
            return Ok(CloseReason::EngineEnd);
        }

        for (index, line) in frames.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let chunk = hex::decode(line).map_err(|source| ReplayError {
                line: index + 1,
                source,
            })?;
            if self
                .apply_effects(engine.step(Input::Received(&chunk)))
                .is_break()
            {
                return Ok(CloseReason::EngineEnd);
            }
        }
        Ok(CloseReason::HostStop)
    }

    fn apply_effects(&mut self, effects: Vec<Effect>) -> ControlFlow<()> {
        for effect in effects {
            match effect {
                Effect::Publish(Section::Identity(identity)) => self.identity = identity,
                Effect::Publish(Section::Battery(battery)) => self.battery = battery,
                Effect::Publish(Section::Noise(noise)) => self.noise = noise,
                Effect::End => return ControlFlow::Break(()),
                Effect::Send(_)
                | Effect::Arm { .. }
                | Effect::Cancel(_)
                | Effect::Ready
                | Effect::Finish { .. } => {}
            }
        }
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests;
