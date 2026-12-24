use bluebabel_device_contract::{
    Availability, Component, Effect, Engine, Input, Noise, Section, WriteLevel, WriteOutcome,
};
use bluebabel_sony_mdr_v2::{SonyMdrV2, create_engine};

const RECORDING: &str = include_str!("../fixtures/wh-1000xm5-session.txt");
const ACK_ONE: &str = "3e010100000000023c";
const ACK_ZERO: &str = "3e010000000000013c";
const READBACK: &str = "3e0c010000000266178c3c";

fn bytes(hex: &str) -> Vec<u8> {
    assert!(hex.is_ascii() && hex.len().is_multiple_of(2));
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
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

/// Replays the recording, with each mode change requested in its recorded place. The
/// requests are numbered from 1.
fn replay() -> (SonyMdrV2, Vec<Effect>) {
    let mut engine = create_engine("wh-1000xm5").unwrap();
    let mut effects = engine.step(Input::Opened);
    let mut requests = 0;
    for line in RECORDING.lines().filter(|line| !line.starts_with('#')) {
        effects.extend(match line.strip_prefix("set ") {
            Some(mode) => {
                requests += 1;
                set_mode(&mut engine, requests, mode)
            }
            None => receive(&mut engine, line),
        });
    }
    (engine, effects)
}

/// The requests among the sent frames, without the acknowledgements.
fn requests(effects: &[Effect]) -> Vec<&[u8]> {
    let acks = [bytes(ACK_ZERO), bytes(ACK_ONE)];
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Send(frame) if !acks.contains(frame) => Some(frame.as_slice()),
            _ => None,
        })
        .collect()
}

fn noise_reports(effects: &[Effect]) -> impl Iterator<Item = &Noise> {
    effects.iter().filter_map(|effect| match effect {
        Effect::Publish(Section::Noise(noise)) => Some(noise),
        _ => None,
    })
}

#[test]
fn recorded_mode_changes_are_confirmed_by_the_headset() {
    let (_, effects) = replay();
    let ready = effects.iter().filter(|e| matches!(e, Effect::Ready));
    assert_eq!(ready.count(), 1);
    assert!(!effects.iter().any(|e| matches!(e, Effect::End(_))));

    let finished: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Finish { request, outcome } => Some((*request, *outcome)),
            _ => None,
        })
        .collect();
    assert_eq!(finished, [1, 2, 3].map(|id| (id, WriteOutcome::Confirmed)));

    let mut shown: Vec<_> = noise_reports(&effects)
        .filter_map(|noise| noise.current.as_deref())
        .collect();
    shown.dedup();
    assert_eq!(shown, ["cancelling", "off", "ambient", "cancelling"]);
    for noise in noise_reports(&effects).filter(|noise| noise.current.is_some()) {
        assert_eq!(noise.availability, Availability::Available);
        let options = noise.options.iter();
        let ids: Vec<_> = options.clone().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["off", "cancelling", "ambient"]);
        assert!(
            options
                .into_iter()
                .all(|o| o.write == WriteLevel::Verified && o.restriction.is_none())
        );
    }
}

#[test]
fn recorded_reads_report_the_model_and_its_battery() {
    let (_, effects) = replay();
    let sections = effects.iter().rev().filter_map(|effect| match effect {
        Effect::Publish(section) => Some(section),
        _ => None,
    });
    let identity = sections.clone().find_map(|section| match section {
        Section::Identity(identity) => Some(identity),
        _ => None,
    });
    let identity = identity.unwrap();
    assert_eq!(identity.model_name.as_deref(), Some("WH-1000XM5"));
    assert_eq!(identity.firmware.as_deref(), Some("2.4.1"));

    let battery = sections.clone().find_map(|section| match section {
        Section::Battery(battery) => Some(battery),
        _ => None,
    });
    let [reading] = battery.unwrap().readings.as_slice() else {
        panic!("expected one battery")
    };
    assert_eq!(
        (reading.component, reading.percent, reading.charging),
        (Component::Headset, Some(100), Some(false))
    );
    // The engine does not ask this model for its wear state.
    assert!(!sections.clone().any(|s| matches!(s, Section::Placement(_))));
}

#[test]
fn the_recorded_session_sends_these_requests_alone() {
    let (_, effects) = replay();
    let expected = [
        "3e0c000000000200000e3c",
        "3e0c01000000020402153c",
        "3e0c00000000020401133c",
        "3e0c01000000020600153c",
        "3e0c00000000022200303c",
        READBACK,
        "3e0c000000000768170100000014a73c",
        READBACK,
        "3e0c000000000768170101010014a93c",
        READBACK,
        "3e0c000000000768170101000014a83c",
        READBACK,
    ];
    assert_eq!(requests(&effects), expected.map(bytes));
}

// The remaining tests supply synthetic events after the recorded session.
/// Ambient sound and noise cancelling, each with voice focus on and level 10.
const VOICE_FOCUS: &str = "3e0c00000000076917010101010aa13c";
const CANCELLING_VOICE_FOCUS: &str = "3e0c00000000076917010100010aa03c";

#[test]
fn a_mode_change_keeps_voice_focus_and_the_ambient_level() {
    for (before, mode, expected) in [
        (
            VOICE_FOCUS,
            "cancelling",
            "3e0c00000000076817010100010a9f3c",
        ),
        // The off setting leaves ambient sound selected.
        (VOICE_FOCUS, "off", "3e0c00000000076817010001010a9f3c"),
        (
            CANCELLING_VOICE_FOCUS,
            "ambient",
            "3e0c00000000076817010101010aa03c",
        ),
    ] {
        let (mut engine, _) = replay();
        receive(&mut engine, before);
        let write = set_mode(&mut engine, 7, mode);
        assert_eq!(requests(&write), [bytes(expected)]);
    }
}

#[test]
fn a_mode_the_headset_does_not_take_over_settles_as_different() {
    let (mut engine, _) = replay();
    receive(&mut engine, VOICE_FOCUS);
    set_mode(&mut engine, 7, "cancelling");
    let ack = receive(&mut engine, ACK_ONE);
    assert_eq!(requests(&ack), [bytes(READBACK)]);
    receive(&mut engine, ACK_ZERO);
    // The headset still reports ambient sound.
    let reply = receive(&mut engine, "3e0c01000000076717010101010aa03c");
    let shown = noise_reports(&reply).last().unwrap();
    assert_eq!(shown.current.as_deref(), Some("ambient"));
    assert!(reply.contains(&Effect::Finish {
        request: 7,
        outcome: WriteOutcome::Different
    }));
}
