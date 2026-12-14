use super::*;
use bluebabel_device_contract::WriteLevel;

#[test]
fn lost_ack_reuses_the_sequence_and_ends_at_the_attempt_limit() {
    let mut engine = SonyMdrV2::new();
    let opened = engine.step(Input::Opened);
    let send = Effect::Send(tandem::encode(DATA, 0, &[0, 0]));
    assert!(opened.contains(&send));
    let wrong_ack = tandem::encode(ACK, 0, &[]);
    assert!(engine.step(Input::Received(&wrong_ack)).is_empty());
    for _ in 1..MAX_ATTEMPTS {
        assert_eq!(
            engine.step(Input::TimerFired(ACK_TIMER)),
            [send.clone(), arm(ACK_TIMER, ACK_MS)]
        );
    }
    assert_eq!(
        engine.step(Input::TimerFired(ACK_TIMER)),
        [Effect::End(EndReason::Unresponsive)]
    );
    assert!(engine.step(Input::TimerFired(ACK_TIMER)).is_empty());
}

#[test]
fn unsupported_dialect_terminates_before_the_next_frame_in_the_stream() {
    let mut engine = SonyMdrV2::new();
    engine.step(Input::Opened);
    let stream = [
        tandem::encode(DATA, 1, &[0x01, 0, 0x40, 0x10]),
        tandem::encode(DATA, 0, &[0x01, 0, 3, 0, 0x30, 0x32, 0, 0]),
    ]
    .concat();
    assert_eq!(
        engine.step(Input::Received(&stream)),
        [
            Effect::Send(tandem::encode(ACK, 0, &[])),
            Effect::End(EndReason::Unsupported),
        ]
    );
}

#[test]
fn missing_support_suppresses_unsolicited_battery_and_mode_reports() {
    let mut engine = SonyMdrV2::new();
    engine.step(Input::Opened);
    let protocol = tandem::encode(DATA, 0, &[0x01, 0, 3, 0, 0x30, 0x32, 0, 1]);
    engine.step(Input::Received(&protocol));
    let wrong_table = tandem::encode(DATA2, 1, &[7, 0, 2, 0x20, 0xff, 0x6d, 0x0b]);
    let ignored = engine.step(Input::Received(&wrong_table));
    assert_eq!(ignored, [Effect::Send(tandem::encode(ACK, 0, &[]))]);
    let no_features = tandem::encode(DATA, 1, &[7, 0, 0]);
    let init = engine.step(Input::Received(&no_features));
    assert!(init.contains(&Effect::Ready));
    assert!(init.iter().any(|e| matches!(e, Effect::Publish(Section::Battery(b)) if b.availability == Availability::Unsupported)));
    assert!(init.iter().any(|e| matches!(e, Effect::Publish(Section::Noise(n)) if n.availability == Availability::Unsupported)));
    for frame in [
        tandem::encode(DATA, 0, &[0x25, 0, 91, 0]),
        tandem::encode(DATA, 1, &[0x69, 0x19, 1, 1, 1, 0, 20, 0, 0]),
    ] {
        for _ in 0..2 {
            let effects = engine.step(Input::Received(&frame));
            assert!(matches!(effects.as_slice(), [Effect::Send(_)]));
        }
    }
}

// Start at the first type-0x19 GET. The recorded integration test exercises the
// handshake that selects this layout and enters the same state.
fn probing_noise() -> SonyMdrV2 {
    let mut engine = SonyMdrV2::new();
    engine.phase = Phase::Ready;
    engine.features.noise = Layout::Known(0x19);
    engine.read_noise(Read::Observe, &mut Vec::new());
    engine.step(Input::Received(&tandem::encode(ACK, 1, &[])));
    engine
}

const OFF: &[u8] = &[0x67, 0x19, 1, 0, 1, 0, 20, 0, 0];
const IN_TRANSITION: &[u8] = &[0x67, 0x19, 0, 1, 1, 0, 20, 0, 0];
const AMBIENT_PUSH: &[u8] = &[0x69, 0x19, 1, 1, 1, 0, 20, 0, 0];

fn request() -> Input<'static> {
    Input::SetMode {
        request: 23,
        option: "ambient",
        timeout_ms: 2_000,
    }
}

#[test]
fn an_unacknowledged_expired_set_does_not_retransmit_or_reuse_its_sequence() {
    let mut engine = probing_noise();
    engine.step(Input::Received(&tandem::encode(DATA, 0, OFF)));
    let write = engine.step(request());
    assert!(matches!(write.first(), Some(Effect::Send(_))));
    let expired = engine.step(Input::Expired(23));
    assert!(expired.contains(&cancel(ACK_TIMER)));
    assert!(expired.contains(&arm(ACK_DRAIN, REPLY_MS)));
    assert!(expired.iter().all(|e| !matches!(e, Effect::Send(_))));
    assert!(engine.step(Input::TimerFired(ACK_TIMER)).is_empty());
    assert_eq!(
        engine.step(Input::TimerFired(ACK_DRAIN)),
        [Effect::End(EndReason::Unresponsive)]
    );
}

