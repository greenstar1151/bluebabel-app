use super::*;
use bluebabel_device_contract::{Noise, Restriction, WriteLevel};

mod family;

#[test]
fn lost_ack_reuses_the_sequence_and_ends_at_the_attempt_limit() {
    let mut engine = SonyMdrV2::new(Profile::Wh1000Xm6);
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
    let mut engine = SonyMdrV2::new(Profile::Wh1000Xm6);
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
    let mut engine = SonyMdrV2::new(Profile::Wh1000Xm6);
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
    let mut engine = SonyMdrV2::new(Profile::Wh1000Xm6);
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

const AMBIENT_REPLY: &[u8] = &[0x67, 0x19, 1, 1, 1, 0, 20, 0, 0];
const TRANSITION_PUSH: &[u8] = &[0x69, 0x19, 0, 1, 1, 0, 20, 0, 0];
const NOISE_GET: &[u8] = &[0x66, 0x19];

fn noise(effects: &[Effect]) -> Option<&Noise> {
    effects.iter().rev().find_map(|effect| match effect {
        Effect::Publish(Section::Noise(noise)) => Some(noise),
        _ => None,
    })
}

fn accepts_modes(effects: &[Effect]) -> bool {
    noise(effects).is_some_and(|noise| {
        noise.options.len() == 3
            && noise
                .options
                .iter()
                .all(|option| option.write == WriteLevel::Verified && option.restriction.is_none())
    })
}

#[test]
fn an_unsettled_notification_is_followed_by_a_read_that_restores_the_modes() {
    let mut engine = probing_noise();
    engine.step(Input::Received(&tandem::encode(DATA, 0, OFF)));
    let push = engine.step(Input::Received(&tandem::encode(DATA, 1, TRANSITION_PUSH)));
    // The last settled mode stays on display while the modes cannot be changed.
    let shown = noise(&push).unwrap();
    assert_eq!(shown.current.as_deref(), Some("off"));
    assert_eq!(shown.options.len(), 3);
    assert!(shown.options.iter().all(|o| o.write == WriteLevel::None));
    assert!(push.contains(&arm(READ_RETRY, RETRY_MS)));

    let read = engine.step(Input::TimerFired(READ_RETRY));
    assert!(read.contains(&Effect::Send(tandem::encode(DATA, 1, NOISE_GET))));
    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    let reply = engine.step(Input::Received(&tandem::encode(DATA, 0, AMBIENT_REPLY)));
    assert!(accepts_modes(&reply));
    assert!(matches!(
        engine.step(request()).first(),
        Some(Effect::Send(_))
    ));
}

#[test]
fn a_settled_notification_cancels_the_pending_read() {
    let mut engine = probing_noise();
    engine.step(Input::Received(&tandem::encode(DATA, 0, OFF)));
    engine.step(Input::Received(&tandem::encode(DATA, 1, TRANSITION_PUSH)));
    let settled = engine.step(Input::Received(&tandem::encode(DATA, 0, AMBIENT_PUSH)));
    assert!(accepts_modes(&settled));
    assert!(settled.contains(&cancel(READ_RETRY)));
    assert!(engine.step(Input::TimerFired(READ_RETRY)).is_empty());
}

#[test]
fn reads_for_a_device_that_does_not_settle_are_bounded() {
    let mut engine = probing_noise();
    engine.step(Input::Received(&tandem::encode(DATA, 1, AMBIENT_REPLY)));
    let mut effects = engine.step(Input::Received(&tandem::encode(DATA, 0, TRANSITION_PUSH)));
    let mut reads = 0;
    // The probe left the sequence bit at 1; each read and its reply flip both sides.
    let (mut tx, mut rx) = (1, 1);
    while effects.contains(&arm(READ_RETRY, RETRY_MS)) {
        assert_eq!(noise(&effects).unwrap().current.as_deref(), Some("ambient"));
        let read = engine.step(Input::TimerFired(READ_RETRY));
        assert!(read.contains(&Effect::Send(tandem::encode(DATA, tx, NOISE_GET))));
        reads += 1;
        assert!(reads <= MAX_SETTLE_READS);
        tx = 1 - tx;
        engine.step(Input::Received(&tandem::encode(ACK, tx, &[])));
        effects = engine.step(Input::Received(&tandem::encode(DATA, rx, IN_TRANSITION)));
        rx = 1 - rx;
    }
    assert_eq!(reads, MAX_SETTLE_READS);
    // Settings that never settle are unknown.
    let unknown = noise(&effects).unwrap();
    assert!(unknown.options.is_empty() && unknown.current.is_none());

    // A later notification starts over.
    let push = engine.step(Input::Received(&tandem::encode(DATA, rx, TRANSITION_PUSH)));
    assert!(push.contains(&arm(READ_RETRY, RETRY_MS)));
}

#[test]
fn a_delayed_optional_read_keeps_the_session_and_observations_live() {
    let mut engine = probing_noise();
    engine.features.batteries[0] = Some(0);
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
fn a_model_with_mode_changes_waits_for_a_late_noise_answer() {
    const DUAL: [&[u8]; 2] = [&[0x69, 0x17, 1, 1, 1, 0, 20], &[0x67, 0x17, 1, 0, 0, 0, 20]];
    for (profile, function, [push, answer]) in [
        (Profile::Wh1000Xm6, 0x6d, [AMBIENT_PUSH, OFF]),
        (Profile::Wh1000Xm5, 0x6b, DUAL),
    ] {
        let mut engine = SonyMdrV2::new(profile);
        engine.phase = Phase::Ready;
        engine.features = Features::from_table(profile, &[function, 0xff], false);
        engine.read_noise(Read::Observe, &mut Vec::new());
        // Without a deadline no other read takes the place of the first.
        let ack = engine.step(Input::Received(&tandem::encode(ACK, 1, &[])));
        assert_eq!(ack, [cancel(ACK_TIMER)]);
        let pushed = engine.step(Input::Received(&tandem::encode(DATA, 1, push)));
        assert_eq!(noise(&pushed).unwrap().current.as_deref(), Some("ambient"));
        assert!(!accepts_modes(&pushed));
        let late = engine.step(Input::Received(&tandem::encode(DATA, 0, answer)));
        assert_eq!(noise(&late).unwrap().current.as_deref(), Some("off"));
        assert!(accepts_modes(&late));
        assert!(matches!(
            engine.step(request()).first(),
            Some(Effect::Send(_))
        ));
    }
}

#[test]
fn an_unsettled_verification_is_retried_until_expiry() {
    let mut engine = probing_noise();
    engine.step(Input::Received(&tandem::encode(DATA, 0, OFF)));
    engine.step(request());
    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    engine.step(Input::Received(&tandem::encode(ACK, 1, &[])));
    let transient = engine.step(Input::Received(&tandem::encode(DATA, 1, IN_TRANSITION)));
    assert!(transient.contains(&arm(READ_RETRY, RETRY_MS)));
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
fn a_listed_noise_function_without_a_decoder_stays_available_without_probes_or_controls() {
    let mut engine = SonyMdrV2::new(Profile::Wh1000Xm6);
    engine.features = Features::from_table(Profile::Wh1000Xm6, &[0x6a, 0xff], false);
    let mut out = Vec::new();
    engine.ready(&mut out);
    engine.pump(&mut out);
    assert!(!out.iter().any(|e| matches!(e, Effect::Send(_))));
    assert!(out.iter().any(|e| matches!(e, Effect::Publish(Section::Noise(n)) if n.availability == Availability::Available && n.options.is_empty())));
}

#[test]
fn each_model_accepts_mode_changes_through_its_own_report_type_alone() {
    const DUAL: (u8, &[u8]) = (0x6b, &[0x67, 0x17, 1, 1, 0, 0, 20]);
    const ADAPTIVE: (u8, &[u8]) = (0x6d, &[0x67, 0x19, 1, 1, 0, 0, 20, 0, 0]);
    for (profile, (function, report), writable) in [
        (Profile::Wh1000Xm6, ADAPTIVE, true),
        (Profile::Wh1000Xm6, DUAL, false),
        (Profile::Wh1000Xm5, DUAL, true),
        (Profile::Wh1000Xm5, ADAPTIVE, false),
        (Profile::Family, DUAL, false),
        (Profile::Family, ADAPTIVE, false),
    ] {
        let mut engine = SonyMdrV2::new(profile);
        engine.phase = Phase::Ready;
        engine.features = Features::from_table(profile, &[function, 0xff], false);
        engine.read_noise(Read::Observe, &mut Vec::new());
        engine.step(Input::Received(&tandem::encode(ACK, 1, &[])));
        let effects = engine.step(Input::Received(&tandem::encode(DATA, 0, report)));
        let noise = noise(&effects).unwrap();
        assert_eq!(noise.current.as_deref(), Some("cancelling"));
        assert_eq!(noise.options.len(), 3);
        assert_eq!(accepts_modes(&effects), writable);
        let change = engine.step(request());
        if writable {
            // The change repeats the report with ambient sound selected.
            let mut payload = report.to_vec();
            (payload[0], payload[4]) = (0x68, 1);
            let send = Effect::Send(tandem::encode(DATA, 1, &payload));
            assert_eq!(change.first(), Some(&send));
        } else {
            assert!(noise.options.iter().all(|o| o.write == WriteLevel::None));
            let refused = Effect::Finish {
                request: 23,
                outcome: WriteOutcome::Unavailable,
            };
            assert_eq!(change, [refused]);
        }
    }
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

// A headset with a wear sensor, connected with its settings read.
fn with_wear_sensor(settings: &[u8], wear: u8) -> SonyMdrV2 {
    let mut engine = probing_noise();
    engine.features.wear = true;
    engine.step(Input::Received(&tandem::encode(DATA, 0, settings)));
    engine.step(Input::Received(&tandem::encode(DATA2, 1, &[0xf3, 0, wear])));
    engine
}

fn placements(effects: &[Effect]) -> Vec<Vec<PlacementState>> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Publish(Section::Placement(placement)) => {
                Some(placement.readings.iter().map(|r| r.state).collect())
            }
            _ => None,
        })
        .collect()
}

fn restrictions(effects: &[Effect]) -> Vec<Option<Restriction>> {
    let options = &noise(effects).unwrap().options;
    options.iter().map(|option| option.restriction).collect()
}

const NEEDS_WORN: Option<Restriction> = Some(Restriction::NeedsWorn);
const CANCELLING_REPLY: &[u8] = &[0x67, 0x19, 1, 1, 0, 0, 20, 0, 0];
const WORN_SIGNAL: &[u8] = &[0xf5, 0x10, 1, 0];
const REMOVED_SIGNAL: &[u8] = &[0xf5, 0x10, 1, 1];

#[test]
fn wear_support_needs_the_second_table() {
    assert!(Features::from_table(Profile::Wh1000Xm6, &[0xf1, 0x3a], true).wear);
    assert!(!Features::from_table(Profile::Wh1000Xm6, &[0xf1, 0x3a], false).wear);
    assert!(!Features::from_table(Profile::Wh1000Xm6, &[0x6d, 0x0b], true).wear);
}

#[test]
fn putting_the_headset_on_lifts_the_restriction_and_reads_the_new_mode() {
    // The payloads follow the order in which a WH-1000XM6 sends them when it is put on
    // while connected.
    let mut engine = with_wear_sensor(OFF, 4);
    let signal = engine.step(Input::Received(&tandem::encode(DATA, 0, WORN_SIGNAL)));
    let wear_get = Effect::Send(tandem::encode(DATA2, 1, &[0xf2, 0]));
    assert!(signal.contains(&wear_get));
    assert!(signal.contains(&arm(WEAR_RECHECK, WEAR_RECHECK_MS)));

    let transition = [0x69, 0x19, 0, 1, 0, 0, 20, 0, 0];
    let push = engine.step(Input::Received(&tandem::encode(DATA, 1, &transition)));
    assert_eq!(noise(&push).unwrap().current.as_deref(), Some("off"));
    assert_eq!(restrictions(&push), [None, NEEDS_WORN, NEEDS_WORN]);

    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    let wear = engine.step(Input::Received(&tandem::encode(DATA2, 0, &[0xf3, 0, 0])));
    assert_eq!(placements(&wear), [[PlacementState::Worn]]);
    assert_eq!(restrictions(&wear), [None; 3]);
    // The transition queued a second wear read behind the first.
    engine.step(Input::Received(&tandem::encode(ACK, 1, &[])));

    let read = engine.step(Input::TimerFired(READ_RETRY));
    assert!(read.contains(&Effect::Send(tandem::encode(DATA, 1, NOISE_GET))));
    let reply = engine.step(Input::Received(&tandem::encode(DATA, 1, CANCELLING_REPLY)));
    assert_eq!(
        noise(&reply).unwrap().current.as_deref(),
        Some("cancelling")
    );
    assert!(accepts_modes(&reply));
}

#[test]
fn taking_the_headset_off_restricts_every_mode_but_off() {
    let mut engine = with_wear_sensor(CANCELLING_REPLY, 0);
    engine.step(Input::Received(&tandem::encode(DATA, 0, REMOVED_SIGNAL)));
    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    let wear = engine.step(Input::Received(&tandem::encode(DATA2, 1, &[0xf3, 0, 4])));
    assert!(
        wear.contains(&Effect::Publish(Section::Placement(Placement {
            availability: Availability::Available,
            readings: vec![PlacementReading {
                component: Component::Headset,
                state: PlacementState::Removed,
            }],
        })))
    );
    assert_eq!(restrictions(&wear), [None, NEEDS_WORN, NEEDS_WORN]);
    // A repeated reading publishes nothing.
    let same = engine.step(Input::Received(&tandem::encode(DATA2, 0, &[0xf3, 0, 4])));
    assert_eq!(same, [Effect::Send(tandem::encode(ACK, 1, &[]))]);
}

#[test]
fn becoming_ready_reads_the_wear_state_twice() {
    let mut engine = SonyMdrV2::new(Profile::Wh1000Xm6);
    engine.features = Features::from_table(Profile::Wh1000Xm6, &[0xf1, 0x3a], true);
    let mut out = Vec::new();
    engine.ready(&mut out);
    engine.pump(&mut out);
    assert!(out.contains(&Effect::Send(tandem::encode(DATA2, 0, &[0xf2, 0]))));
    assert!(out.contains(&arm(WEAR_RECHECK, WEAR_RECHECK_MS)));
}

#[test]
fn a_transition_withdraws_a_queued_write_and_still_reads_the_settings() {
    let mut engine = with_wear_sensor(OFF, 0);
    // The wear read holds the link, so the write waits for its ACK.
    engine.step(Input::Received(&tandem::encode(DATA, 0, REMOVED_SIGNAL)));
    assert!(engine.step(request()).is_empty());
    let transition = [0x69, 0x19, 0, 0, 0, 0, 20, 0, 0];
    let push = engine.step(Input::Received(&tandem::encode(DATA, 1, &transition)));
    assert!(push.contains(&arm(READ_RETRY, RETRY_MS)));
    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    // The settings from before the transition are no base for a write.
    assert_eq!(
        engine.step(Input::Received(&tandem::encode(ACK, 1, &[]))),
        [
            cancel(ACK_TIMER),
            Effect::Finish {
                request: 23,
                outcome: WriteOutcome::Unavailable
            }
        ]
    );
    let read = engine.step(Input::TimerFired(READ_RETRY));
    assert!(read.contains(&Effect::Send(tandem::encode(DATA, 1, NOISE_GET))));
}

#[test]
fn a_transition_during_a_write_leaves_the_reads_to_its_verification() {
    let mut engine = probing_noise();
    engine.step(Input::Received(&tandem::encode(DATA, 0, OFF)));
    engine.step(request());
    let push = engine.step(Input::Received(&tandem::encode(DATA, 1, TRANSITION_PUSH)));
    assert!(!push.contains(&arm(READ_RETRY, RETRY_MS)));
    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    engine.step(Input::Received(&tandem::encode(ACK, 1, &[])));
    let reply = engine.step(Input::Received(&tandem::encode(DATA, 0, IN_TRANSITION)));
    assert!(reply.contains(&arm(READ_RETRY, RETRY_MS)));

    // Once the request has expired, the engine reads on its own until the headset settles.
    engine.step(Input::Expired(23));
    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    let observed = engine.step(Input::Received(&tandem::encode(DATA, 1, IN_TRANSITION)));
    assert!(observed.contains(&arm(READ_RETRY, RETRY_MS)));
}

#[test]
fn a_wear_state_that_lags_its_signal_is_read_again() {
    let mut engine = with_wear_sensor(OFF, 4);
    engine.step(Input::Received(&tandem::encode(DATA, 0, WORN_SIGNAL)));
    engine.step(Input::Received(&tandem::encode(ACK, 0, &[])));
    engine.step(Input::Received(&tandem::encode(DATA2, 0, &[0xf3, 0, 4])));
    let recheck = engine.step(Input::TimerFired(WEAR_RECHECK));
    assert_eq!(
        recheck.first(),
        Some(&Effect::Send(tandem::encode(DATA2, 0, &[0xf2, 0])))
    );
    engine.step(Input::Received(&tandem::encode(ACK, 1, &[])));
    let wear = engine.step(Input::Received(&tandem::encode(DATA2, 1, &[0xf3, 0, 0])));
    assert!(accepts_modes(&wear));
}

#[test]
fn an_unrecognized_wear_state_leaves_the_modes_unrestricted() {
    let mut engine = with_wear_sensor(OFF, 4);
    let wear = engine.step(Input::Received(&tandem::encode(DATA2, 0, &[0xf3, 0, 2])));
    assert_eq!(placements(&wear), [[]]);
    assert!(accepts_modes(&wear));
}

#[test]
fn wear_signals_are_ignored_without_a_wear_sensor() {
    let mut engine = probing_noise();
    engine.step(Input::Received(&tandem::encode(DATA, 0, OFF)));
    for frame in [
        tandem::encode(DATA, 1, REMOVED_SIGNAL),
        tandem::encode(DATA2, 0, &[0xf3, 0, 4]),
    ] {
        let effects = engine.step(Input::Received(&frame));
        assert!(matches!(effects.as_slice(), [Effect::Send(_)]));
    }
}
