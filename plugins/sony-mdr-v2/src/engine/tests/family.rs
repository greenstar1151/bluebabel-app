//! Sessions under the profiles that only read a headset. The payloads are synthetic.

use super::*;
use std::collections::VecDeque;

/// A headset that acknowledges every request and answers those it has a reply for.
struct Headset {
    engine: SonyMdrV2,
    replies: Vec<(Vec<u8>, Vec<u8>)>,
    seq: u8,
    /// The payloads of the engine's requests, each with its frame type.
    requests: Vec<(u8, Vec<u8>)>,
}

impl Headset {
    /// `model` is the ID of a profile in the manifest and `functions` the function list of
    /// table 1.
    fn new(model: &str, functions: &[u8], replies: &[(&[u8], &[u8])]) -> Self {
        let mut list = vec![0x07, 0x00, functions.len() as u8];
        list.extend(functions.iter().flat_map(|id| [*id, 0xff]));
        let handshake: [(&[u8], &[u8]); 4] = [
            (&[0x00, 0], &[0x01, 0, 3, 0, 0x20, 0x16, 0, 0]),
            (&[0x04, 2], b"\x05\x02\x051.2.3"),
            (&[0x04, 1], b"\x05\x01\x05Model"),
            (&[0x06, 0], &list),
        ];
        Self {
            engine: crate::create_engine(model).unwrap(),
            replies: handshake
                .iter()
                .chain(replies)
                .map(|(request, reply)| (request.to_vec(), reply.to_vec()))
                .collect(),
            seq: 0,
            requests: Vec::new(),
        }
    }

    fn step(&mut self, input: Input<'_>) -> Vec<Effect> {
        let mut effects = self.engine.step(input);
        let mut sends: VecDeque<_> = sent(&effects);
        while let Some(bytes) = sends.pop_front() {
            let mut decoder = Decoder::default();
            let frame = bytes.iter().find_map(|byte| decoder.push(*byte)).unwrap();
            if frame.kind == ACK {
                continue;
            }
            let reply = self
                .replies
                .iter()
                .find(|(request, _)| *request == frame.payload)
                .map(|(_, reply)| reply.clone());
            self.requests.push((frame.kind, frame.payload));
            let mut answer = tandem::encode(ACK, 1 - frame.seq, &[]);
            if let Some(reply) = reply {
                answer.extend(self.frame(&reply));
            }
            let next = self.engine.step(Input::Received(&answer));
            sends.extend(sent(&next));
            effects.extend(next);
        }
        effects
    }

    fn frame(&mut self, payload: &[u8]) -> Vec<u8> {
        self.seq = 1 - self.seq;
        tandem::encode(DATA, self.seq, payload)
    }

    fn push(&mut self, payload: &[u8]) -> Vec<Effect> {
        let frame = self.frame(payload);
        self.step(Input::Received(&frame))
    }
}

fn sent(effects: &[Effect]) -> VecDeque<Vec<u8>> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Send(bytes) => Some(bytes.clone()),
            _ => None,
        })
        .collect()
}

/// A component with its level and charging state.
type Reading = (Component, Option<u8>, Option<bool>);

fn battery(effects: &[Effect]) -> (Availability, Vec<Reading>) {
    let battery = effects.iter().rev().find_map(|effect| match effect {
        Effect::Publish(Section::Battery(battery)) => Some(battery),
        _ => None,
    });
    let battery = battery.unwrap();
    let readings = battery.readings.iter();
    (
        battery.availability,
        readings
            .map(|r| (r.component, r.percent, r.charging))
            .collect(),
    )
}

/// The current mode and the offered ones, each of which must be read-only.
fn modes(effects: &[Effect]) -> (Option<&str>, Vec<&str>) {
    let noise = noise(effects).unwrap();
    assert_eq!(noise.availability, Availability::Available);
    for option in &noise.options {
        assert_eq!(
            (option.write, option.restriction),
            (WriteLevel::None, None),
            "{option:?}"
        );
    }
    (
        noise.current.as_deref(),
        noise.options.iter().map(|o| o.id.as_str()).collect(),
    )
}

/// The profiles that match a vendor and no product.
const FAMILIES: [&str; 2] = ["family-usb-id", "family-bluetooth-id"];
const FAMILY: &str = FAMILIES[0];
const ALL: [&str; 3] = ["off", "cancelling", "ambient"];

