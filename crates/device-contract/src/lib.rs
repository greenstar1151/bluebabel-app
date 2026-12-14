//! Native interface for version 0.2 of the BlueBabel device plugin contract.

/// A session owns one engine from a successful open through the final close.
pub trait Engine: Send {
    fn step(&mut self, input: Input<'_>) -> Vec<Effect>;
}

pub type RequestId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input<'a> {
    Opened,
    Received(&'a [u8]),
    TimerFired(&'a str),
    SetMode {
        request: RequestId,
        option: &'a str,
        timeout_ms: u32,
    },
    Expired(RequestId),
    Closed(CloseReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    Disconnected,
    IoError,
    EngineEnd,
    /// The host's ready deadline elapsed before the engine reported `Ready`.
    ReadyTimeout,
    HostStop,
}

/// Why an engine ended its generation. The host reports it with the close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    /// The device never answered or stopped answering. A later attempt can succeed.
    Unresponsive,
    /// The device's answers show that this engine cannot operate it.
    Unsupported,
}

/// Hosts apply the effects of a step in list order before delivering the next input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Send(Vec<u8>),
    Arm {
        key: String,
        delay_ms: u32,
    },
    Cancel(String),
    Ready,
    Publish(Section),
    Finish {
        request: RequestId,
        outcome: WriteOutcome,
    },
    /// Must be the final effect of a step.
    End(EndReason),
}

/// Engine-issued outcomes. The host settles outstanding requests on expiry or close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    Confirmed,
    Different,
    Refused,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Section {
    Identity(Identity),
    Battery(Battery),
    Noise(Noise),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub model_name: Option<String>,
    pub firmware: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Availability {
    #[default]
    Unknown,
    Unsupported,
    Available,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    pub availability: Availability,
    pub readings: Vec<BatteryReading>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatteryReading {
    pub component: Component,
    pub percent: Option<u8>,
    pub charging: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Component {
    Headset,
    Left,
    Right,
    Case,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Noise {
    pub availability: Availability,
    pub options: Vec<NoiseOption>,
    pub current: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoiseOption {
    pub id: String,
    pub label: String,
    pub write: WriteLevel,
    pub tag: Option<NoiseTag>,
}

/// How far the plugin vouches for changing to an option on the selected model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteLevel {
    /// The engine does not write this option.
    None,
    /// The engine can build the command and recognize the answer, but the plugin
    /// has no evidence of the write for this model.
    Experimental,
    /// The plugin's evidence for this model shows the write taking effect.
    Verified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseTag {
    Off,
    Cancelling,
    Ambient,
    Adaptive,
}
