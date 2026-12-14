use super::tandem::{self, ACK, DATA, DATA2, Decoder, Frame};
use crate::mdr::{self, Message, Mode, NoiseSettings};
use bluebabel_device_contract::{
    Availability, Battery, Effect, EndReason, Engine, Identity, Input, Section, WriteOutcome,
};
use std::collections::VecDeque;

const HANDSHAKE: &str = "sony.handshake";
const ACK_TIMER: &str = "sony.ack";
const ACK_DRAIN: &str = "sony.ack-drain";
const READ_DRAIN: &str = "sony.read-drain";
const READ_RETRY: &str = "sony.read-retry";
const ACK_MS: u32 = 1_000;
const REPLY_MS: u32 = 5_000;
const MAX_ATTEMPTS: u8 = 10;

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
    fn discover(entries: &[[u8; 2]], known: &[(u8, u8)], other: &[u8]) -> Self {
        let has = |id| entries.iter().any(|pair| pair[0] == id);
        if let Some((_, layout)) = known.iter().find(|(id, _)| has(*id)) {
            Self::Known(*layout)
        } else if other.iter().copied().any(has) {
            Self::Unhandled
        } else {
            Self::Absent
        }
    }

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
    battery: Layout,
    codec: bool,
    noise: Layout,
}

impl Features {
    fn from_table(entries: &[u8]) -> Self {
        let (entries, _) = entries.as_chunks::<2>();
        Self {
            battery: Layout::discover(entries, &[(0x20, 0), (0x28, 8)], &[0x21, 0x22, 0x29, 0x2a]),
            codec: entries.iter().any(|pair| pair[0] == 0x12),
            noise: Layout::discover(entries, &[(0x6d, 0x19)], &[0x67, 0x68, 0x6b]),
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
    phase: Phase,
    decoder: Decoder,
    last_received: Option<Frame>,
    tx_seq: u8,
    flight: Option<Flight>,
    queries: VecDeque<(u8, [u8; 2])>,
    identity: Identity,
    features: Features,
    settings: Option<NoiseSettings>,
    refresh_needed: bool,
    read: Option<Read>,
    write: Option<Write>,
}

impl SonyMdrV2 {
    pub(crate) fn new() -> Self {
        Self {
            phase: Phase::Idle,
            decoder: Decoder::default(),
            last_received: None,
            tx_seq: 0,
            flight: None,
            queries: VecDeque::new(),
            identity: Identity::default(),
            features: Features::default(),
            settings: None,
            refresh_needed: false,
            read: None,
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
        self.read = Some(read);
        self.send(DATA, &[0x66, 0x19], Purpose::NoiseRead(read), out);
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
        // until the response arrives, even when its caller has already timed out.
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
                if let Some(settings) = self.settings {
                    self.write = Some(Write {
                        stage: WriteStage::Sent,
                        ..write
                    });
                    self.send(
                        DATA,
                        &settings.set_payload(write.target),
                        Purpose::Set(write.id),
                        out,
                    );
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
            READ_RETRY => {
                if let Some(write) = &mut self.write
                    && write.stage == WriteStage::WaitingToRetry
                {
                    write.stage = WriteStage::NeedsRead;
                    self.pump(out);
                }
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
        if let Some(kind) = self.features.battery.kind() {
            self.queries.push_back((DATA, [0x22, kind]));
        }
        if self.features.codec {
            self.queries.push_back((DATA, [0x12, 0x02]));
        }
        self.refresh_needed = self.features.noise.kind().is_some();
        out.push(Effect::Publish(Section::Battery(Battery {
            availability: self.features.battery.availability(),
            readings: Vec::new(),
        })));
        self.publish_noise(out);
        out.push(Effect::Ready);
    }

    fn writable_base(&self) -> bool {
        self.settings.is_some() && !self.refresh_needed && self.read != Some(Read::Observe)
    }

    fn publish_noise(&self, out: &mut Vec<Effect>) {
        let noise = mdr::noise_state(
            self.settings,
            self.features.noise.availability(),
            self.writable_base(),
        );
        out.push(Effect::Publish(Section::Noise(noise)));
    }

    fn noise_report(
        &mut self,
        settings: Option<NoiseSettings>,
        reply: bool,
        out: &mut Vec<Effect>,
    ) {
        self.settings = settings;
        let read = if reply { self.read.take() } else { None };
        self.publish_noise(out);
        let Some(read) = read else { return };
        if matches!(read, Read::Verify(_)) {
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
                out.push(arm(READ_RETRY, 250));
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
                self.phase = Phase::Support {
                    second_table: table2,
                };
                self.queries.extend(
                    [[0x02, 0], [0x04, 2], [0x04, 1], [0x04, 3], [0x06, 0]]
                        .map(|payload| (DATA, payload)),
                );
                out.push(arm(HANDSHAKE, REPLY_MS));
            }
            (DATA, Message::UnsupportedProtocol | Message::Protocol { table1: false, .. })
                if self.phase == Phase::Protocol =>
            {
                self.end(EndReason::Unsupported, out)
            }
            (DATA, Message::Support(entries)) => {
                if let Phase::Support { second_table } = self.phase {
                    self.features = Features::from_table(entries);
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
            (DATA, Message::Battery { kind, reading })
                if self.phase == Phase::Ready && Some(kind) == self.features.battery.kind() =>
            {
                out.push(Effect::Publish(Section::Battery(Battery {
                    availability: Availability::Available,
                    readings: vec![reading],
                })));
            }
            (DATA, Message::Noise { settings, reply })
                if self.phase == Phase::Ready && self.features.noise.kind().is_some() =>
            {
                self.noise_report(Some(settings), reply, out);
            }
            (DATA, Message::UnsettledNoise { reply })
                if self.phase == Phase::Ready && self.features.noise.kind().is_some() =>
            {
                self.noise_report(None, reply, out);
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