#[test]
fn a_family_session_asks_only_for_what_the_headset_lists() {
    for model in FAMILIES {
        // Codec, playback control by wearing and sound settings stay unread.
        let functions = [0x12, 0x29, 0x2a, 0x50, 0x69, 0x6b, 0xf1];
        let mut headset = Headset::new(
            model,
            &functions,
            &[
                (&[0x22, 0x09], &[0x23, 0x09, 0, 0, 100, 0, 100, 100]),
                (&[0x22, 0x0a], &[0x23, 0x0a, 70, 1, 30]),
                (&[0x66, 0x17], &[0x67, 0x17, 1, 0, 1, 0, 20]),
            ],
        );
        let effects = headset.step(Input::Opened);
        let expected: [&[u8]; 7] = [
            &[0x00, 0],
            &[0x04, 2],
            &[0x04, 1],
            &[0x06, 0],
            &[0x22, 0x09],
            &[0x22, 0x0a],
            &[0x66, 0x17],
        ];
        assert_eq!(headset.requests, expected.map(|p| (DATA, p.to_vec())));

        let ready = effects.iter().filter(|e| matches!(e, Effect::Ready));
        assert_eq!(ready.count(), 1);
        assert!(
            effects.contains(&Effect::Publish(Section::Identity(Identity {
                model_name: Some("Model".into()),
                firmware: Some("1.2.3".into()),
            })))
        );
        // The left earbud is not connected.
        let readings = vec![
            (Component::Right, Some(100), Some(false)),
            (Component::Case, Some(70), Some(true)),
        ];
        assert_eq!(battery(&effects), (Availability::Available, readings));
        // The mode is off, although the report still selects ambient sound.
        assert_eq!(modes(&effects), (Some("off"), ALL.to_vec()));
        assert!(placements(&effects).is_empty());

        // A notification replaces the levels it states and keeps the others.
        let update = headset.push(&[0x25, 0x09, 90, 0, 80, 1, 100, 100]);
        let readings = vec![
            (Component::Left, Some(90), Some(false)),
            (Component::Right, Some(80), Some(true)),
            (Component::Case, Some(70), Some(true)),
        ];
        assert_eq!(battery(&update), (Availability::Available, readings));

        // Signs of a wear change start no wear query, and no mode change is sent.
        let requests = headset.requests.len();
        headset.push(WORN_SIGNAL);
        assert_eq!(
            headset.step(request()),
            [Effect::Finish {
                request: 23,
                outcome: WriteOutcome::Unavailable
            }]
        );
        assert_eq!(headset.requests.len(), requests);
    }
}

#[test]
fn each_listed_battery_function_selects_its_own_report() {
    let headset = Component::Headset;
    let (left, right, case) = (Component::Left, Component::Right, Component::Case);
    let cases: [(u8, &[u8], &[Reading]); 9] = [
        (
            0x20,
            &[0x23, 0x00, 90, 3],
            &[(headset, Some(90), Some(false))],
        ),
        // An empty headset is still connected.
        (
            0x20,
            &[0x23, 0x00, 0, 0],
            &[(headset, Some(0), Some(false))],
        ),
        (
            0x28,
            &[0x23, 0x08, 90, 1, 30],
            &[(headset, Some(90), Some(true))],
        ),
        (
            0x21,
            &[0x23, 0x01, 100, 0, 60, 2],
            &[(left, Some(100), Some(false)), (right, Some(60), None)],
        ),
        (
            0x21,
            &[0x23, 0x01, 0, 2, 100, 0],
            &[(right, Some(100), Some(false))],
        ),
        // An empty earbud that charges is connected.
        (
            0x29,
            &[0x23, 0x09, 0, 1, 255, 0, 30, 30],
            &[(left, Some(0), Some(true)), (right, None, Some(false))],
        ),
        (
            0x22,
            &[0x23, 0x02, 100, 0],
            &[(case, Some(100), Some(false))],
        ),
        (0x2a, &[0x23, 0x0a, 0, 0, 30], &[]),
        // A report of another length has an unknown layout.
        (0x29, &[0x23, 0x09, 50, 0, 50, 0], &[]),
    ];
    for (function, report, expected) in cases {
        let query = [0x22, report[1]];
        let replies: &[(&[u8], &[u8])] = &[(&query, report)];
        let effects = Headset::new(FAMILY, &[function], replies).step(Input::Opened);
        assert_eq!(
            battery(&effects),
            (Availability::Available, expected.to_vec()),
            "{report:x?}"
        );
    }
}

#[test]
fn a_report_the_headset_does_not_list_changes_nothing() {
    let mut headset = Headset::new(FAMILY, &[0x20], &[]);
    let effects = headset.step(Input::Opened);
    assert_eq!(
        noise(&effects).unwrap(),
        &Noise {
            availability: Availability::Unsupported,
            ..Noise::default()
        }
    );
    for report in [
        &[0x25, 0x09, 0, 0, 9, 0, 100, 100][..],
        &[0x69, 0x17, 1, 1, 0, 0, 1],
        &[0x69, 0x19, 1, 1, 1, 0, 20, 0, 0],
    ] {
        let effects = headset.push(report);
        assert!(
            matches!(effects.as_slice(), [Effect::Send(_)]),
            "{effects:?}"
        );
    }
}

