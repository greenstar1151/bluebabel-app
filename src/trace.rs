//! Session traces: the ordered inputs an engine received and the effects it returned.
//!
//! A trace is a JSON Lines text. Its first line is a [`Header`] naming the plugin, the
//! model the engine was created for and the discovery facts that selected it. Each
//! following line is one [`Step`]: an input, the time it was delivered and the complete
//! effect list of that step. Inputs, effects and their values carry the names the
//! session contract gives them, and byte strings are lowercase hexadecimal.
//!
//! An engine depends only on its model ID and its ordered inputs, so [`Trace::replay`]
//! can run a trace through a fresh engine and compare every effect list.
//!
//! The writer adds neither the device's address nor its display name. A trace holds every
//! byte the engine exchanged with the device, and those bytes can carry identifiers the
//! device reports, such as its address, name or serial number.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use bluebabel_device_contract::{
    Availability, Battery, BatteryReading, CloseReason, Component, Effect, EndReason, Engine,
    Identity, Input, Noise, NoiseOption, NoiseTag, Placement, PlacementReading, PlacementState,
    RequestId, Restriction, Section, WriteLevel, WriteOutcome,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::registry::{MatchedPlugin, Pnp, Registry};

/// Version of the trace layout this module reads and writes.
pub const FORMAT: u32 = 1;

/// Version of the plugin specification whose inputs and effects a trace records.
pub const SPEC: &str = "0.2";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    pub trace: u32,
    pub spec: String,
    pub plugin: Plugin,
    /// The model ID the engine was created with.
    pub model: String,
    pub discovery: Discovery,
}

impl Header {
    pub fn new(profile: &MatchedPlugin<'_>, discovery: Discovery) -> Self {
        Self {
            trace: FORMAT,
            spec: SPEC.into(),
            plugin: Plugin {
                id: profile.plugin_id().into(),
                version: profile.plugin_version().into(),
            },
            model: profile.model_id().into(),
            discovery,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plugin {
    pub id: String,
    pub version: String,
}

/// The facts the host compared against the registered profiles.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Discovery {
    pub source: FactSource,
    pub services: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pnp: Option<Pnp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactSource {
    /// A service query completed for the connection attempt.
    Fresh,
    /// Records the platform kept from an earlier query.
    Retained,
}

/// One input and the effects the engine returned for it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// One-based line of the step in the parsed text.
    #[serde(skip)]
    pub line: usize,
    /// Milliseconds on the host's monotonic clock since the first input.
    pub at_ms: u64,
    pub input: RecordedInput,
    pub effects: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecordedInput {
    Opened,
    Received {
        #[serde(with = "hex_bytes")]
        bytes: Vec<u8>,
    },
    TimerFired {
        key: String,
    },
    SetMode {
        request: RequestId,
        option: String,
        timeout_ms: u32,
    },
    Expired {
        request: RequestId,
    },
    Closed {
        #[serde(with = "close_reason")]
        reason: CloseReason,
    },
}

impl RecordedInput {
    pub fn as_input(&self) -> Input<'_> {
        match self {
            Self::Opened => Input::Opened,
            Self::Received { bytes } => Input::Received(bytes),
            Self::TimerFired { key } => Input::TimerFired(key),
            Self::SetMode {
                request,
                option,
                timeout_ms,
            } => Input::SetMode {
                request: *request,
                option,
                timeout_ms: *timeout_ms,
            },
            Self::Expired { request } => Input::Expired(*request),
            Self::Closed { reason } => Input::Closed(*reason),
        }
    }
}

impl From<Input<'_>> for RecordedInput {
    fn from(input: Input<'_>) -> Self {
        match input {
            Input::Opened => Self::Opened,
            Input::Received(bytes) => Self::Received {
                bytes: bytes.to_vec(),
            },
            Input::TimerFired(key) => Self::TimerFired { key: key.into() },
            Input::SetMode {
                request,
                option,
                timeout_ms,
            } => Self::SetMode {
                request,
                option: option.into(),
                timeout_ms,
            },
            Input::Expired(request) => Self::Expired { request },
            Input::Closed(reason) => Self::Closed { reason },
        }
    }
}

mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer, de};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex::encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        hex::decode(text).map_err(de::Error::custom)
    }
}

