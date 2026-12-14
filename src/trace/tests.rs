use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::registry::{PnpSource, Registration};
use crate::session::Session;

const MANIFEST: &str = r#"
format = "0.2"
id = "test-audio"
version = "1.2.3"

[[model]]
id = "studio"
service_uuid = "3dc1457e-80ba-4383-a3ae-7ec2ac8646ed"
"#;

/// Derives every effect from its model's inputs, as the session contract requires.
#[derive(Default)]
struct Counting {
    received: usize,
}

impl Counting {
    fn noise(current: Option<&str>) -> Section {
        let option = |id: &str, write, tag| NoiseOption {
            id: id.into(),
            label: id.to_uppercase(),
            write,
            tag,
            // The option is restricted until the device reports a mode.
            restriction: (id == "quiet" && current.is_none()).then_some(Restriction::NeedsBothWorn),
        };
        Section::Noise(Noise {
            availability: Availability::Available,
            options: vec![
                option("quiet", WriteLevel::Verified, Some(NoiseTag::Cancelling)),
                option("outside", WriteLevel::Experimental, Some(NoiseTag::Ambient)),
                option("custom", WriteLevel::None, None),
            ],
            current: current.map(str::to_owned),
        })
    }
}

impl Engine for Counting {
    fn step(&mut self, input: Input<'_>) -> Vec<Effect> {
        match input {
            Input::Opened => vec![
                Effect::Send(vec![0x01, 0xab]),
                Effect::Arm {
                    key: "hello".into(),
                    delay_ms: 500,
                },
            ],
            Input::Received(bytes) => {
                self.received += bytes.len();
                vec![
                    Effect::Cancel("hello".into()),
                    Effect::Publish(Section::Identity(Identity {
                        model_name: Some("Studio".into()),
                        firmware: None,
                    })),
                    Effect::Publish(Section::Battery(Battery {
                        availability: Availability::Available,
                        readings: vec![
                            BatteryReading {
                                component: Component::Left,
                                percent: Some(u8::try_from(self.received).unwrap()),
                                charging: Some(false),
                            },
                            BatteryReading {
                                component: Component::Case,
                                percent: None,
                                charging: None,
                            },
                        ],
                    })),
                    Effect::Publish(Section::Placement(Placement {
                        availability: Availability::Available,
                        readings: vec![
                            PlacementReading {
                                component: Component::Left,
                                state: PlacementState::Worn,
                            },
                            PlacementReading {
                                component: Component::Right,
                                state: PlacementState::InCase,
                            },
                        ],
                    })),
                    Self::noise(None).into_publish(),
                    Effect::Ready,
                ]
            }
            Input::TimerFired(_) => vec![Effect::End(EndReason::Unresponsive)],
            Input::SetMode {
                request, option, ..
            } => vec![
                Self::noise(Some(option)).into_publish(),
                Effect::Finish {
                    request,
                    outcome: WriteOutcome::Confirmed,
                },
            ],
            Input::Expired(_) | Input::Closed(_) => Vec::new(),
        }
    }
}

trait IntoPublish {
    fn into_publish(self) -> Effect;
}

impl IntoPublish for Section {
    fn into_publish(self) -> Effect {
        Effect::Publish(self)
    }
}

fn registry() -> Registry {
    Registry::new(&[Registration {
        manifest: MANIFEST,
        create_engine: |_| Some(Box::new(Counting::default())),
    }])
}

