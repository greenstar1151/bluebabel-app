use crate::wire::Decoder;
use bluebabel_device_contract::{
    Availability, Battery, BatteryReading, Component, Effect, Engine, Identity, Input, Noise,
    NoiseOption, NoiseTag, Section, WriteOutcome,
};

const STATUS: u8 = 0x60;
const EXTENDED_STATUS: u8 = 0x61;
const MODE_UPDATE: u8 = 0x77;

const MODES: [(&str, &str, NoiseTag); 4] = [
    ("off", "Off", NoiseTag::Off),
    ("cancelling", "Noise cancelling", NoiseTag::Cancelling),
    ("ambient", "Ambient sound", NoiseTag::Ambient),
    ("adaptive", "Adaptive", NoiseTag::Adaptive),
];

pub(crate) struct GalaxyBuds {
    model_name: &'static str,
    decoder: Decoder,
    ready: bool,
}

impl GalaxyBuds {
    pub(crate) fn new(model_name: &'static str) -> Self {
        Self {
            model_name,
            decoder: Decoder::default(),
            ready: false,
        }
    }

    fn receive(&mut self, bytes: &[u8]) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut became_ready = false;
        self.decoder.feed(bytes, |id, payload| {
            let mut observe = |effects: &mut Vec<Effect>| {
                if !self.ready {
                    self.ready = true;
                    became_ready = true;
                    effects.push(Effect::Publish(Section::Identity(Identity {
                        model_name: Some(self.model_name.into()),
                        firmware: None,
                    })));
                }
            };
            match (id, payload) {
                (STATUS, [_, left, right, _, _, _, case, charging, ..]) => {
                    observe(&mut effects);
                    effects.push(battery([*left, *right, *case], Some(*charging)));
                }
                (EXTENDED_STATUS, [_, _, left, right, _, _, _, case, _, _, _, _, mode, _, ..]) => {
                    // Only the base extended status layout is established for this model.
                    observe(&mut effects);
                    effects.push(battery([*left, *right, *case], None));
                    effects.push(noise(*mode));
                }
                (MODE_UPDATE, [mode, ..]) => {
                    observe(&mut effects);
                    effects.push(noise(*mode));
                }
                _ => {}
            }
        });
        if became_ready {
            effects.push(Effect::Ready);
        }
        effects
    }
}

impl Engine for GalaxyBuds {
    fn step(&mut self, input: Input<'_>) -> Vec<Effect> {
        match input {
            Input::Opened => Vec::new(),
            Input::Received(bytes) => self.receive(bytes),
            Input::SetMode { request, .. } => vec![Effect::Finish {
                request,
                outcome: WriteOutcome::Unavailable,
            }],
            Input::TimerFired(_) | Input::Expired(_) | Input::Closed(_) => Vec::new(),
        }
    }
}

fn battery(levels: [u8; 3], charging: Option<u8>) -> Effect {
    let readings = [
        (Component::Left, 0x10),
        (Component::Right, 0x04),
        (Component::Case, 0x01),
    ]
    .into_iter()
    .zip(levels)
    // A zero level in a Galaxy report means the component is absent.
    .filter(|(_, level)| *level != 0)
    .map(|((component, mask), level)| BatteryReading {
        component,
        percent: (level <= 100).then_some(level),
        charging: charging.map(|flags| flags & mask != 0),
    })
    .collect();
    Effect::Publish(Section::Battery(Battery {
        availability: Availability::Available,
        readings,
    }))
}