mod close_reason {
    use bluebabel_device_contract::CloseReason;
    use serde::{Deserialize, Deserializer, Serializer, de};

    const NAMES: [(CloseReason, &str); 5] = [
        (CloseReason::Disconnected, "disconnected"),
        (CloseReason::IoError, "io_error"),
        (CloseReason::EngineEnd, "engine_end"),
        (CloseReason::ReadyTimeout, "ready_timeout"),
        (CloseReason::HostStop, "host_stop"),
    ];

    pub fn serialize<S: Serializer>(
        reason: &CloseReason,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let (_, name) = NAMES
            .iter()
            .find(|(known, _)| known == reason)
            .expect("every close reason has a name");
        serializer.serialize_str(name)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<CloseReason, D::Error> {
        let text = String::deserialize(deserializer)?;
        NAMES
            .iter()
            .find_map(|(reason, name)| (*name == text).then_some(*reason))
            .ok_or_else(|| de::Error::custom(format!("unknown close reason {text:?}")))
    }
}

#[derive(Serialize)]
struct StepRecord<'a> {
    at_ms: u64,
    input: RecordedInput,
    effects: Vec<EffectRecord<'a>>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum EffectRecord<'a> {
    Send {
        #[serde(with = "hex_bytes")]
        bytes: &'a [u8],
    },
    Arm {
        key: &'a str,
        delay_ms: u32,
    },
    Cancel {
        key: &'a str,
    },
    Ready,
    Publish(SectionRecord<'a>),
    Finish {
        request: RequestId,
        outcome: &'static str,
    },
    End {
        reason: &'static str,
    },
}

#[derive(Serialize)]
#[serde(tag = "section", content = "value", rename_all = "snake_case")]
enum SectionRecord<'a> {
    Identity(IdentityRecord<'a>),
    Battery(BatteryRecord),
    Noise(NoiseRecord<'a>),
    Placement(PlacementRecord),
}

/// An absent field is an unknown value, as in the session contract.
#[derive(Serialize)]
struct IdentityRecord<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    model_name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    firmware: Option<&'a str>,
}

#[derive(Serialize)]
struct BatteryRecord {
    availability: &'static str,
    readings: Vec<ReadingRecord>,
}

#[derive(Serialize)]
struct ReadingRecord {
    component: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    charging: Option<bool>,
}

#[derive(Serialize)]
struct NoiseRecord<'a> {
    availability: &'static str,
    options: Vec<OptionRecord<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    current: Option<&'a str>,
}

#[derive(Serialize)]
struct OptionRecord<'a> {
    id: &'a str,
    label: &'a str,
    write: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    restriction: Option<&'static str>,
}

#[derive(Serialize)]
struct PlacementRecord {
    availability: &'static str,
    readings: Vec<PlacementReadingRecord>,
}

#[derive(Serialize)]
struct PlacementReadingRecord {
    component: &'static str,
    state: &'static str,
}

impl<'a> From<&'a Effect> for EffectRecord<'a> {
    fn from(effect: &'a Effect) -> Self {
        match effect {
            Effect::Send(bytes) => Self::Send { bytes },
            Effect::Arm { key, delay_ms } => Self::Arm {
                key,
                delay_ms: *delay_ms,
            },
            Effect::Cancel(key) => Self::Cancel { key },
            Effect::Ready => Self::Ready,
            Effect::Publish(section) => Self::Publish(section.into()),
            Effect::Finish { request, outcome } => Self::Finish {
                request: *request,
                outcome: match outcome {
                    WriteOutcome::Confirmed => "confirmed",
                    WriteOutcome::Different => "different",
                    WriteOutcome::Refused => "refused",
                    WriteOutcome::Unavailable => "unavailable",
                },
            },
            Effect::End(reason) => Self::End {
                reason: match reason {
                    EndReason::Unresponsive => "unresponsive",
                    EndReason::Unsupported => "unsupported",
                },
            },
        }
    }
}