fn header() -> Header {
    Header {
        trace: FORMAT,
        spec: SPEC.into(),
        plugin: Plugin {
            id: "test-audio".into(),
            version: "1.2.3".into(),
        },
        model: "studio".into(),
        discovery: Discovery {
            source: FactSource::Fresh,
            services: vec![Uuid::from_u128(0x3dc1_457e_80ba_4383_a3ae_7ec2_ac86_46ed)],
            pnp: Some(Pnp {
                source: PnpSource::Usb,
                vendor: 0x1234,
                product: 1,
            }),
        },
    }
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Shared {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Records one session that uses every input and returns every effect.
fn recorded_session() -> String {
    let sink = Shared::default();
    let now = Arc::new(Mutex::new(Instant::now()));
    let clock = {
        let now = now.clone();
        move || *now.lock().unwrap()
    };
    let mut recorder = Recorder::with_clock(
        Box::new(Counting::default()),
        sink.clone(),
        &header(),
        clock,
    )
    .unwrap();
    let inputs = [
        (0, Input::Opened),
        (120, Input::Received(&[0xfd, 0x00, 0x42])),
        (
            80,
            Input::SetMode {
                request: 2,
                option: "outside",
                timeout_ms: 2_000,
            },
        ),
        (2_000, Input::Expired(2)),
        (300, Input::TimerFired("hello")),
        (0, Input::Closed(CloseReason::EngineEnd)),
    ];
    for (delay_ms, input) in inputs {
        *now.lock().unwrap() += Duration::from_millis(delay_ms);
        recorder.step(input);
    }
    sink.text()
}

const EXPECTED: &str = concat!(
    r#"{"trace":1,"spec":"0.2","plugin":{"id":"test-audio","version":"1.2.3"},"model":"studio","#,
    r#""discovery":{"source":"fresh","services":["3dc1457e-80ba-4383-a3ae-7ec2ac8646ed"],"#,
    r#""pnp":{"source":"usb","vendor":4660,"product":1}}}"#,
    "\n",
    r#"{"at_ms":0,"input":{"type":"opened"},"effects":[{"type":"send","bytes":"01ab"},"#,
    r#"{"type":"arm","key":"hello","delay_ms":500}]}"#,
    "\n",
    r#"{"at_ms":120,"input":{"type":"received","bytes":"fd0042"},"effects":["#,
    r#"{"type":"cancel","key":"hello"},"#,
    r#"{"type":"publish","section":"identity","value":{"model_name":"Studio"}},"#,
    r#"{"type":"publish","section":"battery","value":{"availability":"available","readings":["#,
    r#"{"component":"left","percent":3,"charging":false},{"component":"case"}]}},"#,
    r#"{"type":"publish","section":"placement","value":{"availability":"available","readings":["#,
    r#"{"component":"left","state":"worn"},{"component":"right","state":"in_case"}]}},"#,
    r#"{"type":"publish","section":"noise","value":{"availability":"available","options":["#,
    r#"{"id":"quiet","label":"QUIET","write":"verified","tag":"cancelling","#,
    r#""restriction":"needs_both_worn"},"#,
    r#"{"id":"outside","label":"OUTSIDE","write":"experimental","tag":"ambient"},"#,
    r#"{"id":"custom","label":"CUSTOM","write":"none"}]}},"#,
    r#"{"type":"ready"}]}"#,
    "\n",
    r#"{"at_ms":200,"input":{"type":"set_mode","request":2,"option":"outside","timeout_ms":2000},"#,
    r#""effects":[{"type":"publish","section":"noise","value":{"availability":"available","#,
    r#""options":[{"id":"quiet","label":"QUIET","write":"verified","tag":"cancelling"},"#,
    r#"{"id":"outside","label":"OUTSIDE","write":"experimental","tag":"ambient"},"#,
    r#"{"id":"custom","label":"CUSTOM","write":"none"}],"current":"outside"}},"#,
    r#"{"type":"finish","request":2,"outcome":"confirmed"}]}"#,
    "\n",
    r#"{"at_ms":2200,"input":{"type":"expired","request":2},"effects":[]}"#,
    "\n",
    r#"{"at_ms":2500,"input":{"type":"timer_fired","key":"hello"},"#,
    r#""effects":[{"type":"end","reason":"unresponsive"}]}"#,
    "\n",
    r#"{"at_ms":2500,"input":{"type":"closed","reason":"engine_end"},"effects":[]}"#,
    "\n",
);

#[test]
fn a_trace_lists_each_input_with_its_time_and_the_effects_it_returned() {
    assert_eq!(recorded_session(), EXPECTED);
}

#[test]
fn a_recorded_session_replays_through_a_fresh_engine() {
    let trace = Trace::parse(&recorded_session()).unwrap();
    assert_eq!(trace.header, header());
    assert_eq!(trace.steps.len(), 6);
    assert_eq!(trace.steps[1].line, 3);
    assert_eq!(
        trace.steps[1].input,
        RecordedInput::Received {
            bytes: vec![0xfd, 0x00, 0x42]
        }
    );
    trace.replay(&registry()).unwrap();
}

#[test]
fn replay_stops_at_the_first_step_whose_effects_differ() {
    // One byte fewer changes the battery level the engine derives from that input.
    let text = recorded_session().replace(r#""bytes":"fd0042""#, r#""bytes":"fd00""#);
    let error = Trace::parse(&text)
        .unwrap()
        .replay(&registry())
        .unwrap_err();
    let TraceError::Diverged {
        line,
        recorded,
        replayed,
    } = &error
    else {
        panic!("expected a divergence, got {error}");
    };
    assert_eq!(*line, 3);
    assert!(recorded.contains(r#""percent":3"#));
    assert!(replayed.contains(r#""percent":2"#));
    assert!(error.to_string().starts_with("replay diverged at line 3: "));
}

#[test]
fn replay_needs_a_registered_plugin_that_declares_the_recorded_model() {
    let mut trace = Trace::parse(&recorded_session()).unwrap();
    trace.header.model = "portable".into();
    assert_eq!(
        trace.replay(&registry()).unwrap_err().to_string(),
        "no registered plugin test-audio has an engine for model portable"
    );
    trace.header.model = "studio".into();
    assert!(matches!(
        trace.replay(&Registry::new(&[])),
        Err(TraceError::UnknownProfile { .. })
    ));
}

#[test]
fn malformed_traces_are_rejected_with_the_line_at_fault() {
    let recorded = recorded_session();
    assert!(matches!(Trace::parse(" \n"), Err(TraceError::Empty)));

    let later_format = recorded.replacen(r#""trace":1"#, r#""trace":2"#, 1);
    assert_eq!(
        Trace::parse(&later_format).unwrap_err().to_string(),
        "unsupported trace format 2 for specification \"0.2\" \
         (expected format 1 for specification \"0.2\")"
    );
    let later_spec = recorded.replacen(r#""spec":"0.2""#, r#""spec":"0.3""#, 1);
    assert!(matches!(
        Trace::parse(&later_spec),
        Err(TraceError::UnsupportedVersion { .. })
    ));

    let faults = [
        (r#""bytes":"fd0042""#, r#""bytes":"fd004""#, 3),
        (r#""type":"expired""#, r#""type":"elapsed""#, 5),
        (r#""reason":"engine_end""#, r#""reason":"finished""#, 7),
        (r#""at_ms":2200,"#, r#""at_ms":2200,"note":"late","#, 5),
        (r#""model":"studio","#, "", 1),
    ];
    for (from, to, expected) in faults {
        let text = recorded.replacen(from, to, 1);
        assert_ne!(text, recorded);
        match Trace::parse(&text) {
            Err(TraceError::Syntax { line, .. }) => assert_eq!(line, expected),
            other => panic!("expected a syntax error at line {expected}, got {other:?}"),
        }
    }
}

#[test]
fn blank_lines_keep_the_line_numbers_of_the_steps_around_them() {
    let text = recorded_session().replacen('\n', "\n\n", 1);
    let trace = Trace::parse(&text).unwrap();
    assert_eq!(trace.steps[0].line, 3);
    trace.replay(&registry()).unwrap();
}

#[test]
fn a_step_cut_off_by_a_failed_write_is_left_out_of_the_trace() {
    let recorded = recorded_session();
    let complete = Trace::parse(&recorded).unwrap();
    // The text ends partway through the fifth step, with no newline after it.
    let cut = recorded
        .find(r#"{"at_ms":2500,"input":{"type":"timer_fired""#)
        .unwrap()
        + 30;
    let trace = Trace::parse(&recorded[..cut]).unwrap();
    assert_eq!(trace.steps, complete.steps[..4]);
    trace.replay(&registry()).unwrap();

    // A whole final step counts even when only its newline is missing.
    let trace = Trace::parse(recorded.trim_end()).unwrap();
    assert_eq!(trace.steps, complete.steps);

    // A damaged line that was written out in full is still a fault.
    let damaged = format!("{}\n", &recorded[..cut]);
    assert!(matches!(
        Trace::parse(&damaged),
        Err(TraceError::Syntax { line: 6, .. })
    ));
}

#[test]
fn a_host_session_records_its_final_close() {
    let sink = Shared::default();
    let recorder = Recorder::start(Box::new(Counting::default()), sink.clone(), &header()).unwrap();
    let mut session = Session::open(Box::new(recorder));
    session.receive(session.generation(), &[0x07]);
    assert!(session.is_ready());
    drop(session);

    let trace = Trace::parse(&sink.text()).unwrap();
    let inputs: Vec<_> = trace.steps.iter().map(|step| &step.input).collect();
    assert_eq!(
        inputs,
        [
            &RecordedInput::Opened,
            &RecordedInput::Received { bytes: vec![0x07] },
            &RecordedInput::Closed {
                reason: CloseReason::HostStop
            },
        ]
    );
    trace.replay(&registry()).unwrap();
}

#[test]
fn a_sink_that_fails_ends_the_trace_and_leaves_the_engine_running() {
    /// Accepts the header and one step.
    struct Limited(Shared, usize);

    impl Write for Limited {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.1 == 0 {
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.1 -= 1;
            self.0.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let sink = Shared::default();
    let mut recorder = Recorder::start(
        Box::new(Counting::default()),
        Limited(sink.clone(), 2),
        &header(),
    )
    .unwrap();
    assert_eq!(recorder.step(Input::Opened).len(), 2);
    assert_eq!(recorder.step(Input::Received(&[0x07])).len(), 6);
    assert_eq!(
        recorder.step(Input::TimerFired("hello")),
        [Effect::End(EndReason::Unresponsive)]
    );
    let trace = Trace::parse(&sink.text()).unwrap();
    assert_eq!(trace.steps.len(), 1);

    let unusable = Recorder::start(
        Box::new(Counting::default()),
        Limited(Shared::default(), 0),
        &header(),
    );
    assert!(unusable.is_err());
}

#[test]
fn each_session_gets_its_own_private_file() {
    let directory =
        std::env::temp_dir().join(format!("bluebabel-trace-test-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let header = header();
    // Sessions that start within the same second must not share or replace a file.
    let files: Vec<_> = (0..3)
        .map(|_| create_file(&directory, &header).unwrap())
        .collect();
    let mut names: Vec<_> = std::fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 3);
    for name in &names {
        assert!(name.starts_with("test-audio-studio-"), "{name}");
        assert!(name.ends_with(".jsonl"), "{name}");
    }
    #[cfg(unix)]
    for file in &files {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    drop(files);
    std::fs::remove_dir_all(&directory).unwrap();

    let missing = create_file(&directory, &header).unwrap_err();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
}
