use std::sync::{Arc, Mutex, mpsc::TryRecvError};
use std::time::Duration;

use bluebabel_device_contract::{Identity, Noise, NoiseOption, NoiseTag, Restriction, Section};

use super::*;

#[derive(Debug, PartialEq, Eq)]
enum Event {
    Opened,
    Received(Vec<u8>),
    TimerFired(String),
    SetMode(RequestId, String, u32),
    Expired(RequestId),
    Closed(CloseReason),
}

#[derive(Clone, Default)]
struct Script(Arc<Mutex<ScriptState>>);

#[derive(Default)]
struct ScriptState {
    inputs: Vec<Event>,
    next_effects: Vec<Effect>,
}

impl Script {
    fn respond_with(&self, effects: Vec<Effect>) {
        self.0.lock().unwrap().next_effects = effects;
    }

    fn expect_inputs(&self, expected: &[Event]) {
        assert_eq!(std::mem::take(&mut self.0.lock().unwrap().inputs), expected);
    }
}

impl Engine for Script {
    fn step(&mut self, input: Input<'_>) -> Vec<Effect> {
        let mut script = self.0.lock().unwrap();
        script.inputs.push(match input {
            Input::Opened => Event::Opened,
            Input::Received(bytes) => Event::Received(bytes.to_vec()),
            Input::TimerFired(key) => Event::TimerFired(key.into()),
            Input::SetMode {
                request,
                option,
                timeout_ms,
            } => Event::SetMode(request, option.into(), timeout_ms),
            Input::Expired(request) => Event::Expired(request),
            Input::Closed(reason) => Event::Closed(reason),
        });
        std::mem::take(&mut script.next_effects)
    }
}

#[derive(Clone)]
struct Clock(Arc<Mutex<Instant>>);

impl Clock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }

    fn advance(&self, ms: u64) {
        *self.0.lock().unwrap() += Duration::from_millis(ms);
    }
}

fn open(effects: Vec<Effect>) -> (Session, Clock, Script) {
    let clock = Clock(Arc::new(Mutex::new(Instant::now())));
    let (session, script) = open_with_clock(&clock, effects);
    (session, clock, script)
}

fn open_with_clock(clock: &Clock, effects: Vec<Effect>) -> (Session, Script) {
    let script = Script::default();
    script.respond_with(effects);
    let clock = clock.clone();
    let session = Session::with_clock(Box::new(script.clone()), move || clock.now());
    script.expect_inputs(&[Event::Opened]);
    (session, script)
}

fn modes(current: &str) -> Effect {
    Effect::Publish(Section::Noise(Noise {
        availability: Availability::Available,
        options: [
            ("street", WriteLevel::Verified, NoiseTag::Ambient),
            ("office", WriteLevel::Verified, NoiseTag::Ambient),
            ("locked", WriteLevel::None, NoiseTag::Off),
        ]
        .into_iter()
        .map(|(id, write, tag)| NoiseOption {
            id: id.into(),
            label: id.into(),
            write,
            tag: Some(tag),
            restriction: None,
        })
        .collect(),
        current: Some(current.into()),
    }))
}

fn arm(key: &str, delay_ms: u32) -> Effect {
    Effect::Arm {
        key: key.into(),
        delay_ms,
    }
}

fn finish(request: RequestId, outcome: WriteOutcome) -> Effect {
    Effect::Finish { request, outcome }
}

fn timeout() -> NonZeroU32 {
    NonZeroU32::new(10).unwrap()
}

fn expect_outcome(request: &ModeRequest, expected: RequestOutcome) {
    assert_eq!(request.result.try_recv(), Ok(expected));
    assert!(request.result.try_recv().is_err());
}

