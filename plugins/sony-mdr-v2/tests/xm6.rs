use bluebabel_device_contract::{
    Availability, CloseReason, Component, Effect, Engine, Input, Noise, NoiseTag, Placement,
    PlacementReading, PlacementState, Section, WriteLevel, WriteOutcome,
};
use bluebabel_sony_mdr_v2::{SonyMdrV2, create_engine};

const RECORDING: &str = include_str!("../fixtures/wh-1000xm6-session.txt");
/// The recorded frames that arrived before the engine's timer for the second wear read.
const BEFORE_RECHECK: usize = 22;
const WEAR_RECHECK: Input<'static> = Input::TimerFired("sony.wear-recheck");

fn bytes(hex: &str) -> Vec<u8> {
    assert!(hex.is_ascii() && hex.len().is_multiple_of(2));
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn recorded_frames() -> Vec<Vec<u8>> {
    RECORDING
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(bytes)
        .collect()
}

fn replay(frames: &[Vec<u8>]) -> (SonyMdrV2, Vec<Effect>) {
    let mut engine = create_engine("wh-1000xm6").unwrap();
    let mut effects = engine.step(Input::Opened);
    for frame in frames {
        effects.extend(engine.step(Input::Received(frame)));
    }
    (engine, effects)
}

fn sent(effects: &[Effect]) -> Vec<&[u8]> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Send(frame) => Some(frame.as_slice()),
            _ => None,
        })
        .collect()
}

fn noise(effects: &[Effect]) -> Option<&Noise> {
    effects.iter().rev().find_map(|effect| match effect {
        Effect::Publish(Section::Noise(noise)) => Some(noise),
        _ => None,
    })
}

#[test]
fn recorded_reads_restore_the_last_reported_state() {
    let frames = recorded_frames();
    assert_eq!(frames.len(), 24);
    let (_, effects) = replay(&frames);
    assert_eq!(
        effects
            .iter()
            .filter(|e| matches!(e, Effect::Ready))
            .count(),
        1
    );
    assert!(!effects.iter().any(|e| matches!(e, Effect::End(_))));

    let identity = effects
        .iter()
        .rev()
        .find_map(|effect| match effect {
            Effect::Publish(Section::Identity(identity)) => Some(identity),
            _ => None,
        })
        .unwrap();
    assert_eq!(identity.model_name.as_deref(), Some("WH-1000XM6"));
    assert_eq!(identity.firmware.as_deref(), Some("3.1.5"));

    let battery = effects
        .iter()
        .rev()
        .find_map(|effect| match effect {
            Effect::Publish(Section::Battery(battery)) => Some(battery),
            _ => None,
        })
        .unwrap();
    assert_eq!(battery.availability, Availability::Available);
    let [reading] = battery.readings.as_slice() else {
        panic!("expected one battery")
    };
    assert_eq!(reading.component, Component::Headset);
    assert_eq!(reading.percent, Some(79));
    assert_eq!(reading.charging, Some(false));

    assert!(
        effects.contains(&Effect::Publish(Section::Placement(Placement {
            availability: Availability::Available,
            readings: vec![PlacementReading {
                component: Component::Headset,
                state: PlacementState::Worn,
            }],
        })))
    );

    let noise = noise(&effects).unwrap();
    assert_eq!(noise.availability, Availability::Available);
    assert_eq!(noise.current.as_deref(), Some("off"));
    assert_eq!(noise.options.len(), 3);
    for (id, tag) in [
        ("off", NoiseTag::Off),
        ("cancelling", NoiseTag::Cancelling),
        ("ambient", NoiseTag::Ambient),
    ] {
        let option = noise.options.iter().find(|option| option.id == id).unwrap();
        assert_eq!(option.write, WriteLevel::Verified);
        assert_eq!(option.restriction, None);
        assert!(!option.label.is_empty());
        assert_eq!(option.tag, Some(tag));
    }
}

#[test]
fn recorded_reads_request_the_expected_frames_and_ack_each_delivery() {
    // Each row contains the expected sends for Opened, one recorded inbound frame or the
    // timer between them.
    let expected = [
        "3e0c000000000200000e3c",
        "",
        "3e010000000000013c 3e0c01000000020200113c",
        "3e0c00000000020402143c",
        "3e010100000000023c",
        "3e0c01000000020401143c",
        "3e010000000000013c",
        "3e0c00000000020403153c",
        "3e010100000000023c",
        "3e0c01000000020600153c",
        "3e010000000000013c",
        "",
        "3e010100000000023c 3e0e00000000020600163c",
        "",
        "3e010000000000013c 3e0c01000000022200313c",
        "3e0c00000000021202223c",
        "3e010100000000023c",
        "3e0e0100000002f200033c",
        "3e010000000000013c",
        "3e0c000000000266198d3c",
        "3e010100000000023c",
        "",
        "3e010000000000013c",
        "3e0e0100000002f200033c", // The wear recheck.
        "",
        "3e010100000000023c",
    ];
    let frames = recorded_frames();
    let (before, after) = frames.split_at(BEFORE_RECHECK);
    let inputs = std::iter::once(Input::Opened)
        .chain(before.iter().map(|frame| Input::Received(frame)))
        .chain([WEAR_RECHECK])
        .chain(after.iter().map(|frame| Input::Received(frame)));
    assert_eq!(frames.len() + 2, expected.len());
    let mut engine = create_engine("wh-1000xm6").unwrap();
    for (index, (input, row)) in inputs.zip(expected).enumerate() {
        let expected: Vec<_> = row.split_whitespace().map(bytes).collect();
        let effects = engine.step(input);
        assert_eq!(sent(&effects), expected, "input {index}");
    }
}

