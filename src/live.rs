use std::collections::HashMap;
use std::fmt;
use std::io;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bluebabel_device_contract::{CloseReason, EndReason, Engine};
use bluebabel_rfcomm::{
    Channel, ChannelEvent, Discovery, DiscoverySource, PairedDevice, ServiceDiscovery,
};

use crate::DeviceSnapshot;
use crate::registry::{DiscoveredDevice, MatchedPlugin, Pnp, PnpSource, Registry, Selection};
use crate::session::{ModeRequest, RequestError, RequestOutcome, Session, Wakeup};
use crate::trace;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const MODE_TIMEOUT_MS: NonZeroU32 = NonZeroU32::new(2_000).unwrap();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Discovering,
    Opening,
    Initializing,
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionOutcome {
    Closed(CloseReason),
    /// The engine ended the session and gave this reason.
    Ended(EndReason),
    /// A completed service query matched no profile.
    NoMatch,
    Failed(String),
    TimedOut,
}

impl ConnectionOutcome {
    /// Whether no plugin can operate the device, so that another attempt ends the same.
    pub fn is_unsupported(&self) -> bool {
        matches!(self, Self::NoMatch | Self::Ended(EndReason::Unsupported))
    }
}

impl fmt::Display for ConnectionOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed(CloseReason::HostStop | CloseReason::Disconnected) => {
                f.write_str("Disconnected")
            }
            Self::Closed(CloseReason::EngineEnd) => f.write_str("Connection ended"),
            Self::Closed(CloseReason::IoError) => f.write_str("Connection lost"),
            Self::Closed(CloseReason::ReadyTimeout) => f.write_str("Connection timed out"),
            Self::Ended(EndReason::Unresponsive) => f.write_str("This device didn’t respond"),
            Self::NoMatch | Self::Ended(EndReason::Unsupported) => {
                f.write_str("This device isn’t supported yet")
            }
            Self::Failed(message) => f.write_str(message),
            Self::TimedOut => f.write_str("Connection timed out"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitTicket(u64);

pub struct Wait {
    pub ticket: WaitTicket,
    pub activity: async_channel::Receiver<()>,
    pub deadline: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Activity,
    Timer,
}

#[derive(Clone, Copy)]
enum Deadline {
    Connect(Instant),
    Session(Wakeup),
}

impl Deadline {
    fn at(self) -> Instant {
        match self {
            Self::Connect(at) => at,
            Self::Session(wakeup) => wakeup.at,
        }
    }
}

struct ScheduledWait {
    ticket: WaitTicket,
    deadline: Option<Deadline>,
}

enum State {
    Idle,
    Discovering {
        discovery: Discovery,
        deadline: Instant,
    },
    Opening {
        channel: Channel,
        facts: DiscoveredDevice,
        source: DiscoverySource,
        deadline: Instant,
    },
    Connected {
        session: Box<Session>,
        channel: Channel,
    },
}

pub struct Live {
    registry: Registry,
    trace_directory: Option<PathBuf>,
    state: State,
    device: Option<PairedDevice>,
    stale_snapshots: HashMap<String, DeviceSnapshot>,
    connection_outcome: Option<ConnectionOutcome>,
    /// The outcomes that another attempt would not change, by address. They outlast the
    /// connection to another device.
    unsupported: HashMap<String, ConnectionOutcome>,
    request: Option<ModeRequest>,
    mode_outcome: Option<RequestOutcome>,
    wait_sequence: u64,
    scheduled: Option<ScheduledWait>,
}

impl Live {
    pub fn new(registry: Registry) -> Self {
        Self {
            registry,
            trace_directory: None,
            state: State::Idle,
            device: None,
            stale_snapshots: HashMap::new(),
            connection_outcome: None,
            unsupported: HashMap::new(),
            request: None,
            mode_outcome: None,
            wait_sequence: 0,
            scheduled: None,
        }
    }

    /// Writes a trace of every later session to a new file in this directory.
    /// A session whose trace file cannot be created does not start.
    pub fn record_traces(&mut self, directory: PathBuf) {
        self.trace_directory = Some(directory);
    }

    pub fn phase(&self) -> Phase {
        match &self.state {
            State::Idle => Phase::Idle,
            State::Discovering { .. } => Phase::Discovering,
            State::Opening { .. } => Phase::Opening,
            State::Connected { session, .. } if session.is_ready() => Phase::Ready,
            State::Connected { .. } => Phase::Initializing,
        }
    }

    pub fn active_address(&self) -> Option<&str> {
        self.device.as_ref().map(|device| device.address.as_str())
    }

    pub fn phase_for(&self, address: &str) -> Phase {
        if self.active_address() == Some(address) {
            self.phase()
        } else {
            Phase::Idle
        }
    }

    pub fn snapshot_for(&self, address: &str) -> Option<&DeviceSnapshot> {
        if self.active_address() == Some(address) {
            self.current_snapshot()
                .or_else(|| self.stale_snapshots.get(address))
        } else {
            self.stale_snapshots.get(address)
        }
    }

    fn current_snapshot(&self) -> Option<&DeviceSnapshot> {
        let State::Connected { session, .. } = &self.state else {
            return None;
        };
        session.published_snapshot()
    }

    pub fn has_cached_snapshot(&self, address: &str) -> bool {
        self.stale_snapshots.contains_key(address)
    }

    pub fn snapshot_is_stale_for(&self, address: &str) -> bool {
        let is_live_current =
            self.active_address() == Some(address) && self.current_snapshot().is_some();
        !is_live_current && self.stale_snapshots.contains_key(address)
    }

    /// A connection to `device` that ended with `outcome`.
    #[cfg(test)]
    pub(crate) fn attempt(&mut self, device: &PairedDevice, outcome: ConnectionOutcome) {
        self.select(device);
        self.terminate(outcome);
    }

    pub fn connection_outcome_for(&self, address: &str) -> Option<&ConnectionOutcome> {
        if self.active_address() == Some(address) {
            self.connection_outcome.as_ref()
        } else {
            self.unsupported.get(address)
        }
    }

    pub fn pending_label(&self) -> Option<&str> {
        let State::Connected { session, .. } = &self.state else {
            return None;
        };
        let (_, target) = session.pending_request()?;
        Some(
            session
                .snapshot()
                .noise
                .options
                .iter()
                .find(|option| option.id == target)
                .map_or(target, |option| option.label.as_str()),
        )
    }

    pub fn pending_label_for(&self, address: &str) -> Option<&str> {
        (self.active_address() == Some(address))
            .then(|| self.pending_label())
            .flatten()
    }

    pub fn mode_outcome(&self) -> Option<RequestOutcome> {
        self.mode_outcome
    }

    pub fn mode_outcome_for(&self, address: &str) -> Option<RequestOutcome> {
        (self.active_address() == Some(address))
            .then_some(self.mode_outcome)
            .flatten()
    }

    pub fn clear_mode_outcome(&mut self) {
        self.mode_outcome = None;
    }

    /// Makes `device` the active one and forgets how its last connection ended.
    fn select(&mut self, device: &PairedDevice) {
        self.disconnect();
        self.unsupported.remove(&device.address);
        self.device = Some(device.clone());
        self.connection_outcome = None;
        self.mode_outcome = None;
    }

    pub fn connect(&mut self, device: &PairedDevice) {
        self.select(device);

        let deadline = Instant::now() + CONNECT_TIMEOUT;
        match Discovery::start(&device.address) {
            Ok(discovery) => {
                self.state = State::Discovering {
                    discovery,
                    deadline,
                };
            }
            Err(error) => self.terminate(ConnectionOutcome::Failed(error.to_string())),
        }
    }

    pub fn disconnect(&mut self) {
        self.scheduled = None;
        if !matches!(self.state, State::Idle) {
            self.terminate(ConnectionOutcome::Closed(CloseReason::HostStop));
        }
    }

    pub fn set_mode(&mut self, id: &str) -> Result<(), RequestError> {
        let State::Connected { session, .. } = &mut self.state else {
            return Err(RequestError::NotReady);
        };
        let request = session.set_mode(id, MODE_TIMEOUT_MS)?;
        self.scheduled = None;
        self.mode_outcome = None;
        self.request = Some(request);
        self.flush();
        Ok(())
    }

    /// Replaces the previous wait and captures the earliest outstanding deadline.
    pub fn next_wait(&mut self) -> Option<Wait> {
        let (activity, deadline) = match &self.state {
            State::Idle => return None,
            State::Discovering {
                discovery,
                deadline,
            } => (discovery.activity(), Some(Deadline::Connect(*deadline))),
            State::Opening {
                channel, deadline, ..
            } => (channel.activity(), Some(Deadline::Connect(*deadline))),
            State::Connected { session, channel } => (
                channel.activity(),
                session.next_wakeup().map(Deadline::Session),
            ),
        };
        self.wait_sequence = self
            .wait_sequence
            .checked_add(1)
            .expect("wait ticket exhausted");
        let ticket = WaitTicket(self.wait_sequence);
        self.scheduled = Some(ScheduledWait { ticket, deadline });
        Some(Wait {
            ticket,
            activity,
            deadline: deadline.map(Deadline::at),
        })
    }

    /// Dispatches the selected input and reports whether its wait ticket was current.
    pub fn drive(&mut self, ticket: WaitTicket, trigger: Trigger) -> bool {
        let Some(wait) = self.scheduled.take_if(|wait| wait.ticket == ticket) else {
            return false;
        };
        match trigger {
            Trigger::Activity => self.drain_activity(),
            Trigger::Timer => self.dispatch_deadline(wait.deadline),
        }
        true
    }

    fn dispatch_deadline(&mut self, deadline: Option<Deadline>) {
        match deadline {
            Some(Deadline::Connect(at)) if at <= Instant::now() => {
                self.terminate(ConnectionOutcome::TimedOut);
            }
            Some(Deadline::Session(wakeup)) => {
                if let State::Connected { session, .. } = &mut self.state {
                    session.dispatch_wakeup(wakeup);
                    self.flush();
                }
            }
            _ => {}
        }
    }

    fn drain_activity(&mut self) {
        if matches!(self.state, State::Discovering { .. }) {
            self.complete_discovery();
        }
        loop {
            let result = match &mut self.state {
                State::Opening { channel, .. } | State::Connected { channel, .. } => {
                    channel.try_event()
                }
                _ => return,
            };
            match result {
                Ok(Some(ChannelEvent::Opened)) => self.open_session(),
                Ok(Some(ChannelEvent::Data(bytes))) => {
                    if let State::Connected { session, .. } = &mut self.state {
                        session.receive(session.generation(), &bytes);
                    }
                }
                Ok(Some(ChannelEvent::Writable)) => {}
                Ok(Some(ChannelEvent::Closed(0))) => {
                    self.terminate(ConnectionOutcome::Closed(CloseReason::Disconnected));
                    return;
                }
                Ok(Some(ChannelEvent::Closed(status))) => {
                    let error = bluebabel_rfcomm::Error::Platform(status);
                    self.terminate(ConnectionOutcome::Failed(error.to_string()));
                    return;
                }
                Ok(None) => return,
                Err(error) => {
                    self.terminate(ConnectionOutcome::Failed(error.to_string()));
                    return;
                }
            }
            self.flush();
        }
    }

    fn complete_discovery(&mut self) {
        let State::Discovering {
            discovery,
            deadline,
        } = &self.state
        else {
            return;
        };
        let discovery = match discovery.try_result() {
            Ok(Some(discovery)) => discovery,
            Ok(None) => return,
            Err(error) => {
                self.terminate(ConnectionOutcome::Failed(error.to_string()));
                return;
            }
        };
        let source = discovery.source;
        let (facts, channel_id) = match select_channel(&self.registry, &discovery) {
            Ok(selection) => selection,
            Err(outcome) => {
                self.terminate(outcome);
                return;
            }
        };
        let address = &self.device.as_ref().expect("device for discovery").address;
        match Channel::open(address, channel_id) {
            Ok(channel) => {
                self.state = State::Opening {
                    channel,
                    facts,
                    source,
                    deadline: *deadline,
                };
            }
            Err(error) => self.terminate(ConnectionOutcome::Failed(error.to_string())),
        }
    }

    fn open_session(&mut self) {
        if !matches!(self.state, State::Opening { .. }) {
            return;
        }
        let State::Opening {
            channel,
            facts,
            source,
            ..
        } = std::mem::replace(&mut self.state, State::Idle)
        else {
            unreachable!();
        };
        // The registry is immutable throughout the connection, so re-running the
        // same discovery selection identifies the same profile after open.
        let profile = match select_profile(&self.registry, &facts, source) {
            Ok(profile) => profile,
            Err(outcome) => {
                self.terminate(outcome);
                return;
            }
        };
        let Some(engine) = profile.create_engine() else {
            let message = format!(
                "Plugin {} has no engine for {}",
                profile.plugin_id(),
                profile.model_id(),
            );
            self.terminate(ConnectionOutcome::Failed(message));
            return;
        };
        let engine = match &self.trace_directory {
            Some(directory) => {
                let header = trace::Header::new(
                    &profile,
                    trace::Discovery {
                        source: match source {
                            DiscoverySource::Fresh => trace::FactSource::Fresh,
                            DiscoverySource::CachedAfterTimeout => trace::FactSource::Retained,
                        },
                        services: facts.services,
                        pnp: facts.pnp,
                    },
                );
                match record(directory, engine, &header) {
                    Ok(engine) => engine,
                    Err(error) => {
                        let message = format!("Couldn’t create the session trace: {error}");
                        self.terminate(ConnectionOutcome::Failed(message));
                        return;
                    }
                }
            }
            None => engine,
        };
        self.state = State::Connected {
            session: Box::new(Session::open(engine)),
            channel,
        };
    }

    fn flush(&mut self) {
        if let State::Connected { session, channel } = &mut self.state {
            if let Some(reason) = session.close_reason() {
                let outcome = session
                    .end_reason()
                    .map_or(ConnectionOutcome::Closed(reason), ConnectionOutcome::Ended);
                self.terminate(outcome);
                return;
            }
            // RFCOMM accepts one MTU at a time. The write-completion callback
            // drives the next attempt using the tail retained by Session.
            if let Err(error) = session.write_to(session.generation(), channel)
                && !matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                )
            {
                self.terminate(ConnectionOutcome::Failed(error.to_string()));
                return;
            }
        }
        self.collect_mode_outcome();
    }

    fn collect_mode_outcome(&mut self) {
        if let Some(outcome) = self
            .request
            .as_ref()
            .and_then(|request| request.result.try_recv().ok())
        {
            self.request = None;
            self.mode_outcome = Some(outcome);
        }
    }

    fn terminate(&mut self, outcome: ConnectionOutcome) {
        self.scheduled = None;
        let state = std::mem::replace(&mut self.state, State::Idle);
        if let State::Connected {
            mut session,
            channel,
        } = state
        {
            let reason = match &outcome {
                ConnectionOutcome::Closed(reason) => *reason,
                ConnectionOutcome::Ended(_) => CloseReason::EngineEnd,
                ConnectionOutcome::Failed(_) => CloseReason::IoError,
                ConnectionOutcome::NoMatch | ConnectionOutcome::TimedOut => CloseReason::HostStop,
            };
            session.close(session.generation(), reason);
            drop(channel);
            self.remember_session(*session);
        }
        self.collect_mode_outcome();
        if outcome.is_unsupported()
            && let Some(device) = &self.device
        {
            self.unsupported
                .insert(device.address.clone(), outcome.clone());
        }
        self.connection_outcome = Some(outcome);
    }

    fn remember_session(&mut self, session: Session) {
        if session.published_snapshot().is_none() {
            return;
        }
        let address = self
            .device
            .as_ref()
            .expect("device for session")
            .address
            .clone();
        let history = self.stale_snapshots.entry(address).or_default();
        session.merge_publications(history);
    }
}