#[test]
fn a_noise_report_of_another_type_than_the_listed_one_changes_nothing() {
    let replies: &[(&[u8], &[u8])] = &[(&[0x66, 0x17], &[0x67, 0x17, 1, 1, 0, 0, 20])];
    let mut headset = Headset::new(FAMILY, &[0x6b], replies);
    assert_eq!(modes(&headset.step(Input::Opened)).0, Some("cancelling"));
    let mut verified = probing_noise();
    verified.step(Input::Received(&tandem::encode(DATA, 0, OFF)));

    for report in [
        &[0x69, 0x19, 1, 1, 1, 0, 20, 0, 0][..],
        &[0x69, 0x22, 1, 1, 0, 20],
    ] {
        let effects = headset.push(report);
        assert!(
            matches!(effects.as_slice(), [Effect::Send(_)]),
            "{effects:?}"
        );
    }
    let report = tandem::encode(DATA, 1, &[0x69, 0x17, 1, 1, 1, 0, 20]);
    let effects = verified.step(Input::Received(&report));
    assert!(
        matches!(effects.as_slice(), [Effect::Send(_)]),
        "{effects:?}"
    );
    // The settings a mode change needs are still there.
    assert!(matches!(
        verified.step(request()).first(),
        Some(Effect::Send(_))
    ));
}

#[test]
fn each_noise_report_states_its_mode_without_offering_a_change() {
    /// A listed function, a report without its opcode, the mode and the offered modes.
    type Case<'a> = (u8, &'a [u8], Option<&'a str>, Vec<&'a str>);
    let ambient_only = vec!["off", "ambient"];
    let cases: [Case<'_>; 17] = [
        (
            0x6d,
            &[0x19, 1, 1, 0, 1, 20, 1, 2],
            Some("cancelling"),
            ALL.into(),
        ),
        (0x6d, &[0x19, 1, 0, 0, 0, 18, 1, 0], Some("off"), ALL.into()),
        (0x6b, &[0x17, 1, 1, 1, 1, 20], Some("ambient"), ALL.into()),
        (
            0x6b,
            &[0x17, 1, 1, 0, 1, 20],
            Some("cancelling"),
            ALL.into(),
        ),
        (0x6b, &[0x17, 1, 0, 0, 1, 20], Some("off"), ALL.into()),
        // The third byte after the status keeps its value in every mode.
        (
            0x68,
            &[0x15, 1, 1, 1, 2, 1, 16],
            Some("ambient"),
            ALL.into(),
        ),
        (
            0x68,
            &[0x15, 1, 1, 0, 2, 1, 16],
            Some("cancelling"),
            ALL.into(),
        ),
        (0x68, &[0x15, 1, 0, 0, 2, 1, 16], Some("off"), ALL.into()),
        (
            0x67,
            &[0x22, 1, 1, 0, 20],
            Some("ambient"),
            ambient_only.clone(),
        ),
        (0x67, &[0x22, 1, 0, 0, 20], Some("off"), ambient_only),
        // A transition, an unknown selector, a voice setting or a level out of range, and
        // lengths of other layouts.
        (0x6b, &[0x17, 0, 1, 1, 1, 20], None, vec![]),
        (0x6b, &[0x17, 1, 1, 2, 1, 20], None, vec![]),
        (0x6b, &[0x17, 1, 1, 1, 2, 20], None, vec![]),
        (0x6b, &[0x17, 1, 1, 1, 1, 21], None, vec![]),
        (0x6b, &[0x17, 1, 1, 1, 1, 20, 0], None, vec![]),
        (0x6b, &[0x17, 1, 1, 1, 2, 1, 16], None, vec![]),
        (0x68, &[0x15, 1, 1, 1, 1, 20], None, vec![]),
    ];
    for (function, report, current, options) in cases {
        let query = [0x66, report[0]];
        for (opcode, asked) in [(0x67, true), (0x69, false)] {
            let mut payload = vec![opcode];
            payload.extend_from_slice(report);
            let replies: &[(&[u8], &[u8])] = &[(&query, &payload)];
            let replies = if asked { replies } else { &[] };
            let mut headset = Headset::new(FAMILY, &[function], replies);
            let mut effects = headset.step(Input::Opened);
            assert_eq!(headset.requests.last(), Some(&(DATA, query.to_vec())));
            if !asked {
                effects = headset.push(&payload);
            }
            assert_eq!(modes(&effects), (current, options.clone()), "{payload:x?}");
        }
    }
}