fn noise(mode: u8) -> Effect {
    let current = MODES.get(usize::from(mode)).map(|(id, _, _)| (*id).into());
    let options = MODES
        .into_iter()
        .map(|(id, label, tag)| NoiseOption {
            id: id.into(),
            label: label.into(),
            selectable: false,
            tag: Some(tag),
        })
        .collect();
    Effect::Publish(Section::Noise(Noise {
        availability: Availability::Available,
        options,
        current,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{create_engine, wire::test_frame};
    use bluebabel_device_contract::CloseReason;

    fn battery_section(effects: &[Effect]) -> &Battery {
        effects
            .iter()
            .find_map(|effect| match effect {
                Effect::Publish(Section::Battery(battery)) => Some(battery),
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected a battery publication, got {effects:?}"))
    }

    #[test]
    fn opens_passively_and_waits_for_valid_device_observations() {
        assert!(create_engine("other").is_none());
        let mut engine = create_engine("buds4-pro").unwrap();
        assert!(engine.step(Input::Opened).is_empty());
        assert!(engine.step(Input::TimerFired("quiet")).is_empty());
        for (id, payload_len) in [
            (0x42, 2),
            (0x26, 22),
            (STATUS, 7),
            (EXTENDED_STATUS, 13),
            (MODE_UPDATE, 0),
        ] {
            let bytes = test_frame(id, &vec![0; payload_len], 0);
            assert!(engine.step(Input::Received(&bytes)).is_empty());
        }

        let bytes = test_frame(STATUS, &[1, 100, 99, 1, 1, 0x33, 87, 0x04], 0x0800);
        let expected_battery = Battery {
            availability: Availability::Available,
            readings: vec![
                BatteryReading {
                    component: Component::Left,
                    percent: Some(100),
                    charging: Some(false),
                },
                BatteryReading {
                    component: Component::Right,
                    percent: Some(99),
                    charging: Some(true),
                },
                BatteryReading {
                    component: Component::Case,
                    percent: Some(87),
                    charging: Some(false),
                },
            ],
        };
        assert_eq!(
            engine.step(Input::Received(&bytes)),
            [
                Effect::Publish(Section::Identity(Identity {
                    model_name: Some("Galaxy Buds4 Pro".into()),
                    firmware: None,
                })),
                Effect::Publish(Section::Battery(expected_battery.clone())),
                Effect::Ready,
            ]
        );
        assert_eq!(
            engine.step(Input::Received(&bytes)),
            [Effect::Publish(Section::Battery(expected_battery))]
        );
    }

    #[test]
    fn replaces_battery_readings_without_assuming_extended_charging() {
        let mut engine = create_engine("buds4-pro").unwrap();
        engine.step(Input::Opened);
        let short = test_frame(STATUS, &[1, 50, 62, 1, 1, 0, 80, 0x15], 0);
        let effects = engine.step(Input::Received(&short));
        assert!(
            battery_section(&effects)
                .readings
                .iter()
                .all(|r| r.charging == Some(true))
        );

        let mut extended = [0; 43];
        extended[2] = 0xff;
        extended[3] = 42;
        extended[12] = 3;
        extended[42] = 0x15;
        let frame = test_frame(EXTENDED_STATUS, &extended, 0xc400);
        let effects = engine.step(Input::Received(&frame));
        assert_eq!(
            effects,
            [
                Effect::Publish(Section::Battery(Battery {
                    availability: Availability::Available,
                    readings: vec![
                        BatteryReading {
                            component: Component::Left,
                            percent: None,
                            charging: None
                        },
                        BatteryReading {
                            component: Component::Right,
                            percent: Some(42),
                            charging: None
                        },
                    ],
                })),
                noise(3),
            ]
        );

        extended[2] = 0;
        extended[3] = 0;
        let frame = test_frame(EXTENDED_STATUS, &extended[..14], 0);
        let effects = engine.step(Input::Received(&frame));
        assert!(battery_section(&effects).readings.is_empty());
    }

    #[test]
    fn mode_notifications_publish_only_read_only_options() {
        let mut engine = create_engine("buds4-pro").unwrap();
        engine.step(Input::Opened);
        let bytes = test_frame(MODE_UPDATE, &[1, 0xfd, 0xdd], 0x4000);
        let effects = engine.step(Input::Received(&bytes));
        let [
            Effect::Publish(Section::Identity(identity)),
            Effect::Publish(Section::Noise(noise)),
            Effect::Ready,
        ] = effects.as_slice()
        else {
            panic!("expected identity, noise and ready, got {effects:?}");
        };
        assert_eq!(identity.model_name.as_deref(), Some("Galaxy Buds4 Pro"));
        assert_eq!(identity.firmware, None);
        assert_eq!(noise.availability, Availability::Available);
        assert_eq!(noise.current.as_deref(), Some("cancelling"));
        assert_eq!(
            noise
                .options
                .iter()
                .map(|option| (option.id.as_str(), option.tag))
                .collect::<Vec<_>>(),
            [
                ("off", Some(NoiseTag::Off)),
                ("cancelling", Some(NoiseTag::Cancelling)),
                ("ambient", Some(NoiseTag::Ambient)),
                ("adaptive", Some(NoiseTag::Adaptive)),
            ]
        );
        assert!(
            noise
                .options
                .iter()
                .all(|option| !option.selectable && !option.label.is_empty())
        );

        let bytes = test_frame(MODE_UPDATE, &[0xff], 0);
        let effects = engine.step(Input::Received(&bytes));
        let [Effect::Publish(Section::Noise(unknown))] = effects.as_slice() else {
            panic!("expected the unknown mode, got {effects:?}");
        };
        assert_eq!(unknown.current, None);
        assert_eq!(unknown.options, noise.options);

        assert_eq!(
            engine.step(Input::SetMode {
                request: 1,
                option: "adaptive",
                timeout_ms: 200
            }),
            [Effect::Finish {
                request: 1,
                outcome: WriteOutcome::Unavailable
            }]
        );
        assert!(engine.step(Input::Expired(1)).is_empty());
        assert!(engine.step(Input::Closed(CloseReason::HostStop)).is_empty());
    }
}