fn record(
    directory: &Path,
    engine: Box<dyn Engine>,
    header: &trace::Header,
) -> io::Result<Box<dyn Engine>> {
    let file = trace::create_file(directory, header)?;
    Ok(Box::new(trace::Recorder::start(engine, file, header)?))
}

fn select_channel(
    registry: &Registry,
    discovery: &ServiceDiscovery,
) -> Result<(DiscoveredDevice, u8), ConnectionOutcome> {
    let facts = DiscoveredDevice {
        services: discovery.services.iter().map(|&(uuid, _)| uuid).collect(),
        pnp: discovery.pnp.and_then(|(source, vendor, product)| {
            let source = match source {
                0x0001 => PnpSource::Bluetooth,
                0x0002 => PnpSource::Usb,
                _ => return None,
            };
            Some(Pnp {
                source,
                vendor,
                product,
            })
        }),
    };
    let profile = select_profile(registry, &facts, discovery.source)?;
    let channel =
        discovery
            .channel_for(profile.service_uuid())
            .map_err(|_| match discovery.source {
                DiscoverySource::Fresh => ConnectionOutcome::Failed(
                    "Couldn’t find a control channel on this device".into(),
                ),
                DiscoverySource::CachedAfterTimeout => ConnectionOutcome::TimedOut,
            })?;
    Ok((facts, channel))
}