#[test]
fn a_duplicate_device_report_is_acknowledged_and_published_once() {
    let mut engine = probing_noise();
    let report = tandem::encode(DATA, 1, OFF);
    let first = engine.step(Input::Received(&report));
    let ack = Effect::Send(tandem::encode(ACK, 0, &[]));
    assert_eq!(first.first(), Some(&ack));
    assert!(
        first
            .iter()
            .any(|effect| matches!(effect, Effect::Publish(Section::Noise(_))))
    );
    assert_eq!(engine.step(Input::Received(&report)), [ack]);
}

#[test]
fn a_transitional_discovery_reply_frees_the_slot_for_a_later_write() {
    let mut engine = probing_noise();
    engine.step(Input::Received(&tandem::encode(DATA, 0, IN_TRANSITION)));
    engine.step(Input::Received(&tandem::encode(DATA, 1, AMBIENT_PUSH)));
    let write = engine.step(request());
    assert!(matches!(write.first(), Some(Effect::Send(_))));
}

#[test]
fn a_delayed_optional_read_keeps_the_session_and_observations_live() {
    let mut engine = probing_noise();
    engine.features.battery = Layout::Known(0);
    let notification = engine.step(Input::Received(&tandem::encode(DATA, 1, AMBIENT_PUSH)));
    assert!(notification.iter().any(|e| matches!(e, Effect::Publish(Section::Noise(n))
        if n.current.as_deref() == Some("ambient") && n.options.len() == 3 && n.options.iter().all(|o| o.write == WriteLevel::None))));
    assert_eq!(
        engine.step(request()),
        [Effect::Finish {
            request: 23,
            outcome: WriteOutcome::Unavailable
        }]
    );
    assert!(engine.step(Input::TimerFired(READ_DRAIN)).is_empty());
    let battery = engine.step(Input::Received(&tandem::encode(DATA, 0, &[0x25, 0, 90, 0])));
    assert!(
        battery
            .iter()
            .any(|e| matches!(e, Effect::Publish(Section::Battery(b))
        if b.readings[0].percent == Some(90)))
    );
    let delayed = engine.step(Input::Received(&tandem::encode(DATA, 1, OFF)));
    assert!(delayed.iter().any(|e| matches!(e, Effect::Publish(Section::Noise(n))
        if n.current.as_deref() == Some("off") && n.options.len() == 3 && n.options.iter().all(|o| o.write == WriteLevel::Verified))));
    assert!(matches!(
        engine.step(request()).first(),
        Some(Effect::Send(_))
    ));
}

#[test]
fn an_unsettled_verification_is_retried_until_expiry() {
    let mut engine = probing_noise();
    engine.step(Input::Received(&tandem::encode(DATA, 0, OFF)));
    engine.step(request());
    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    engine.step(Input::Received(&tandem::encode(ACK, 1, &[])));
    let transient = engine.step(Input::Received(&tandem::encode(DATA, 1, IN_TRANSITION)));
    assert!(transient.contains(&arm(READ_RETRY, 250)));
    assert!(!transient.iter().any(|e| matches!(e, Effect::Finish { .. })));
    let retry = engine.step(Input::TimerFired(READ_RETRY));
    assert!(retry.contains(&Effect::Send(tandem::encode(DATA, 1, &[0x66, 0x19]))));
    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    engine.step(Input::Received(&tandem::encode(DATA, 0, IN_TRANSITION)));
    assert!(
        engine
            .step(Input::Expired(23))
            .contains(&cancel(READ_RETRY))
    );
    assert!(engine.step(Input::TimerFired(READ_RETRY)).is_empty());
}

#[test]
fn other_advertised_layouts_remain_available_without_probes_or_controls() {
    let mut engine = SonyMdrV2::new();
    engine.features = Features::from_table(&[0x21, 0xff, 0x6b, 0xff]);
    let mut out = Vec::new();
    engine.ready(&mut out);
    engine.pump(&mut out);
    assert!(!out.iter().any(|e| matches!(e, Effect::Send(_))));
    assert!(out.iter().any(|e| matches!(e, Effect::Publish(Section::Noise(n)) if n.availability == Availability::Available && n.options.is_empty())));
    assert!(out.iter().any(|e| matches!(e, Effect::Publish(Section::Battery(b)) if b.availability == Availability::Available && b.readings.is_empty())));
}

#[test]
fn another_expiry_does_not_postpone_recovery_from_an_orphaned_read() {
    let mut engine = probing_noise();
    engine.step(Input::Received(&tandem::encode(DATA, 0, OFF)));
    engine.step(request());
    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    engine.step(Input::Received(&tandem::encode(ACK, 1, &[])));
    assert_eq!(engine.step(Input::Expired(23)), [arm(READ_DRAIN, REPLY_MS)]);
    let waiting = engine.step(Input::SetMode {
        request: 24,
        option: "off",
        timeout_ms: 100,
    });
    assert!(waiting.is_empty());
    assert!(engine.step(Input::Expired(24)).is_empty());
    assert_eq!(
        engine.step(Input::TimerFired(READ_DRAIN)),
        [Effect::End(EndReason::Unresponsive)]
    );
}
