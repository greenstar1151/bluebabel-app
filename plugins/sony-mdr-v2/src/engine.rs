use super::tandem::{self, ACK, DATA, DATA2, Decoder, Frame};
use crate::mdr::{self, Message, Mode, NoiseSettings};
use bluebabel_device_contract::{
    Availability, Battery, BatteryReading, Component, Effect, EndReason, Engine, Identity, Input,
    Placement, PlacementReading, PlacementState, Section, WriteOutcome,
};
use std::collections::VecDeque;

const HANDSHAKE: &str = "sony.handshake";
const ACK_TIMER: &str = "sony.ack";
const ACK_DRAIN: &str = "sony.ack-drain";
const READ_DRAIN: &str = "sony.read-drain";
const READ_RETRY: &str = "sony.read-retry";
const WEAR_RECHECK: &str = "sony.wear-recheck";
const ACK_MS: u32 = 1_000;
const REPLY_MS: u32 = 5_000;
const MAX_ATTEMPTS: u8 = 10;
const RETRY_MS: u32 = 250;
/// Reads spent waiting for the noise settings to settle: five seconds of delays plus the
/// round trips.
const MAX_SETTLE_READS: u8 = 20;
const WEAR_RECHECK_MS: u32 = 1_000;
const WEAR_GET: (u8, [u8; 2]) = (DATA2, [0xf2, 0x00]);

/// Table 1 functions that report battery levels, each with the type of its reports. The
/// rows are the headset, the earbuds and the case. The engine asks for the first function
/// of each row that the headset lists.
const BATTERIES: [[(u8, u8); 2]; 3] = [
    [(0x20, 0x00), (0x28, 0x08)],
    [(0x21, 0x01), (0x29, 0x09)],
    [(0x22, 0x02), (0x2a, 0x0a)],
];
/// Table 1 functions for a noise mode, each with the type of its reports.
const NOISE: [(u8, u8); 4] = [(0x6d, 0x19), (0x6b, 0x17), (0x68, 0x15), (0x67, 0x22)];
/// Table 1 functions for a noise mode whose reports the engine does not decode.
const OTHER_NOISE: [u8; 8] = [0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x6a, 0x6c];

/// How far the engine supports the selected model.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Profile {
    /// Mode changes, restricted by the wear state.
    Wh1000Xm6,
    /// Mode changes without a restriction. The headset does not answer a query for its wear
    /// state, and it accepts the changes when it is not worn.
    Wh1000Xm5,
    /// Any other model. The engine reads the features the headset lists and changes
    /// nothing.
    Family,
    /// A model that has no noise control and yet answers a noise query with a state.
    WithoutNoiseControl,
}

impl Profile {
    /// The report type whose modes the engine changes on this model. Models that share a
    /// type can differ in how they confirm a change, so each model has its own entry.
    fn written_noise(self) -> Option<u8> {
        match self {
            Self::Wh1000Xm6 => Some(0x19),
            Self::Wh1000Xm5 => Some(0x17),
            Self::Family | Self::WithoutNoiseControl => None,
        }
    }

    /// Whether the engine asks for the wear state and the codec, and sends the handshake
    /// queries that go with them.
    fn is_queried_in_full(self) -> bool {
        self == Self::Wh1000Xm6
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Protocol,
    Support { second_table: bool },
    SecondTable,
    Ready,
    Ended,
}

#[derive(Clone, Copy, Default)]
enum Layout {
    #[default]
    Absent,
    Unhandled,
    Known(u8),
}

impl Layout {
    fn kind(self) -> Option<u8> {
        match self {
            Self::Known(kind) => Some(kind),
            _ => None,
        }
    }