#[test]
fn rfcomm_read_boundaries_do_not_change_the_replay() {
    let frames = recorded_frames();
    let expected = replay(&frames).1;
    let stream = frames.concat();
    let one_byte_reads = stream.iter().map(|b| vec![*b]).collect::<Vec<_>>();
    assert_eq!(replay(&one_byte_reads).1, expected);
    assert_eq!(replay(&[stream]).1, expected);
}

const ACK_ONE: &str = "3e010100000000023c";
const ACK_ZERO: &str = "3e010000000000013c";
const READBACK: &str = "3e0c010000000266198e3c";

/// Replays the recording with the wear recheck in its recorded place, which leaves the
/// engine with a worn headset, its settings read and an idle link.
fn connected() -> SonyMdrV2 {
    let frames = recorded_frames();
    let (before, after) = frames.split_at(BEFORE_RECHECK);
    let (mut engine, _) = replay(before);
    engine.step(WEAR_RECHECK);
    for frame in after {
        engine.step(Input::Received(frame));
    }
    engine
}

fn set_mode(engine: &mut SonyMdrV2, request: u64, option: &str) -> Vec<Effect> {
    engine.step(Input::SetMode {
        request,
        option,
        timeout_ms: 2000,
    })
}

fn receive(engine: &mut SonyMdrV2, frame: &str) -> Vec<Effect> {
    engine.step(Input::Received(&bytes(frame)))
}

fn assert_pending(effects: &[Effect]) {
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Finish { .. }))
    );
}

#[test]
fn recorded_ambient_notification_and_off_readback_settle_as_different() {
    // The GET was a later manual refresh. Replay its reply against the automatic GET.
    assert_conflicting_mode_reports(
        "ambient",
        "3e0c0000000009671901000100140000ab3c",
        "3e0c0000000009681901010100140000ad3c",
        "3e010100000000023c3e0c0100000009691901010100140000af3c",
    );
}

#[test]
fn recorded_cancelling_notification_and_immediate_off_readback_settle_as_different() {
    // The driver issued the GET as soon as it received the SET acknowledgment.
    assert_conflicting_mode_reports(
        "cancelling",
        "3e0c0000000009671901000000140000aa3c",
        "3e0c0000000009681901010000140000ac3c",
        "3e010100000000023c3e0c0100000009691901010000140000ae3c",
    );
}

fn assert_conflicting_mode_reports(
    target: &str,
    off_report: &str,
    expected_set: &str,
    ack_and_notification: &str,
) {
    // The exchange starts at the last settings report before the write.
    let mut engine = connected();
    let before = receive(&mut engine, off_report);
    assert_eq!(noise(&before).unwrap().current.as_deref(), Some("off"));

    let write = set_mode(&mut engine, 7, target);
    assert_eq!(sent(&write), [bytes(expected_set)]);
    assert_pending(&write);

    let update = receive(&mut engine, ack_and_notification);
    assert_eq!(sent(&update), [bytes(READBACK), bytes(ACK_ZERO)]);
    assert_eq!(noise(&update).unwrap().current.as_deref(), Some(target));
    assert_pending(&update);

    let ack = receive(&mut engine, ACK_ZERO);
    assert!(sent(&ack).is_empty());
    assert_pending(&ack);
    let reply = receive(&mut engine, off_report);
    assert_eq!(sent(&reply), [bytes(ACK_ONE)]);
    let mut results = reply.iter().filter(|effect| {
        matches!(
            effect,
            Effect::Publish(Section::Noise(_)) | Effect::Finish { .. }
        )
    });
    assert!(
        matches!(results.next(), Some(Effect::Publish(Section::Noise(n))) if n.current.as_deref() == Some("off"))
    );
    assert_eq!(
        results.next(),
        Some(&Effect::Finish {
            request: 7,
            outcome: WriteOutcome::Different
        })
    );
    assert_eq!(results.next(), None);
}