#[test]
fn a_transition_is_followed_by_a_read_of_the_listed_type() {
    let replies: &[(&[u8], &[u8])] = &[(&[0x66, 0x17], &[0x67, 0x17, 1, 1, 0, 0, 20])];
    let mut headset = Headset::new(FAMILY, &[0x6b], replies);
    headset.step(Input::Opened);
    let push = headset.push(&[0x69, 0x17, 0, 1, 1, 0, 20]);
    assert_eq!(modes(&push), (Some("cancelling"), ALL.to_vec()));
    assert!(push.contains(&arm(READ_RETRY, RETRY_MS)));
    let read = headset.step(Input::TimerFired(READ_RETRY));
    assert_eq!(headset.requests.last(), Some(&(DATA, vec![0x66, 0x17])));
    assert_eq!(modes(&read), (Some("cancelling"), ALL.to_vec()));
}

#[test]
fn an_unanswered_noise_query_is_asked_again() {
    let query = (DATA, vec![0x66, 0x17]);
    let mut headset = Headset::new(FAMILY, &[0x6b], &[]);
    let opened = headset.step(Input::Opened);
    assert_eq!(headset.requests.last(), Some(&query));
    assert!(opened.contains(&arm(READ_DRAIN, REPLY_MS)));

    // Without a mode the engine asks again, a limited number of times.
    let asked = headset.requests.len();
    for _ in 0..MAX_SETTLE_READS {
        let late = headset.step(Input::TimerFired(READ_DRAIN));
        assert_eq!(modes(&late), (None, vec![]));
        assert!(late.contains(&arm(READ_RETRY, RETRY_MS)));
        headset.step(Input::TimerFired(READ_RETRY));
    }
    let last = headset.step(Input::TimerFired(READ_DRAIN));
    assert!(!last.contains(&arm(READ_RETRY, RETRY_MS)));
    let repeats = headset.requests.split_off(asked);
    assert_eq!(repeats, vec![query; usize::from(MAX_SETTLE_READS)]);

    // A notification still states the mode, and a transition starts the queries again. A
    // mode that nothing confirms does not stay on display.
    let push = headset.push(&[0x69, 0x17, 1, 1, 0, 0, 20]);
    assert_eq!(modes(&push), (Some("cancelling"), ALL.to_vec()));
    let push = headset.push(&[0x69, 0x17, 0, 1, 1, 0, 20]);
    assert_eq!(modes(&push), (Some("cancelling"), ALL.to_vec()));
    headset.step(Input::TimerFired(READ_RETRY));
    let late = headset.step(Input::TimerFired(READ_DRAIN));
    assert_eq!(modes(&late), (None, vec![]));

    // A notification during a query answers in its place.
    headset.step(Input::TimerFired(READ_RETRY));
    let push = headset.push(&[0x69, 0x17, 1, 1, 1, 0, 20]);
    assert_eq!(modes(&push), (Some("ambient"), ALL.to_vec()));
    assert!(headset.step(Input::TimerFired(READ_DRAIN)).is_empty());
    let push = headset.push(&[0x69, 0x17, 0, 1, 1, 0, 20]);
    assert!(push.contains(&arm(READ_RETRY, RETRY_MS)));
}

#[test]
fn an_answered_noise_query_leaves_no_deadline() {
    let replies: &[(&[u8], &[u8])] = &[(&[0x66, 0x17], &[0x67, 0x17, 1, 1, 0, 0, 20])];
    let effects = Headset::new(FAMILY, &[0x6b], replies).step(Input::Opened);
    let deadline = effects.iter().rev().find(|effect| match effect {
        Effect::Arm { key, .. } | Effect::Cancel(key) => key == READ_DRAIN,
        _ => false,
    });
    assert_eq!(deadline, Some(&cancel(READ_DRAIN)));
}

#[test]
fn a_model_without_noise_control_is_not_asked_for_a_mode() {
    // The headset answers the query with a plausible state.
    let replies: &[(&[u8], &[u8])] = &[
        (&[0x22, 0x00], &[0x23, 0x00, 80, 0]),
        (&[0x66, 0x17], &[0x67, 0x17, 1, 1, 0, 0, 1]),
    ];
    let mut headset = Headset::new("wh-ch520", &[0x20, 0x6b], replies);
    let effects = headset.step(Input::Opened);
    assert_eq!(headset.requests.last(), Some(&(DATA, vec![0x22, 0x00])));
    assert_eq!(
        noise(&effects).unwrap().availability,
        Availability::Unsupported
    );
    assert_eq!(
        battery(&effects).1,
        [(Component::Headset, Some(80), Some(false))]
    );
}