fn select_profile<'a>(
    registry: &'a Registry,
    facts: &DiscoveredDevice,
    source: DiscoverySource,
) -> Result<MatchedPlugin<'a>, ConnectionOutcome> {
    match source {
        DiscoverySource::Fresh => matched_profile(registry.select(facts)),
        DiscoverySource::CachedAfterTimeout => match registry.select_retained(facts) {
            Selection::Matched(profile) => Ok(profile),
            _ => Err(ConnectionOutcome::TimedOut),
        },
    }
}

fn matched_profile(selection: Selection<'_>) -> Result<MatchedPlugin<'_>, ConnectionOutcome> {
    match selection {
        Selection::Matched(profile) => Ok(profile),
        Selection::NoMatch => Err(ConnectionOutcome::NoMatch),
        Selection::Ambiguous => Err(ConnectionOutcome::Failed(
            "Couldn’t identify this device".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use crate::registry::Registration;
    use bluebabel_device_contract::{
        Availability, Battery, BatteryReading, Component, Effect, Engine, Identity, Input, Noise,
        NoiseOption, Section, WriteLevel,
    };
    use uuid::Uuid;

    use super::*;

    const SERVICE: Uuid = Uuid::from_u128(0x234d4b93_033e_4d3c_a8d9_cfc629f688e1);
    const MANIFEST: &str = r#"
format = "0.2"
id = "test-audio"
version = "0.1.0"

[[model]]
id = "usb-device"
service_uuid = "234d4b93-033e-4d3c-a8d9-cfc629f688e1"
pnp = { source = "usb", vendor = 0x1234, product = 0x5678 }
"#;

    #[test]
    fn fresh_sdp_requires_the_typed_pnp_and_one_agreed_channel() {
        let registry = Registry::new(&[Registration {
            manifest: MANIFEST,
            create_engine: |_| panic!("SDP selection must not create an engine"),
        }]);
        let mut discovery = ServiceDiscovery {
            source: DiscoverySource::Fresh,
            services: vec![(SERVICE, 7), (SERVICE, 7)],
            pnp: Some((0x0002, 0x1234, 0x5678)),
        };
        let (facts, channel) = select_channel(&registry, &discovery).unwrap();
        assert_eq!(channel, 7);
        assert_eq!(facts.pnp.unwrap().source, PnpSource::Usb);

        discovery.services.push((SERVICE, 8));
        assert!(select_channel(&registry, &discovery).is_err());
        discovery.services.pop();
        for pnp in [Some((0x0001, 0x1234, 0x5678)), None] {
            discovery.pnp = pnp;
            assert_eq!(
                select_channel(&registry, &discovery).unwrap_err(),
                ConnectionOutcome::NoMatch
            );
        }
    }

    #[test]
    fn timed_out_sdp_uses_only_the_channel_of_a_product_specific_service() {
        const GENERIC: &str = r#"
format = "0.2"
id = "generic-audio"
version = "0.1.0"
[[model]]
id = "generic"
service_uuid = "234d4b93-033e-4d3c-a8d9-cfc629f688e1"
"#;
        let registry = Registry::new(&[MANIFEST, GENERIC].map(|manifest| Registration {
            manifest,
            create_engine: |_| panic!("SDP selection must not create an engine"),
        }));
        let other = Uuid::from_u128(1);
        let mut discovery = ServiceDiscovery {
            source: DiscoverySource::CachedAfterTimeout,
            services: vec![(other, 3), (SERVICE, 11)],
            pnp: Some((0x0002, 0x1234, 0x5678)),
        };
        assert_eq!(select_channel(&registry, &discovery).unwrap().1, 11);
        discovery.services.push((SERVICE, 12));
        assert_eq!(
            select_channel(&registry, &discovery).unwrap_err(),
            ConnectionOutcome::TimedOut
        );
        discovery.services.truncate(1);
        assert_eq!(
            select_channel(&registry, &discovery).unwrap_err(),
            ConnectionOutcome::TimedOut
        );
        discovery.services.push((SERVICE, 11));
        for pnp in [None, Some((0x0002, 0x1234, 0x5679))] {
            discovery.pnp = pnp;
            assert_eq!(
                select_channel(&registry, &discovery).unwrap_err(),
                ConnectionOutcome::TimedOut
            );
        }
        discovery.source = DiscoverySource::Fresh;
        assert_eq!(select_channel(&registry, &discovery).unwrap().1, 11);
    }

    #[test]
    fn an_ended_session_is_described_by_the_reason_its_engine_gave() {
        let described = [
            (
                ConnectionOutcome::Ended(EndReason::Unresponsive),
                "This device didn’t respond",
                false,
            ),
            (
                ConnectionOutcome::Ended(EndReason::Unsupported),
                "This device isn’t supported yet",
                true,
            ),
            (
                ConnectionOutcome::Closed(CloseReason::ReadyTimeout),
                "Connection timed out",
                false,
            ),
        ];
        for (outcome, text, unsupported) in described {
            assert_eq!(outcome.to_string(), text);
            assert_eq!(outcome.is_unsupported(), unsupported);
        }
    }

    #[test]
    fn a_device_known_as_unsupported_stays_so_until_it_is_tried_again() {
        let [first, second] = ["first", "second"].map(|address| PairedDevice {
            name: "Headset".into(),
            address: address.into(),
            class_of_device: None,
        });
        let mut live = Live::new(Registry::new(&[]));
        live.attempt(&first, ConnectionOutcome::NoMatch);
        live.attempt(&second, ConnectionOutcome::TimedOut);
        assert_eq!(
            live.connection_outcome_for("first"),
            Some(&ConnectionOutcome::NoMatch)
        );
        assert_eq!(
            live.connection_outcome_for("second"),
            Some(&ConnectionOutcome::TimedOut)
        );

        // Another attempt decides anew, and other outcomes last as long as the device is
        // the active one.
        live.attempt(&first, ConnectionOutcome::TimedOut);
        assert_eq!(live.connection_outcome_for("second"), None);
        live.attempt(&second, ConnectionOutcome::TimedOut);
        assert_eq!(live.connection_outcome_for("first"), None);
    }

    #[test]
    fn superseded_and_cancelled_waits_cannot_dispatch_a_timeout() {
        let mut live = Live::new(Registry::new(&[]));
        let old = WaitTicket(1);
        let current = WaitTicket(2);
        live.scheduled = Some(ScheduledWait {
            ticket: current,
            deadline: Some(Deadline::Connect(Instant::now())),
        });
        assert!(!live.drive(old, Trigger::Timer));
        assert_eq!(live.scheduled.as_ref().unwrap().ticket, current);

        live.disconnect();
        assert!(!live.drive(current, Trigger::Timer));
        assert!(live.connection_outcome.is_none());
    }

    #[test]
    fn closing_a_partial_session_preserves_previously_published_sections_for_that_device() {
        struct OpeningEffects(Vec<Effect>);

        impl Engine for OpeningEffects {
            fn step(&mut self, input: Input<'_>) -> Vec<Effect> {
                if input == Input::Opened {
                    std::mem::take(&mut self.0)
                } else {
                    Vec::new()
                }
            }
        }

        let closed_session = |effects| {
            let mut session = Session::open(Box::new(OpeningEffects(effects)));
            session.close(session.generation(), CloseReason::HostStop);
            session
        };
        let mut live = Live::new(Registry::new(&[]));
        live.device = Some(PairedDevice {
            name: "Headset".into(),
            address: "first".into(),
            class_of_device: Some(0x240418),
        });
        let reading = BatteryReading {
            component: Component::Headset,
            percent: Some(71),
            charging: Some(false),
        };
        let noise = Noise {
            availability: Availability::Available,
            options: vec![NoiseOption {
                id: "quiet".into(),
                label: "Quiet".into(),
                write: WriteLevel::Verified,
                tag: None,
                restriction: None,
            }],
            current: Some("quiet".into()),
        };
        live.remember_session(closed_session(vec![
            Effect::Publish(Section::Battery(Battery {
                availability: Availability::Available,
                readings: vec![reading],
            })),
            Effect::Publish(Section::Noise(noise.clone())),
        ]));
        live.remember_session(closed_session(vec![]));
        assert!(live.snapshot_is_stale_for("first"));
        assert_eq!(
            live.snapshot_for("first").unwrap().battery.readings,
            [reading]
        );

        let identity = Identity {
            model_name: Some("Headset One".into()),
            firmware: None,
        };
        live.remember_session(closed_session(vec![Effect::Publish(Section::Identity(
            identity.clone(),
        ))]));
        let snapshot = live.snapshot_for("first").unwrap();
        assert_eq!(snapshot.identity, identity);
        assert_eq!(snapshot.battery.readings, [reading]);
        assert_eq!(snapshot.noise, noise);
        assert!(live.snapshot_is_stale_for("first"));
        assert_eq!(live.set_mode("quiet"), Err(RequestError::NotReady));

        live.remember_session(closed_session(vec![Effect::Publish(Section::Battery(
            Battery::default(),
        ))]));
        let snapshot = live.snapshot_for("first").unwrap();
        assert_eq!(snapshot.battery, Battery::default());
        assert_eq!(snapshot.identity, identity);
        assert_eq!(snapshot.noise, noise);

        live.device.as_mut().unwrap().address = "second".into();
        assert!(live.snapshot_for("second").is_none());
        assert!(!live.snapshot_is_stale_for("second"));
        assert!(live.snapshot_is_stale_for("first"));
        let second_identity = Identity {
            model_name: Some("Headset Two".into()),
            firmware: None,
        };
        live.remember_session(closed_session(vec![Effect::Publish(Section::Identity(
            second_identity.clone(),
        ))]));
        let snapshot = live.snapshot_for("second").unwrap();
        assert_eq!(snapshot.identity, second_identity);
        assert_eq!(snapshot.battery, Battery::default());
        assert_eq!(snapshot.noise, Noise::default());
        assert_eq!(live.snapshot_for("first").unwrap().identity, identity);
    }
}
