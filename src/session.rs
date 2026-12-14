//! Drives a plugin on one open byte stream. The transport owner serializes reads,
//! writable notifications, commands and wakeups on the same event loop.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use bluebabel_device_contract::{
    Availability, CloseReason, Effect, EndReason, Engine, Input, NoiseOption, RequestId, Section,
    WriteLevel, WriteOutcome,
};

use crate::DeviceSnapshot;

/// How long an engine has to report `Ready` after `Opened`. Engines can plan their
/// own handshake budgets within the contract's 10,000 ms minimum for this deadline.
pub const READY_TIMEOUT_MS: u32 = 10_000;

/// Whether the host accepts a request for an option at this write level.
pub fn accepts_write(level: WriteLevel, experimental_writes: bool) -> bool {
    match level {
        WriteLevel::Verified => true,
        WriteLevel::Experimental => experimental_writes,
        WriteLevel::None => false,
    }
}

/// Whether the host accepts a request for this option: its write level permits the
/// request and the device sets no restriction on it.
pub fn is_eligible(option: &NoiseOption, experimental_writes: bool) -> bool {
    option.restriction.is_none() && accepts_write(option.write, experimental_writes)
}

/// Identifies the connection that registered a transport callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Generation(u64);

/// A one-shot callback. Its identity changes whenever the engine replaces a timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Wakeup {
    pub at: Instant,
    generation: Generation,
    sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestError {
    NotReady,
    Unavailable,
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestOutcome {
    Engine(WriteOutcome),
    Unconfirmed,
    Interrupted,
}

/// Receives exactly one outcome. A caller can drop the receiver while the write settles.
#[derive(Debug)]
pub struct ModeRequest {
    pub id: RequestId,
    pub result: Receiver<RequestOutcome>,
}

struct Pending {
    id: RequestId,
    target: String,
    deadline: Wakeup,
    result: Sender<RequestOutcome>,
}

#[derive(Clone, Copy, Default)]
struct Publications {
    identity: bool,
    battery: bool,
    noise: bool,
    placement: bool,
}

/// Owns a fresh engine from transport open through its final `Closed` input.
pub struct Session {
    generation: Generation,
    engine: Option<Box<dyn Engine>>,
    clock: Box<dyn Fn() -> Instant + Send>,
    sequence: u64,
    snapshot: DeviceSnapshot,
    publications: Publications,
    ready: bool,
    ready_deadline: Option<Wakeup>,
    experimental_writes: bool,
    closed: Option<CloseReason>,
    end_reason: Option<EndReason>,
    outgoing: VecDeque<Vec<u8>>,
    written: usize,
    timers: HashMap<String, Wakeup>,
    pending: Option<Pending>,
}

impl Session {
    pub fn open(engine: Box<dyn Engine>) -> Self {
        Self::with_clock(engine, Instant::now)
    }

    fn with_clock(engine: Box<dyn Engine>, clock: impl Fn() -> Instant + Send + 'static) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("session generation exhausted");
        let generation = Generation(id);
        // Sequence zero precedes every engine timer and request deadline, and leaves
        // their numbering independent of the ready deadline.
        let ready_deadline = Wakeup {
            at: clock() + Duration::from_millis(u64::from(READY_TIMEOUT_MS)),
            generation,
            sequence: 0,
        };
        let mut session = Self {
            generation,
            engine: Some(engine),
            clock: Box::new(clock),
            sequence: 0,
            snapshot: DeviceSnapshot::default(),
            publications: Publications::default(),
            ready: false,
            ready_deadline: Some(ready_deadline),
            experimental_writes: false,
            closed: None,
            end_reason: None,
            outgoing: VecDeque::new(),
            written: 0,
            timers: HashMap::new(),
            pending: None,
        };
        session.step(Input::Opened);
        session
    }

    pub fn generation(&self) -> Generation {
        self.generation
    }

    pub fn close_reason(&self) -> Option<CloseReason> {
        self.closed
    }

    /// The reason an engine gave when the generation closed with `EngineEnd`.
    pub fn end_reason(&self) -> Option<EndReason> {
        self.end_reason
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Records the user's opt-in for options the plugin has not verified on this model.
    /// The engine receives no input for it.
    pub fn set_experimental_writes(&mut self, enabled: bool) {
        self.experimental_writes = enabled;
    }

    /// The latest complete sections. After close these are the generation's last known readings.
    pub fn snapshot(&self) -> &DeviceSnapshot {
        &self.snapshot
    }

    /// Returns the snapshot once the engine has published at least one section.
    pub fn published_snapshot(&self) -> Option<&DeviceSnapshot> {
        let Publications {
            identity,
            battery,
            noise,
            placement,
        } = self.publications;
        (identity || battery || noise || placement).then_some(&self.snapshot)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn merge_publications(self, history: &mut DeviceSnapshot) {
        let publications = self.publications;
        let snapshot = self.into_snapshot();
        if publications.identity {
            history.identity = snapshot.identity;
        }
        if publications.battery {
            history.battery = snapshot.battery;
        }
        if publications.noise {
            history.noise = snapshot.noise;
        }
        if publications.placement {
            history.placement = snapshot.placement;
        }
    }

    pub fn into_snapshot(mut self) -> DeviceSnapshot {
        self.close(self.generation, CloseReason::HostStop);
        std::mem::take(&mut self.snapshot)
    }

    pub fn pending_request(&self) -> Option<(RequestId, &str)> {
        self.pending.as_ref().map(|p| (p.id, p.target.as_str()))
    }

    pub fn receive(&mut self, generation: Generation, bytes: &[u8]) {
        if generation == self.generation && !bytes.is_empty() {
            self.step(Input::Received(bytes));
        }
    }

    /// Attempts one write from the head of the queue when the stream is writable.
    /// An empty or closed queue returns zero. Transient errors preserve the unwritten tail.
    pub fn write_to(
        &mut self,
        generation: Generation,
        writer: &mut impl Write,
    ) -> io::Result<usize> {
        if generation != self.generation {
            return Ok(0);
        }
        let Some(frame) = self.outgoing.front() else {
            return Ok(0);
        };
        let tail = &frame[self.written..];
        let error = match writer.write(tail) {
            Ok(0) => io::Error::from(io::ErrorKind::WriteZero),
            Ok(n) if n <= tail.len() => {
                self.written += n;
                if self.written == frame.len() {
                    self.outgoing.pop_front();
                    self.written = 0;
                }
                return Ok(n);
            }
            Ok(_) => io::Error::new(io::ErrorKind::InvalidData, "write exceeded buffer length"),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                return Err(error);
            }
            Err(error) => error,
        };
        self.close(generation, CloseReason::IoError);
        Err(error)
    }

    /// Dispatches an eligible option ID, even when it equals the observed mode.
    /// The event loop can poll the result after dispatch or hand it to another task.
    pub fn set_mode(
        &mut self,
        option: &str,
        timeout_ms: NonZeroU32,
    ) -> Result<ModeRequest, RequestError> {
        if !self.ready {
            return Err(RequestError::NotReady);
        }
        let noise = &self.snapshot.noise;
        if noise.availability != Availability::Available
            || !noise
                .options
                .iter()
                .any(|o| o.id == option && is_eligible(o, self.experimental_writes))
        {
            return Err(RequestError::Unavailable);
        }
        if self.pending.is_some() {
            return Err(RequestError::Busy);
        }
        let deadline = self.wakeup_after(timeout_ms.get());
        let id = deadline.sequence;
        let (sender, result) = mpsc::channel();
        self.pending = Some(Pending {
            id,
            target: option.to_owned(),
            deadline,
            result: sender,
        });
        self.step(Input::SetMode {
            request: id,
            option,
            timeout_ms: timeout_ms.get(),
        });
        Ok(ModeRequest { id, result })
    }

    /// Earliest outstanding engine timer, request deadline or ready deadline, in arm
    /// order for ties.
    pub fn next_wakeup(&self) -> Option<Wakeup> {
        self.timers
            .values()
            .copied()
            .chain(self.pending.as_ref().map(|p| p.deadline))
            .chain(self.ready_deadline)
            .min()
    }

    /// Call when the event loop dispatches this scheduled wakeup. A report already
    /// dispatched at the deadline can settle the request before this callback runs.
    pub fn dispatch_wakeup(&mut self, wakeup: Wakeup) {
        if wakeup.generation != self.generation || wakeup.at > (self.clock)() {
            return;
        }
        if self.ready_deadline == Some(wakeup) {
            self.close(self.generation, CloseReason::ReadyTimeout);
        } else if let Some(pending) = self.pending.take_if(|p| p.deadline == wakeup) {
            self.step(Input::Expired(pending.id));
            let _ = pending.result.send(RequestOutcome::Unconfirmed);
        } else if let Some(key) = self
            .timers
            .iter()
            .find_map(|(key, t)| (*t == wakeup).then(|| key.clone()))
        {
            self.timers.remove(&key);
            self.step(Input::TimerFired(&key));
        }
    }

    fn wakeup_after(&mut self, delay_ms: u32) -> Wakeup {
        self.sequence = self
            .sequence
            .checked_add(1)
            .expect("session sequence exhausted");
        Wakeup {
            at: (self.clock)() + Duration::from_millis(u64::from(delay_ms)),
            generation: self.generation,
            sequence: self.sequence,
        }
    }

    fn step(&mut self, input: Input<'_>) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let mut completed = None;
        let mut end = false;
        for effect in engine.step(input) {
            match effect {
                Effect::Send(bytes) => {
                    if !bytes.is_empty() {
                        self.outgoing.push_back(bytes)
                    }
                }
                Effect::Arm { key, delay_ms } => {
                    let wakeup = self.wakeup_after(delay_ms);
                    self.timers.insert(key, wakeup);
                }
                Effect::Cancel(key) => {
                    self.timers.remove(&key);
                }
                Effect::Ready => {
                    self.ready = true;
                    self.ready_deadline = None;
                }
                Effect::Publish(section) => {
                    match &section {
                        Section::Identity(_) => self.publications.identity = true,
                        Section::Battery(_) => self.publications.battery = true,
                        Section::Noise(_) => self.publications.noise = true,
                        Section::Placement(_) => self.publications.placement = true,
                    }
                    self.snapshot.publish(section);
                }
                Effect::Finish { request, outcome } => {
                    if let Some(p) = self.pending.take_if(|p| p.id == request) {
                        completed = Some((p.result, RequestOutcome::Engine(outcome)));
                    }
                }
                Effect::End(reason) => {
                    self.end_reason = Some(reason);
                    end = true;
                    break;
                }
            }
        }
        if let Some((result, outcome)) = completed {
            let _ = result.send(outcome);
        }
        if end {
            self.close(self.generation, CloseReason::EngineEnd);
        }
    }

    /// Ends this generation. The owner releases the underlying transport on close.
    pub fn close(&mut self, generation: Generation, reason: CloseReason) {
        if generation != self.generation {
            return;
        }
        let Some(mut engine) = self.engine.take() else {
            return;
        };
        self.closed = Some(reason);
        self.ready = false;
        self.ready_deadline = None;
        self.outgoing.clear();
        self.written = 0;
        self.timers.clear();
        if let Some(p) = self.pending.take() {
            let _ = p.result.send(RequestOutcome::Interrupted);
        }
        engine.step(Input::Closed(reason));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close(self.generation, CloseReason::HostStop);
    }
}

#[cfg(test)]
mod tests;