impl<'a> From<&'a Section> for SectionRecord<'a> {
    fn from(section: &'a Section) -> Self {
        match section {
            Section::Identity(Identity {
                model_name,
                firmware,
            }) => Self::Identity(IdentityRecord {
                model_name: model_name.as_deref(),
                firmware: firmware.as_deref(),
            }),
            Section::Battery(Battery {
                availability,
                readings,
            }) => Self::Battery(BatteryRecord {
                availability: availability_name(*availability),
                readings: readings.iter().map(ReadingRecord::from).collect(),
            }),
            Section::Noise(Noise {
                availability,
                options,
                current,
            }) => Self::Noise(NoiseRecord {
                availability: availability_name(*availability),
                options: options.iter().map(OptionRecord::from).collect(),
                current: current.as_deref(),
            }),
            Section::Placement(Placement {
                availability,
                readings,
            }) => Self::Placement(PlacementRecord {
                availability: availability_name(*availability),
                readings: readings.iter().map(PlacementReadingRecord::from).collect(),
            }),
        }
    }
}

impl From<&PlacementReading> for PlacementReadingRecord {
    fn from(reading: &PlacementReading) -> Self {
        Self {
            component: component_name(reading.component),
            state: match reading.state {
                PlacementState::Worn => "worn",
                PlacementState::Removed => "removed",
                PlacementState::InCase => "in_case",
            },
        }
    }
}

impl From<&BatteryReading> for ReadingRecord {
    fn from(reading: &BatteryReading) -> Self {
        Self {
            component: component_name(reading.component),
            percent: reading.percent,
            charging: reading.charging,
        }
    }
}

impl<'a> From<&'a NoiseOption> for OptionRecord<'a> {
    fn from(option: &'a NoiseOption) -> Self {
        Self {
            id: &option.id,
            label: &option.label,
            write: match option.write {
                WriteLevel::None => "none",
                WriteLevel::Experimental => "experimental",
                WriteLevel::Verified => "verified",
            },
            tag: option.tag.map(|tag| match tag {
                NoiseTag::Off => "off",
                NoiseTag::Cancelling => "cancelling",
                NoiseTag::Ambient => "ambient",
                NoiseTag::Adaptive => "adaptive",
            }),
            restriction: option.restriction.map(|restriction| match restriction {
                Restriction::NeedsBothWorn => "needs_both_worn",
                Restriction::NeedsWorn => "needs_worn",
            }),
        }
    }
}

fn component_name(component: Component) -> &'static str {
    match component {
        Component::Headset => "headset",
        Component::Left => "left",
        Component::Right => "right",
        Component::Case => "case",
    }
}

fn availability_name(availability: Availability) -> &'static str {
    match availability {
        Availability::Unknown => "unknown",
        Availability::Unsupported => "unsupported",
        Availability::Available => "available",
    }
}

/// Passes every input to the wrapped engine and writes the step to a sink before
/// returning the engine's effects unchanged.
pub struct Recorder<W> {
    engine: Box<dyn Engine>,
    sink: Option<W>,
    clock: Box<dyn Fn() -> Instant + Send>,
    started: Option<Instant>,
}

impl<W: Write + Send> Recorder<W> {
    /// Writes the header. The first input the engine receives marks time zero.
    pub fn start(engine: Box<dyn Engine>, sink: W, header: &Header) -> io::Result<Self> {
        Self::with_clock(engine, sink, header, Instant::now)
    }

    fn with_clock(
        engine: Box<dyn Engine>,
        mut sink: W,
        header: &Header,
        clock: impl Fn() -> Instant + Send + 'static,
    ) -> io::Result<Self> {
        write_line(&mut sink, header)?;
        Ok(Self {
            engine,
            sink: Some(sink),
            clock: Box::new(clock),
            started: None,
        })
    }
}

impl<W: Write + Send> Engine for Recorder<W> {
    fn step(&mut self, input: Input<'_>) -> Vec<Effect> {
        let now = (self.clock)();
        let started = *self.started.get_or_insert(now);
        let effects = self.engine.step(input);
        if let Some(sink) = &mut self.sink {
            let record = StepRecord {
                at_ms: u64::try_from(now.duration_since(started).as_millis()).unwrap_or(u64::MAX),
                input: input.into(),
                effects: effects.iter().map(EffectRecord::from).collect(),
            };
            // A trace that cannot be written must not disturb the session it observes.
            if let Err(error) = write_line(sink, &record) {
                self.sink = None;
                let _ = writeln!(io::stderr(), "Stopped recording the session trace: {error}");
            }
        }
        effects
    }
}