    fn availability(self) -> Availability {
        match self {
            Self::Absent => Availability::Unsupported,
            Self::Unhandled | Self::Known(_) => Availability::Available,
        }
    }
}

#[derive(Default)]
struct Features {
    /// The report type to ask for in each row of `BATTERIES`.
    batteries: [Option<u8>; 3],
    codec: bool,
    noise: Layout,
    wear: bool,
}

impl Features {
    /// Takes a feature from the function list alone. Headsets answer some queries for
    /// functions they do not list, with a state that is not theirs.
    fn from_table(profile: Profile, entries: &[u8], second_table: bool) -> Self {
        let (entries, _) = entries.as_chunks::<2>();
        let lists = |id| entries.iter().any(|pair| pair[0] == id);
        let listed = |known: &[(u8, u8)]| {
            let function = known.iter().find(|(id, _)| lists(*id));
            function.map(|(_, kind)| *kind)
        };
        let in_full = profile.is_queried_in_full();
        Self {
            batteries: BATTERIES.map(|row| listed(&row)),
            codec: in_full && lists(0x12),
            noise: if profile == Profile::WithoutNoiseControl {
                Layout::Absent
            } else if let Some(kind) = listed(&NOISE) {
                Layout::Known(kind)
            } else if OTHER_NOISE.into_iter().any(lists) {
                Layout::Unhandled
            } else {
                Layout::Absent
            },
            // A WH-1000XM6 does not list the wear state itself, function f0 on table 2. It
            // lists playback control by wearing, which needs the same sensor, and answers
            // the query. A WH-1000XM5 lists that function as well and gives no answer.
            wear: in_full && second_table && lists(0xf1),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Read {
    Observe,
    Verify(u64),
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Discovery,
    NoiseRead(Read),
    Set(u64),
}

struct Flight {
    bytes: Vec<u8>,
    purpose: Purpose,
    attempts: u8,
    retired: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum WriteStage {
    Queued,
    Sent,
    NeedsRead,
    Reading,
    WaitingToRetry,
}

#[derive(Clone, Copy)]
struct Write {
    id: u64,
    target: Mode,
    stage: WriteStage,
}

/// One MDR V2 session on an ordered RFCOMM stream.
pub struct SonyMdrV2 {
    profile: Profile,
    phase: Phase,
    decoder: Decoder,
    last_received: Option<Frame>,
    tx_seq: u8,
    flight: Option<Flight>,
    queries: VecDeque<(u8, [u8; 2])>,
    identity: Identity,
    features: Features,
    /// The latest readings for each row of `BATTERIES`.
    battery: [Vec<BatteryReading>; 3],
    /// The last settled settings. They stay on display during a transition.
    settings: Option<NoiseSettings>,
    /// The latest noise report came from a transition or could not be read.
    unsettled: bool,
    refresh_needed: bool,
    read: Option<Read>,
    /// `READ_RETRY` is armed for a transition that no write is verifying.
    settling: bool,
    settle_reads: u8,
    placement: Option<PlacementState>,
    write: Option<Write>,
}

impl SonyMdrV2 {
    pub(crate) fn new(profile: Profile) -> Self {
        Self {
            profile,
            phase: Phase::Idle,
            decoder: Decoder::default(),
            last_received: None,
            tx_seq: 0,
            flight: None,
            queries: VecDeque::new(),
            identity: Identity::default(),
            features: Features::default(),
            battery: Default::default(),
            settings: None,
            unsettled: false,
            refresh_needed: false,
            read: None,
            settling: false,
            settle_reads: 0,
            placement: None,
            write: None,
        }
    }

    fn send(&mut self, kind: u8, payload: &[u8], purpose: Purpose, out: &mut Vec<Effect>) {
        debug_assert!(self.flight.is_none());
        let bytes = tandem::encode(kind, self.tx_seq, payload);
        out.push(Effect::Send(bytes.clone()));
        out.push(arm(ACK_TIMER, ACK_MS));
        self.flight = Some(Flight {
            bytes,
            purpose,
            attempts: 1,
            retired: false,
        });
    }

    fn read_noise(&mut self, read: Read, out: &mut Vec<Effect>) {
        debug_assert!(self.read.is_none());
        let Some(kind) = self.features.noise.kind() else {
            return;
        };
        self.read = Some(read);
        self.send(DATA, &[0x66, kind], Purpose::NoiseRead(read), out);
    }

    fn pump(&mut self, out: &mut Vec<Effect>) {
        if self.flight.is_some() {
            return;
        }
        if let Some((kind, payload)) = self.queries.pop_front() {
            self.send(kind, &payload, Purpose::Discovery, out);
            return;
        }
        // A noise GET has no application-level transaction ID. Keep its reply slot
        // until the response arrives, even when its caller has already timed out. Where
        // `READ_DRAIN` is armed, it limits the wait.
        if self.read.is_some() {
            return;
        }
        if self.refresh_needed {
            self.refresh_needed = false;
            self.read_noise(Read::Observe, out);
            return;
        }
        let Some(write) = self.write else { return };
        match write.stage {
            WriteStage::Queued => {
                let settings = self.settings.filter(|_| !self.unsettled);
                if let Some(payload) = settings.and_then(|s| s.set_payload(write.target)) {
                    self.write = Some(Write {
                        stage: WriteStage::Sent,
                        ..write
                    });
                    self.send(DATA, &payload, Purpose::Set(write.id), out);
                } else {
                    self.write = None;
                    out.push(Effect::Finish {
                        request: write.id,
                        outcome: WriteOutcome::Unavailable,
                    });
                }
            }
            WriteStage::NeedsRead => {
                self.write = Some(Write {
                    stage: WriteStage::Reading,
                    ..write
                });
                self.read_noise(Read::Verify(write.id), out);
            }
            WriteStage::Sent | WriteStage::Reading | WriteStage::WaitingToRetry => {}
        }
    }

    fn receive_ack(&mut self, seq: u8, out: &mut Vec<Effect>) {
        if seq == self.tx_seq {
            return;
        }
        let Some(flight) = self.flight.take() else {
            return;
        };
        self.tx_seq = seq;
        out.push(cancel(if flight.retired { ACK_DRAIN } else { ACK_TIMER }));
        if let (Purpose::Set(id), Some(write)) = (flight.purpose, &mut self.write)
            && write.id == id
        {
            write.stage = WriteStage::NeedsRead;
        }
        // A model that is only read can leave a query unanswered. Where the engine changes
        // modes it keeps waiting, because a late answer must not settle a later change.
        if flight.purpose == Purpose::NoiseRead(Read::Observe)
            && self.read == Some(Read::Observe)
            && self.profile.written_noise().is_none()
        {
            out.push(arm(READ_DRAIN, REPLY_MS));
        }
        self.pump(out);
    }

    fn stop_retransmitting(&mut self, purpose: Purpose, out: &mut Vec<Effect>) {
        let Some(flight) = &mut self.flight else {
            return;
        };
        if !flight.retired && flight.purpose == purpose {
            // The sequence bit belongs to this frame until its ACK arrives.
            // Reusing it or retransmitting a retired SET could repeat a write.
            flight.retired = true;
            out.push(cancel(ACK_TIMER));
            out.push(arm(ACK_DRAIN, REPLY_MS));
        }
    }

    fn expire(&mut self, id: u64, out: &mut Vec<Effect>) {
        let Some(write) = self.write.filter(|write| write.id == id) else {
            return;
        };
        self.write = None;
        match write.stage {
            WriteStage::Sent => self.stop_retransmitting(Purpose::Set(id), out),
            WriteStage::Reading => {
                self.stop_retransmitting(Purpose::NoiseRead(Read::Verify(id)), out)
            }
            WriteStage::WaitingToRetry => out.push(cancel(READ_RETRY)),
            WriteStage::Queued | WriteStage::NeedsRead => {}
        }
        if self.read == Some(Read::Verify(id)) {
            // A peer that never answers this older read cannot safely service the
            // next verification in this generation.
            out.push(arm(READ_DRAIN, REPLY_MS));
        } else if write.stage != WriteStage::Queued {
            // Even without a delivery ACK the SET may have altered the device.
            self.refresh_needed = true;
            self.publish_noise(out);
        }
        self.pump(out);
    }

    fn end(&mut self, reason: EndReason, out: &mut Vec<Effect>) {
        self.phase = Phase::Ended;
        out.push(Effect::End(reason));
    }

    fn timeout(&mut self, key: &str, out: &mut Vec<Effect>) {
        match key {
            HANDSHAKE if self.phase != Phase::Ready => self.end(EndReason::Unresponsive, out),
            ACK_DRAIN if self.flight.as_ref().is_some_and(|f| f.retired) => {
                self.end(EndReason::Unresponsive, out)
            }
            READ_DRAIN if matches!(self.read, Some(Read::Verify(id)) if self.write.is_none_or(|w| w.id != id)) => {
                self.end(EndReason::Unresponsive, out)
            }
            READ_DRAIN if self.read == Some(Read::Observe) => {
                if self.settings.is_some() && !self.unsettled {
                    // A notification stated the mode in the meantime.
                    self.read = None;
                } else {
                    self.settings = None;
                    self.noise_report(None, true, out);
                }
                self.pump(out);
            }
            READ_RETRY => {
                if let Some(write) = &mut self.write
                    && write.stage == WriteStage::WaitingToRetry
                {
                    write.stage = WriteStage::NeedsRead;
                    self.pump(out);
                } else if self.settling {
                    self.settling = false;
                    self.settle_reads += 1;
                    self.refresh_needed = true;
                    self.pump(out);
                }
            }
            WEAR_RECHECK => {
                self.read_wear();
                self.pump(out);
            }
            ACK_TIMER => {
                let Some(flight) = self.flight.as_mut().filter(|f| !f.retired) else {
                    return;
                };
                if flight.attempts == MAX_ATTEMPTS {
                    self.end(EndReason::Unresponsive, out);
                } else {
                    flight.attempts += 1;
                    out.push(Effect::Send(flight.bytes.clone()));
                    out.push(arm(ACK_TIMER, ACK_MS));
                }
            }
            _ => {}
        }
    }

    fn ready(&mut self, out: &mut Vec<Effect>) {
        self.phase = Phase::Ready;
        out.push(cancel(HANDSHAKE));
        for kind in self.features.batteries.into_iter().flatten() {
            self.queries.push_back((DATA, [0x22, kind]));
        }
        if self.features.codec {
            self.queries.push_back((DATA, [0x12, 0x02]));
        }
        // Ahead of the noise settings, so that the first modes published carry the
        // restriction of a headset that is not worn. A headset put on or taken off
        // during the handshake has already sent its sign, so the state is read twice.
        self.wear_may_have_changed(out);
        self.refresh_needed = self.features.noise.kind().is_some();
        self.publish_battery(out);
        self.publish_noise(out);
        out.push(Effect::Ready);
    }

    /// Publishes the readings of every row, because each publication replaces the section.
    fn publish_battery(&self, out: &mut Vec<Effect>) {
        out.push(Effect::Publish(Section::Battery(Battery {
            availability: if self.features.batteries.iter().any(Option::is_some) {
                Availability::Available
            } else {
                Availability::Unsupported
            },
            readings: self.battery.concat(),
        })));
    }

    fn writable_base(&self) -> bool {
        let written = self.settings.and_then(NoiseSettings::written_kind);
        written.is_some()
            && written == self.profile.written_noise()
            && !self.unsettled
            && !self.refresh_needed
            && self.read != Some(Read::Observe)
    }

    fn publish_noise(&self, out: &mut Vec<Effect>) {
        let noise = mdr::noise_state(
            self.settings,
            self.features.noise.availability(),
            self.writable_base(),
            self.placement == Some(PlacementState::Removed),
        );
        out.push(Effect::Publish(Section::Noise(noise)));
    }

    fn read_wear(&mut self) {
        if !self.queries.contains(&WEAR_GET) {
            self.queries.push_back(WEAR_GET);
        }
    }

    /// Follows a sign that the headset was put on or taken off. The second read covers a
    /// wear state that changes later than the sign.
    fn wear_may_have_changed(&mut self, out: &mut Vec<Effect>) {
        if self.features.wear {
            self.read_wear();
            out.push(arm(WEAR_RECHECK, WEAR_RECHECK_MS));
        }
    }

    fn observe_wear(&mut self, state: Option<PlacementState>, out: &mut Vec<Effect>) {
        let before = std::mem::replace(&mut self.placement, state);
        if before == state {
            return;
        }
        out.push(Effect::Publish(Section::Placement(Placement {
            availability: Availability::Available,
            readings: state
                .map(|state| PlacementReading {
                    component: Component::Headset,
                    state,
                })
                .into_iter()
                .collect(),
        })));
        if self.settings.is_some() && [before, state].contains(&Some(PlacementState::Removed)) {
            self.publish_noise(out);
        }
    }

    fn noise_report(
        &mut self,
        settings: Option<NoiseSettings>,
        reply: bool,
        out: &mut Vec<Effect>,
    ) {
        let read = if reply { self.read.take() } else { None };
        self.unsettled = settings.is_none();
        if settings.is_some() || !reply {
            self.settle_reads = 0;
        }
        if settings.is_some() || self.settle_reads == MAX_SETTLE_READS {
            self.settings = settings;
        }
        self.publish_noise(out);
        if settings.is_some() && self.settling {
            self.settling = false;
            out.push(cancel(READ_RETRY));
        }
        if let Some(read) = read {
            self.finish_read(read, settings, out);
        }
        if settings.is_none() {
            self.read_until_settled(out);
        }
    }

    /// A report made during a transition carries no usable settings, and the device may
    /// not announce the end of the transition: a WH-1000XM6 that enters or leaves a mode
    /// because it was put on or taken off sends one such report and nothing after it.
    /// Without another read the modes would stay unavailable until the next notification.
    fn read_until_settled(&mut self, out: &mut Vec<Effect>) {
        // A pending read or a write past its queue ends in a report of its own.
        let read_follows = self.read.is_some()
            || self.refresh_needed
            || self.write.is_some_and(|w| w.stage != WriteStage::Queued);
        if !read_follows && !self.settling && self.settle_reads < MAX_SETTLE_READS {
            self.settling = true;
            out.push(arm(READ_RETRY, RETRY_MS));
        }
    }

    fn finish_read(&mut self, read: Read, settings: Option<NoiseSettings>, out: &mut Vec<Effect>) {
        if matches!(read, Read::Verify(_)) || self.profile.written_noise().is_none() {
            out.push(cancel(READ_DRAIN));
        }
        self.stop_retransmitting(Purpose::NoiseRead(read), out);
        if let Read::Verify(id) = read
            && let Some(write) = self
                .write
                .filter(|w| w.id == id && w.stage == WriteStage::Reading)
        {
            let Some(settings) = settings else {
                // A transition or incomplete reply consumes this GET. Wait for the
                // device to settle before issuing another read for the same write.
                self.write = Some(Write {
                    stage: WriteStage::WaitingToRetry,
                    ..write
                });
                out.push(arm(READ_RETRY, RETRY_MS));
                return;
            };
            let outcome = if settings.mode() == write.target {
                WriteOutcome::Confirmed
            } else {
                WriteOutcome::Different
            };
            self.write = None;
            out.push(Effect::Finish {
                request: id,
                outcome,
            });
        }
    }

    fn message(&mut self, table: u8, message: Message<'_>, out: &mut Vec<Effect>) {
        match (table, message) {
            (
                DATA,
                Message::Protocol {
                    table1: true,
                    table2,
                },
            ) if self.phase == Phase::Protocol => {
                let in_full = self.profile.is_queried_in_full();
                self.phase = Phase::Support {
                    second_table: table2 && in_full,
                };
                let queries: &[[u8; 2]] = if in_full {
                    &[[0x02, 0], [0x04, 2], [0x04, 1], [0x04, 3], [0x06, 0]]
                } else {
                    // The firmware, the model name and the function list.
                    &[[0x04, 2], [0x04, 1], [0x06, 0]]
                };
                self.queries
                    .extend(queries.iter().map(|payload| (DATA, *payload)));
                out.push(arm(HANDSHAKE, REPLY_MS));
            }
            (DATA, Message::UnsupportedProtocol | Message::Protocol { table1: false, .. })
                if self.phase == Phase::Protocol =>
            {
                self.end(EndReason::Unsupported, out)
            }
            (DATA, Message::Support(entries)) => {
                if let Phase::Support { second_table } = self.phase {
                    self.features = Features::from_table(self.profile, entries, second_table);
                    if second_table {
                        self.phase = Phase::SecondTable;
                        self.queries.push_back((DATA2, [0x06, 0]));
                        out.push(arm(HANDSHAKE, REPLY_MS));
                    } else {
                        self.ready(out);
                    }
                }
            }
            (DATA2, Message::Support(_)) if self.phase == Phase::SecondTable => self.ready(out),
            (DATA, Message::Model(model)) => {
                self.identity.model_name = Some(model.to_owned());
                out.push(Effect::Publish(Section::Identity(self.identity.clone())));
            }
            (DATA, Message::Firmware(firmware)) => {
                self.identity.firmware = Some(firmware.to_owned());
                out.push(Effect::Publish(Section::Identity(self.identity.clone())));
            }
            (DATA, Message::Battery { kind, readings }) if self.phase == Phase::Ready => {
                let asked = self.features.batteries;
                if let Some(row) = asked.iter().position(|asked| *asked == Some(kind)) {
                    self.battery[row] = readings;
                    self.publish_battery(out);
                }
            }
            (
                DATA,
                Message::Noise {
                    kind,
                    reply,
                    settings,
                },
            ) if self.phase == Phase::Ready && Some(kind) == self.features.noise.kind() => {
                self.noise_report(settings, reply, out);
                if settings.is_none() && !reply {
                    self.wear_may_have_changed(out);
                }
            }
            (DATA2, Message::Wear(state)) if self.phase == Phase::Ready && self.features.wear => {
                self.observe_wear(state, out)
            }
            (DATA, Message::GestureTraining) if self.phase == Phase::Ready => {
                self.wear_may_have_changed(out)
            }
            _ => {}
        }
    }

    fn receive(&mut self, frame: Frame, out: &mut Vec<Effect>) {
        if frame.kind == ACK {
            self.receive_ack(frame.seq, out);
            return;
        }
        out.push(Effect::Send(tandem::encode(ACK, 1 - frame.seq, &[])));
        if self.last_received.as_ref() == Some(&frame) {
            return;
        }
        if let Some(message) = mdr::decode(&frame.payload) {
            self.message(frame.kind, message, out);
        }
        self.last_received = Some(frame);
        if self.phase != Phase::Ended {
            self.pump(out);
        }
    }
}

impl Engine for SonyMdrV2 {
    fn step(&mut self, input: Input<'_>) -> Vec<Effect> {
        let mut out = Vec::new();
        match input {
            Input::Closed(_) => self.phase = Phase::Ended,
            Input::Opened if self.phase == Phase::Idle => {
                self.phase = Phase::Protocol;
                out.push(arm(HANDSHAKE, REPLY_MS));
                self.send(DATA, &[0, 0], Purpose::Discovery, &mut out);
            }
            _ if matches!(self.phase, Phase::Idle | Phase::Ended) => {}
            Input::Opened => {}
            Input::Received(bytes) => {
                for &byte in bytes {
                    if let Some(frame) = self.decoder.push(byte) {
                        self.receive(frame, &mut out);
                        if self.phase == Phase::Ended {
                            break;
                        }
                    }
                }
            }
            Input::TimerFired(key) => self.timeout(key, &mut out),
            Input::Expired(id) => self.expire(id, &mut out),
            Input::SetMode {
                request, option, ..
            } => {
                if self.phase == Phase::Ready
                    && self.writable_base()
                    && self.write.is_none()
                    && let Some(target) = Mode::from_id(option)
                {
                    self.write = Some(Write {
                        id: request,
                        target,
                        stage: WriteStage::Queued,
                    });
                    self.pump(&mut out);
                } else {
                    out.push(Effect::Finish {
                        request,
                        outcome: WriteOutcome::Unavailable,
                    });
                }
            }
        }
        out
    }
}

fn arm(key: &str, delay_ms: u32) -> Effect {
    Effect::Arm {
        key: key.to_owned(),
        delay_ms,
    }
}

fn cancel(key: &str) -> Effect {
    Effect::Cancel(key.to_owned())
}

#[cfg(test)]
mod tests;