#[test]
fn mode_gate_checks_readiness_then_availability_then_busy() {
    let (mut session, _, script) = open(vec![modes("street")]);
    let generation = session.generation();
    assert_eq!(session.snapshot().noise.current.as_deref(), Some("street"));
    assert_eq!(
        session.set_mode("missing", timeout()).err(),
        Some(RequestError::NotReady)
    );
    assert_eq!(
        session.set_mode("street", timeout()).err(),
        Some(RequestError::NotReady)
    );
    script.expect_inputs(&[]);

    script.respond_with(vec![
        Effect::Ready,
        Effect::Publish(Section::Noise(Noise {
            availability: Availability::Unsupported,
            ..Noise::default()
        })),
    ]);
    session.receive(generation, b"unsupported");
    assert!(session.is_ready());
    assert_eq!(
        session.set_mode("street", timeout()).err(),
        Some(RequestError::Unavailable)
    );
    script.expect_inputs(&[Event::Received(b"unsupported".to_vec())]);

    script.respond_with(vec![modes("street"), Effect::Ready]);
    session.receive(generation, b"capabilities");
    let current = session.set_mode("street", timeout()).unwrap();
    assert_eq!(current.result.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(session.pending_request(), Some((current.id, "street")));
    for option in ["ambient", "missing", "locked"] {
        assert_eq!(
            session.set_mode(option, timeout()).err(),
            Some(RequestError::Unavailable)
        );
    }
    assert_eq!(
        session.set_mode("office", timeout()).err(),
        Some(RequestError::Busy)
    );
    script.expect_inputs(&[
        Event::Received(b"capabilities".to_vec()),
        Event::SetMode(current.id, "street".into(), 10),
    ]);

    script.respond_with(vec![
        modes("street"),
        finish(current.id, WriteOutcome::Confirmed),
    ]);
    session.receive(generation, b"current report");
    expect_outcome(&current, RequestOutcome::Engine(WriteOutcome::Confirmed));
    let alternative = session.set_mode("office", timeout()).unwrap();
    assert_ne!(alternative.id, current.id);
    assert_eq!(session.pending_request(), Some((alternative.id, "office")));
    assert_eq!(session.snapshot().noise.current.as_deref(), Some("street"));
    script.expect_inputs(&[
        Event::Received(b"current report".to_vec()),
        Event::SetMode(alternative.id, "office".into(), 10),
    ]);

    script.respond_with(vec![Effect::Publish(Section::Noise(Noise::default()))]);
    session.receive(generation, b"capability lost");
    assert_eq!(session.snapshot().noise, Noise::default());
    assert_eq!(session.pending_request(), Some((alternative.id, "office")));
    assert_eq!(alternative.result.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(
        session.set_mode("street", timeout()).err(),
        Some(RequestError::Unavailable)
    );
    script.expect_inputs(&[Event::Received(b"capability lost".to_vec())]);
}

#[test]
fn replaced_or_cancelled_timer_tickets_are_inert_and_live_tickets_fire_once() {
    let (mut session, clock, script) = open(vec![Effect::Ready, arm("reply", 6)]);
    let generation = session.generation();
    let original = session.next_wakeup().unwrap();
    clock.advance(1);
    script.respond_with(vec![arm("reply", 5)]);
    session.receive(generation, b"replace");
    let replacement = session.next_wakeup().unwrap();
    assert_eq!(original.at, replacement.at);
    clock.advance(5);
    session.dispatch_wakeup(original);
    assert_eq!(session.next_wakeup().unwrap().at, replacement.at);
    script.respond_with(vec![Effect::Cancel("reply".into())]);
    session.receive(generation, b"cancel");
    session.dispatch_wakeup(replacement);
    assert!(session.next_wakeup().is_none());
    script.expect_inputs(&[
        Event::Received(b"replace".to_vec()),
        Event::Received(b"cancel".to_vec()),
    ]);

    script.respond_with(vec![arm("reply", 2)]);
    session.receive(generation, b"arm");
    let current = session.next_wakeup().unwrap();
    assert_eq!(current.at, clock.now() + Duration::from_millis(2));
    clock.advance(2);
    session.dispatch_wakeup(current);
    session.dispatch_wakeup(current);
    assert!(session.next_wakeup().is_none());
    script.expect_inputs(&[
        Event::Received(b"arm".to_vec()),
        Event::TimerFired("reply".into()),
    ]);
}

#[test]
fn the_ready_deadline_closes_a_generation_that_stays_in_its_handshake() {
    let (mut session, clock, script) = open(vec![arm("handshake", 60_000)]);
    let deadline = session.next_wakeup().unwrap();
    assert_eq!(
        deadline.at,
        clock.now() + Duration::from_millis(u64::from(READY_TIMEOUT_MS))
    );

    clock.advance(u64::from(READY_TIMEOUT_MS) - 1);
    session.dispatch_wakeup(deadline);
    assert_eq!(session.close_reason(), None);

    clock.advance(1);
    session.dispatch_wakeup(deadline);
    assert_eq!(session.close_reason(), Some(CloseReason::ReadyTimeout));
    assert_eq!(session.end_reason(), None);
    assert!(session.next_wakeup().is_none());
    script.expect_inputs(&[Event::Closed(CloseReason::ReadyTimeout)]);
}

#[test]
fn ready_disarms_the_ready_deadline() {
    let (mut session, clock, script) = open(vec![]);
    let generation = session.generation();
    let deadline = session.next_wakeup().unwrap();

    script.respond_with(vec![Effect::Ready]);
    session.receive(generation, b"hello");
    assert!(session.next_wakeup().is_none());

    clock.advance(u64::from(READY_TIMEOUT_MS));
    session.dispatch_wakeup(deadline);
    assert!(session.is_ready());
    assert_eq!(session.close_reason(), None);
    script.expect_inputs(&[Event::Received(b"hello".to_vec())]);
}

#[test]
fn an_experimental_option_is_eligible_only_with_the_opt_in() {
    let options = [
        ("quiet", WriteLevel::Verified),
        ("outside", WriteLevel::Experimental),
        ("locked", WriteLevel::None),
    ]
    .into_iter()
    .map(|(id, write)| NoiseOption {
        id: id.into(),
        label: id.into(),
        write,
        tag: None,
        restriction: None,
    })
    .collect();
    let (mut session, _, script) = open(vec![
        Effect::Ready,
        Effect::Publish(Section::Noise(Noise {
            availability: Availability::Available,
            options,
            current: Some("locked".into()),
        })),
    ]);

    for option in ["outside", "locked"] {
        assert_eq!(
            session.set_mode(option, timeout()).err(),
            Some(RequestError::Unavailable)
        );
    }
    script.expect_inputs(&[]);

    session.set_experimental_writes(true);
    assert_eq!(
        session.set_mode("locked", timeout()).err(),
        Some(RequestError::Unavailable)
    );
    let request = session.set_mode("outside", timeout()).unwrap();
    assert_eq!(session.pending_request(), Some((request.id, "outside")));
    assert_eq!(session.snapshot().noise.current.as_deref(), Some("locked"));
    script.expect_inputs(&[Event::SetMode(request.id, "outside".into(), 10)]);
}

#[test]
fn a_restricted_option_is_ineligible_until_the_restriction_lifts() {
    let noise = |restriction| {
        let options = [("quiet", restriction), ("outside", None)]
            .into_iter()
            .map(|(id, restriction)| NoiseOption {
                id: id.into(),
                label: id.into(),
                write: WriteLevel::Verified,
                tag: None,
                restriction,
            })
            .collect();
        Effect::Publish(Section::Noise(Noise {
            availability: Availability::Available,
            options,
            current: Some("outside".into()),
        }))
    };
    let (mut session, _, script) =
        open(vec![Effect::Ready, noise(Some(Restriction::NeedsBothWorn))]);

    // The opt-in for experimental writes does not override the device's condition.
    for experimental_writes in [false, true] {
        session.set_experimental_writes(experimental_writes);
        assert_eq!(
            session.set_mode("quiet", timeout()).err(),
            Some(RequestError::Unavailable)
        );
    }
    script.expect_inputs(&[]);
    assert_eq!(session.snapshot().noise.current.as_deref(), Some("outside"));

    script.respond_with(vec![noise(None)]);
    session.receive(session.generation(), &[1]);
    script.expect_inputs(&[Event::Received(vec![1])]);
    let request = session.set_mode("quiet", timeout()).unwrap();
    script.expect_inputs(&[Event::SetMode(request.id, "quiet".into(), 10)]);
}

#[test]
fn finish_dispatched_before_the_deadline_callback_settles_the_request() {
    let (mut session, clock, script) = open(vec![Effect::Ready, modes("street")]);
    let generation = session.generation();
    let request = session.set_mode("office", timeout()).unwrap();
    let deadline = session.next_wakeup().unwrap();
    clock.advance(10);
    assert_eq!(deadline.at, clock.now());

    script.respond_with(vec![
        modes("office"),
        finish(request.id, WriteOutcome::Confirmed),
        finish(request.id, WriteOutcome::Different),
        Effect::End(EndReason::Unresponsive),
    ]);
    session.receive(generation, b"report");
    session.dispatch_wakeup(deadline);
    expect_outcome(&request, RequestOutcome::Engine(WriteOutcome::Confirmed));
    assert_eq!(session.close_reason(), Some(CloseReason::EngineEnd));
    assert_eq!(session.snapshot().noise.current.as_deref(), Some("office"));
    assert!(session.pending_request().is_none());
    assert!(session.next_wakeup().is_none());
    script.expect_inputs(&[
        Event::SetMode(request.id, "office".into(), 10),
        Event::Received(b"report".to_vec()),
        Event::Closed(CloseReason::EngineEnd),
    ]);
}

#[test]
fn deadline_dispatched_before_finish_settles_only_the_expired_request() {
    let (mut session, clock, script) = open(vec![Effect::Ready, modes("street")]);
    let generation = session.generation();
    let expired = session.set_mode("office", timeout()).unwrap();
    let deadline = session.next_wakeup().unwrap();
    clock.advance(10);

    script.respond_with(vec![finish(expired.id, WriteOutcome::Confirmed)]);
    session.dispatch_wakeup(deadline);
    expect_outcome(&expired, RequestOutcome::Unconfirmed);
    let next = session.set_mode("office", timeout()).unwrap();
    let foreign = !next.id;
    assert_ne!(expired.id, next.id);
    script.respond_with(vec![
        modes("office"),
        finish(expired.id, WriteOutcome::Confirmed),
        finish(foreign, WriteOutcome::Refused),
    ]);
    session.receive(generation, b"late report");
    session.dispatch_wakeup(deadline);
    assert_eq!(session.snapshot().noise.current.as_deref(), Some("office"));
    assert_eq!(session.pending_request(), Some((next.id, "office")));
    assert_eq!(next.result.try_recv(), Err(TryRecvError::Empty));
    script.expect_inputs(&[
        Event::SetMode(expired.id, "office".into(), 10),
        Event::Expired(expired.id),
        Event::SetMode(next.id, "office".into(), 10),
        Event::Received(b"late report".to_vec()),
    ]);
}

struct ShortWriter {
    capacity: usize,
    bytes: Vec<u8>,
}

impl Write for ShortWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = bytes.len().min(self.capacity);
        self.bytes.extend_from_slice(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn expiry_keeps_the_rest_of_a_partial_send_ahead_of_later_sends() {
    let (mut session, clock, script) = open(vec![Effect::Ready, modes("street")]);
    let generation = session.generation();
    script.respond_with(vec![Effect::Send(vec![1, 2, 3, 4, 5]), arm("retry", 20)]);
    let request = session.set_mode("office", timeout()).unwrap();
    let mut writer = ShortWriter {
        capacity: 2,
        bytes: Vec::new(),
    };
    assert_eq!(session.write_to(generation, &mut writer).unwrap(), 2);
    assert_eq!(writer.bytes, [1, 2]);

    clock.advance(10);
    script.respond_with(vec![
        Effect::Cancel("retry".into()),
        Effect::Send(vec![6, 7]),
    ]);
    session.dispatch_wakeup(session.next_wakeup().unwrap());
    expect_outcome(&request, RequestOutcome::Unconfirmed);
    assert!(session.next_wakeup().is_none());
    while session.write_to(generation, &mut writer).unwrap() > 0 {}
    assert_eq!(writer.bytes, [1, 2, 3, 4, 5, 6, 7]);
    script.expect_inputs(&[
        Event::SetMode(request.id, "office".into(), 10),
        Event::Expired(request.id),
    ]);
}

#[test]
fn end_interrupts_and_late_callbacks_cannot_affect_a_fresh_generation() {
    let (mut closed, clock, old_script) = open(vec![Effect::Ready, modes("street")]);
    let old_generation = closed.generation();
    old_script.respond_with(vec![Effect::Send(vec![1, 2])]);
    let interrupted = closed.set_mode("office", timeout()).unwrap();
    let old_deadline = closed.next_wakeup().unwrap();
    old_script.respond_with(vec![arm("reply", 5)]);
    closed.receive(old_generation, b"arm");
    let old_wakeup = closed.next_wakeup().unwrap();
    let identity = Identity {
        model_name: Some("Earbuds".into()),
        firmware: None,
    };
    old_script.respond_with(vec![
        Effect::Publish(Section::Identity(identity.clone())),
        Effect::End(EndReason::Unresponsive),
    ]);
    closed.receive(old_generation, b"end");
    assert_eq!(closed.close_reason(), Some(CloseReason::EngineEnd));
    assert_eq!(closed.end_reason(), Some(EndReason::Unresponsive));
    assert!(!closed.is_ready());
    assert_eq!(closed.snapshot().identity, identity);
    assert!(closed.pending_request().is_none());
    assert!(closed.next_wakeup().is_none());
    expect_outcome(&interrupted, RequestOutcome::Interrupted);
    assert_eq!(
        closed.set_mode("office", timeout()).err(),
        Some(RequestError::NotReady)
    );

    let (mut fresh, fresh_script) =
        open_with_clock(&clock, vec![Effect::Ready, Effect::Send(vec![3])]);
    let fresh_generation = fresh.generation();
    assert_ne!(old_generation, fresh_generation);
    assert_eq!(fresh.snapshot().identity, Identity::default());
    assert_eq!(fresh.snapshot().noise, Noise::default());
    assert_eq!(
        fresh.set_mode("office", timeout()).err(),
        Some(RequestError::Unavailable)
    );
    fresh_script.respond_with(vec![modes("street")]);
    fresh.receive(fresh_generation, b"capabilities");
    let pending = fresh.set_mode("office", timeout()).unwrap();
    let fresh_deadline = fresh.next_wakeup().unwrap();
    assert_eq!(old_deadline.at, fresh_deadline.at);
    fresh_script.respond_with(vec![arm("reply", 5)]);
    fresh.receive(fresh_generation, b"arm");
    let fresh_wakeup = fresh.next_wakeup().unwrap();
    assert_eq!(old_wakeup.at, fresh_wakeup.at);

    clock.advance(5);
    let mut bytes = Vec::new();
    for session in [&mut closed, &mut fresh] {
        session.receive(old_generation, b"late");
        session.close(old_generation, CloseReason::Disconnected);
        session.dispatch_wakeup(old_wakeup);
        assert_eq!(session.write_to(old_generation, &mut bytes).unwrap(), 0);
    }
    assert!(bytes.is_empty());
    assert_eq!(fresh.close_reason(), None);
    assert_eq!(fresh.write_to(fresh_generation, &mut bytes).unwrap(), 1);
    assert_eq!(bytes, [3]);
    fresh.dispatch_wakeup(fresh_wakeup);
    clock.advance(5);
    fresh.dispatch_wakeup(old_deadline);
    assert_eq!(fresh.next_wakeup().unwrap(), fresh_deadline);
    assert_eq!(fresh.pending_request(), Some((pending.id, "office")));
    assert_eq!(pending.result.try_recv(), Err(TryRecvError::Empty));
    fresh.close(fresh_generation, CloseReason::Disconnected);
    expect_outcome(&pending, RequestOutcome::Interrupted);
    fresh_script.expect_inputs(&[
        Event::Received(b"capabilities".to_vec()),
        Event::SetMode(pending.id, "office".into(), 10),
        Event::Received(b"arm".to_vec()),
        Event::TimerFired("reply".into()),
        Event::Closed(CloseReason::Disconnected),
    ]);
    old_script.expect_inputs(&[
        Event::SetMode(interrupted.id, "office".into(), 10),
        Event::Received(b"arm".to_vec()),
        Event::Received(b"end".to_vec()),
        Event::Closed(CloseReason::EngineEnd),
    ]);
}

struct FailingWriter(io::ErrorKind);

impl Write for FailingWriter {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(self.0.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn transient_io_errors_preserve_the_queue_and_fatal_errors_interrupt() {
    let (mut session, _, script) = open(vec![Effect::Ready, modes("street")]);
    let generation = session.generation();
    script.respond_with(vec![Effect::Send(vec![1, 2, 3])]);
    let request = session.set_mode("office", timeout()).unwrap();
    for kind in [io::ErrorKind::WouldBlock, io::ErrorKind::Interrupted] {
        let error = session
            .write_to(generation, &mut FailingWriter(kind))
            .unwrap_err();
        assert_eq!(error.kind(), kind);
        assert_eq!(session.close_reason(), None);
        assert_eq!(request.result.try_recv(), Err(TryRecvError::Empty));
    }
    let mut writer = ShortWriter {
        capacity: 2,
        bytes: Vec::new(),
    };
    assert_eq!(session.write_to(generation, &mut writer).unwrap(), 2);
    assert_eq!(writer.bytes, [1, 2]);
    let error = session
        .write_to(generation, &mut FailingWriter(io::ErrorKind::BrokenPipe))
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(session.close_reason(), Some(CloseReason::IoError));
    expect_outcome(&request, RequestOutcome::Interrupted);
    assert!(session.next_wakeup().is_none());
    assert_eq!(session.write_to(generation, &mut writer).unwrap(), 0);
    assert_eq!(writer.bytes, [1, 2]);
    script.expect_inputs(&[
        Event::SetMode(request.id, "office".into(), 10),
        Event::Closed(CloseReason::IoError),
    ]);
}

#[test]
fn a_zero_byte_write_with_pending_data_is_an_io_failure() {
    let (mut session, _, script) = open(vec![Effect::Send(vec![1])]);
    let generation = session.generation();
    let mut writer = ShortWriter {
        capacity: 0,
        bytes: Vec::new(),
    };
    let error = session.write_to(generation, &mut writer).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WriteZero);
    assert_eq!(session.close_reason(), Some(CloseReason::IoError));
    script.expect_inputs(&[Event::Closed(CloseReason::IoError)]);
}