/// Hands the sink one whole line at a time. A write that fails partway can leave the
/// start of a line at the end of the text, which [`Trace::parse`] leaves out.
fn write_line(sink: &mut impl Write, record: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(record)?;
    line.push(b'\n');
    sink.write_all(&line)?;
    sink.flush()
}

/// Creates the file for one session's trace, named after the plugin, the model and the
/// start time in seconds since the Unix epoch. Only the user can read the file where the
/// platform supports file modes.
pub fn create_file(directory: &Path, header: &Header) -> io::Result<File> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let stem = format!("{}-{}-{seconds}", header.plugin.id, header.model);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut attempt = 1_u32;
    loop {
        let name = match attempt {
            1 => format!("{stem}.jsonl"),
            n => format!("{stem}-{n}.jsonl"),
        };
        match options.open(directory.join(name)) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => attempt += 1,
            result => return result,
        }
    }
}

/// A parsed trace.
#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    pub header: Header,
    pub steps: Vec<Step>,
}

impl Trace {
    /// Parses a header line followed by step lines. Blank lines are skipped. A final line
    /// that lacks its newline and does not parse is a step the recorder could not finish
    /// writing, and the steps before it form the trace.
    pub fn parse(text: &str) -> Result<Self, TraceError> {
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(index, line)| (index + 1, line))
            .filter(|(_, line)| !line.trim().is_empty());
        let syntax = |line| move |source| TraceError::Syntax { line, source };
        let (line, record) = lines.next().ok_or(TraceError::Empty)?;
        let header: Header = serde_json::from_str(record).map_err(syntax(line))?;
        if header.trace != FORMAT || header.spec != SPEC {
            return Err(TraceError::UnsupportedVersion {
                trace: header.trace,
                spec: header.spec,
            });
        }
        let unfinished = !text.ends_with('\n');
        let mut steps = Vec::new();
        let mut lines = lines.peekable();
        while let Some((line, record)) = lines.next() {
            match serde_json::from_str::<Step>(record) {
                Ok(step) => steps.push(Step { line, ..step }),
                Err(_) if unfinished && lines.peek().is_none() => break,
                Err(source) => return Err(syntax(line)(source)),
            }
        }
        Ok(Self { header, steps })
    }

    /// Delivers the recorded inputs to a fresh engine for the recorded plugin and model,
    /// and fails at the first step whose effects differ from the recorded list.
    pub fn replay(&self, registry: &Registry) -> Result<(), TraceError> {
        let Header { plugin, model, .. } = &self.header;
        let mut engine = registry.create_engine(&plugin.id, model).ok_or_else(|| {
            TraceError::UnknownProfile {
                plugin: plugin.id.clone(),
                model: model.clone(),
            }
        })?;
        for step in &self.steps {
            let effects = engine.step(step.input.as_input());
            let actual: Vec<Value> = effects.iter().map(effect_value).collect();
            if actual != step.effects {
                return Err(TraceError::Diverged {
                    line: step.line,
                    recorded: Value::from(step.effects.clone()).to_string(),
                    replayed: Value::from(actual).to_string(),
                });
            }
        }
        Ok(())
    }
}

fn effect_value(effect: &Effect) -> Value {
    serde_json::to_value(EffectRecord::from(effect)).expect("an effect record is valid JSON")
}

#[derive(Debug)]
pub enum TraceError {
    Empty,
    Syntax {
        line: usize,
        source: serde_json::Error,
    },
    UnsupportedVersion {
        trace: u32,
        spec: String,
    },
    UnknownProfile {
        plugin: String,
        model: String,
    },
    Diverged {
        line: usize,
        recorded: String,
        replayed: String,
    },
}

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the trace has no header line"),
            Self::Syntax { line, source } => write!(f, "invalid trace line {line} ({source})"),
            Self::UnsupportedVersion { trace, spec } => write!(
                f,
                "unsupported trace format {trace} for specification {spec:?} \
                 (expected format {FORMAT} for specification {SPEC:?})"
            ),
            Self::UnknownProfile { plugin, model } => {
                write!(
                    f,
                    "no registered plugin {plugin} has an engine for model {model}"
                )
            }
            Self::Diverged {
                line,
                recorded,
                replayed,
            } => write!(
                f,
                "replay diverged at line {line}: the trace records {recorded}, \
                 the engine returned {replayed}"
            ),
        }
    }
}

impl std::error::Error for TraceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Syntax { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