// The remaining tests supply synthetic events after the recorded read-only session.
#[test]
fn mode_write_preserves_neighboring_settings_and_finishes_on_readback() {
    let mut engine = connected();
    // Device is off with voice focus on, ambient level 10 and adaptive bytes 01 02.
    receive(&mut engine, "3e0c00000000096919010001010a0102a73c");
    let write = set_mode(&mut engine, 7, "cancelling");
    assert_eq!(
        sent(&write),
        [bytes("3e0c00000000096819010100010a0102a63c")]
    );
    assert_pending(&write);

    let ack = receive(&mut engine, ACK_ONE);
    assert_eq!(sent(&ack), [bytes(READBACK)]);
    assert_pending(&ack);
    // An unsolicited mode push may update the display while the GET is outstanding.
    let push = receive(&mut engine, "3e0c01000000096919010100010a0102a83c");
    assert_eq!(noise(&push).unwrap().current.as_deref(), Some("cancelling"));
    assert_pending(&push);
    // The requested report can arrive before the GET's own transport ACK.
    let readback = receive(&mut engine, "3e0c00000000096719010100010a0102a53c");
    let published = readback.iter().position(|e| matches!(e, Effect::Publish(Section::Noise(n)) if n.current.as_deref() == Some("cancelling"))).unwrap();
    let finished = readback
        .iter()
        .position(|e| {
            matches!(
                e,
                Effect::Finish {
                    request: 7,
                    outcome: WriteOutcome::Confirmed
                }
            )
        })
        .unwrap();
    assert!(published < finished);
    assert_pending(&receive(&mut engine, ACK_ZERO));
}

#[test]
fn readback_reports_a_different_mode_without_overwriting_it() {
    let mut engine = connected();
    set_mode(&mut engine, 5, "ambient");
    receive(&mut engine, ACK_ONE);
    receive(&mut engine, ACK_ZERO);
    // The readback still says off.
    let effects = receive(&mut engine, "3e0c0000000009671901000101140000ac3c");
    assert_eq!(noise(&effects).unwrap().current.as_deref(), Some("off"));
    assert!(effects.contains(&Effect::Finish {
        request: 5,
        outcome: WriteOutcome::Different
    }));
}

#[test]
fn an_expired_readback_cannot_confirm_the_next_request_for_the_same_mode() {
    let mut engine = connected();
    set_mode(&mut engine, 31, "ambient");
    assert_eq!(sent(&receive(&mut engine, ACK_ONE)), [bytes(READBACK)]);
    receive(&mut engine, ACK_ZERO);
    engine.step(Input::Expired(31));
    assert_pending(&set_mode(&mut engine, 32, "ambient"));

    let stale = receive(&mut engine, "3e0c0000000009671901010100140000ac3c");
    assert_eq!(noise(&stale).unwrap().current.as_deref(), Some("ambient"));
    assert_pending(&stale);

    // The new request now has its own SET and GET. A repeat of the stale frame
    // is acknowledged without consuming the new readback.
    assert_eq!(sent(&receive(&mut engine, ACK_ONE)), [bytes(READBACK)]);
    let duplicate = receive(&mut engine, "3e0c0000000009671901010100140000ac3c");
    assert_eq!(duplicate, [Effect::Send(bytes(ACK_ONE))]);
    let fresh = receive(&mut engine, "3e0c0100000009671901010100140000ad3c");
    assert!(fresh.contains(&Effect::Finish {
        request: 32,
        outcome: WriteOutcome::Confirmed,
    }));
}

#[test]
fn expiring_a_set_stops_its_retransmissions() {
    let mut engine = connected();
    let write = set_mode(&mut engine, 8, "ambient");
    let retry = write
        .iter()
        .find_map(|e| match e {
            Effect::Arm { key, .. } => Some(key),
            _ => None,
        })
        .unwrap();
    let expiry = engine.step(Input::Expired(8));
    assert!(expiry.contains(&Effect::Cancel(retry.clone())));
    assert!(sent(&expiry).is_empty());
    assert!(sent(&engine.step(Input::TimerFired(retry))).is_empty());
    // Its late ACK can start a read to refresh the last observed state.
    let ack = receive(&mut engine, ACK_ONE);
    assert_eq!(sent(&ack), [bytes(READBACK)]);
    assert_pending(&ack);
    let report = receive(&mut engine, "3e0c0000000009671901010100140000ac3c");
    assert_eq!(noise(&report).unwrap().current.as_deref(), Some("ambient"));
    assert_pending(&report);
}

#[test]
fn closing_a_session_discards_the_noise_write_base() {
    let mut engine = connected();
    set_mode(&mut engine, 8, "ambient");
    assert!(
        engine
            .step(Input::Closed(CloseReason::Disconnected))
            .is_empty()
    );
    let mut frames = recorded_frames();
    // The new generation has not yet received its noise settings report.
    frames.truncate(BEFORE_RECHECK - 1);
    let (mut next, effects) = replay(&frames);
    assert!(effects.contains(&Effect::Ready));
    let premature = set_mode(&mut next, 1, "ambient");
    assert!(sent(&premature).is_empty());
    assert!(premature.contains(&Effect::Finish {
        request: 1,
        outcome: WriteOutcome::Unavailable
    }));
}
