use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use bluebabel_device_contract::{
    Availability, BatteryReading, Component, Effect, EndReason, Input, NoiseOption, WriteLevel,
};

use super::*;

#[derive(Debug, PartialEq, Eq)]
enum Event {
    Opened,
    Received(Vec<u8>),
    Closed(CloseReason),
}

struct RecordingEngine {
    events: Arc<Mutex<Vec<Event>>>,
    effects: VecDeque<Vec<Effect>>,
}

impl RecordingEngine {
    fn scripted(effects: impl Into<VecDeque<Vec<Effect>>>) -> (Box<Self>, Arc<Mutex<Vec<Event>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let engine = Box::new(Self {
            events: Arc::clone(&events),
            effects: effects.into(),
        });
        (engine, events)
    }
}

impl Engine for RecordingEngine {
    fn step(&mut self, input: Input<'_>) -> Vec<Effect> {
        let mut events = self.events.lock().unwrap();
        match input {
            Input::Opened => events.push(Event::Opened),
            Input::Received(chunk) => events.push(Event::Received(chunk.to_vec())),
            Input::Closed(reason) => {
                events.push(Event::Closed(reason));
                return Vec::new();
            }
            input => panic!("unexpected input during replay: {input:?}"),
        }
        self.effects.pop_front().expect("unexpected replay step")
    }
}

#[test]
fn replay_delivers_chunks_in_order_and_replaces_whole_sections() {
    let last_battery = Battery {
        availability: Availability::Available,
        readings: vec![
            BatteryReading {
                component: Component::Left,
                percent: Some(0),
                charging: Some(false),
            },
            BatteryReading {
                component: Component::Right,
                percent: None,
                charging: None,
            },
        ],
    };
    let last_noise = Noise {
        availability: Availability::Available,
        options: vec![
            NoiseOption {
                id: "quiet".into(),
                label: "Quiet".into(),
                write: WriteLevel::Verified,
                tag: None,
                restriction: None,
            },
            NoiseOption {
                id: "outdoor".into(),
                label: "Outdoor profile".into(),
                write: WriteLevel::Verified,
                tag: None,
                restriction: None,
            },
        ],
        current: Some("outdoor".into()),
    };
    let (engine, events) = RecordingEngine::scripted([
        vec![
            Effect::Send(vec![0xaa]),
            Effect::Arm {
                key: "reply".into(),
                delay_ms: 1,
            },
            Effect::Publish(Section::Identity(Identity {
                model_name: None,
                firmware: Some("1.0".into()),
            })),
        ],
        vec![
            Effect::Cancel("reply".into()),
            Effect::Publish(Section::Battery(Battery {
                availability: Availability::Available,
                readings: vec![BatteryReading {
                    component: Component::Case,
                    percent: Some(42),
                    charging: Some(true),
                }],
            })),
            Effect::Publish(Section::Noise(Noise {
                availability: Availability::Unsupported,
                ..Noise::default()
            })),
            Effect::Ready,
        ],
        vec![
            Effect::Publish(Section::Identity(Identity {
                model_name: Some("Earbuds".into()),
                firmware: None,
            })),
            Effect::Publish(Section::Battery(last_battery.clone())),
            Effect::Publish(Section::Noise(last_noise.clone())),
        ],
    ]);

    let snapshot =
        Recording::replay_frames(engine, "# capture\n\n 00Af \r\n  # comment\n1a\n").unwrap();

    assert_eq!(
        *events.lock().unwrap(),
        [
            Event::Opened,
            Event::Received(vec![0x00, 0xaf]),
            Event::Received(vec![0x1a]),
            Event::Closed(CloseReason::HostStop),
        ]
    );
    assert_eq!(snapshot.identity.model_name.as_deref(), Some("Earbuds"));
    assert_eq!(snapshot.identity.firmware, None);
    assert_eq!(snapshot.battery, last_battery);
    assert_eq!(snapshot.noise, last_noise);
    assert_eq!(snapshot.noise_mode_label(), Some("Outdoor profile"));
}

#[test]
fn replay_stops_on_end_and_keeps_earlier_publications() {
    let noise = Noise {
        availability: Availability::Available,
        current: Some("unlisted".into()),
        ..Noise::default()
    };
    let (engine, events) = RecordingEngine::scripted([
        vec![],
        vec![
            Effect::Publish(Section::Noise(noise.clone())),
            Effect::End(EndReason::Unsupported),
        ],
    ]);

    let snapshot = Recording::replay_frames(engine, "ff\nzz\n").unwrap();

    assert_eq!(
        *events.lock().unwrap(),
        [
            Event::Opened,
            Event::Received(vec![0xff]),
            Event::Closed(CloseReason::EngineEnd)
        ]
    );
    assert_eq!(snapshot.identity, Identity::default());
    assert_eq!(snapshot.battery, Battery::default());
    assert_eq!(snapshot.noise, noise);
    assert_eq!(snapshot.noise_mode_label(), None);
}

#[test]
fn replay_honors_end_during_open() {
    let (engine, events) = RecordingEngine::scripted([vec![Effect::End(EndReason::Unresponsive)]]);

    let snapshot = Recording::replay_frames(engine, "ff\n").unwrap();

    assert_eq!(
        *events.lock().unwrap(),
        [Event::Opened, Event::Closed(CloseReason::EngineEnd)]
    );
    assert_eq!(snapshot.noise, Noise::default());
    assert_eq!(snapshot.noise_mode_label(), None);
}

#[test]
fn replay_reports_the_line_of_invalid_hex_and_closes_the_engine() {
    let (engine, events) = RecordingEngine::scripted([vec![], vec![]]);

    let error = Recording::replay_frames(engine, "# capture\n00\n\nabc\nff\n").unwrap_err();

    assert_eq!(
        *events.lock().unwrap(),
        [
            Event::Opened,
            Event::Received(vec![0x00]),
            Event::Closed(CloseReason::IoError)
        ]
    );
    assert_eq!(error.line, 4);
    assert_eq!(error.source, hex::FromHexError::OddLength);
}
