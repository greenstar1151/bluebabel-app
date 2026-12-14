use crate::wire::{self, Decoder};
use bluebabel_device_contract::{
    Availability, Battery, BatteryReading, Component, Effect, EndReason, Engine, Identity, Input,
    Noise, NoiseOption, NoiseTag, RequestId, Section, WriteLevel, WriteOutcome,
};

const DEBUG_ALL_DATA: u8 = 0x26;
const ACK: u8 = 0x42;
const STATUS: u8 = 0x60;
const EXTENDED_STATUS: u8 = 0x61;
const MODE_UPDATE: u8 = 0x77;
const MODE_SET: u8 = 0x78;

const HANDSHAKE: &str = "galaxy.handshake";
const HANDSHAKE_MS: u32 = 5_000;
const ORPHAN_DRAIN: &str = "galaxy.orphan-drain";
const ORPHAN_DRAIN_MS: u32 = 2_000;

const MODES: [(&str, &str, NoiseTag); 4] = [
    ("off", "Off", NoiseTag::Off),
    ("cancelling", "Noise cancelling", NoiseTag::Cancelling),
    ("ambient", "Ambient sound", NoiseTag::Ambient),
    ("adaptive", "Adaptive", NoiseTag::Adaptive),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Handshaking,
    Ready,
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingWrite {
    request: RequestId,
    target: u8,
    started_from: Option<u8>,
}

pub(crate) struct GalaxyBuds {
    model_name: &'static str,
    firmware: Option<String>,
    decoder: Decoder,
    phase: Phase,
    observed_mode: Option<u8>,
    pending: Option<PendingWrite>,
    orphaned_target: Option<u8>,
}

impl GalaxyBuds {
    pub(crate) fn new(model_name: &'static str) -> Self {
        Self {
            model_name,
            firmware: None,
            decoder: Decoder::default(),
            phase: Phase::Idle,
            observed_mode: None,
            pending: None,
            orphaned_target: None,
        }
    }

    fn identity(&self) -> Identity {
        Identity {
            model_name: Some(self.model_name.into()),
            firmware: self.firmware.clone(),
        }
    }

    fn mark_observed(&mut self, became_ready: &mut bool, effects: &mut Vec<Effect>) {
        if self.phase == Phase::Handshaking {
            self.phase = Phase::Ready;
            *became_ready = true;
            effects.push(Effect::Cancel(HANDSHAKE.into()));
            effects.push(Effect::Publish(Section::Identity(self.identity())));
            effects.push(Effect::Send(wire::encode(DEBUG_ALL_DATA, &[])));
        }
    }

    fn clear_orphan(&mut self, effects: &mut Vec<Effect>) {
        if self.orphaned_target.take().is_some() {
            effects.push(Effect::Cancel(ORPHAN_DRAIN.into()));
        }
    }

    fn handle_attributable_mode(&mut self, mode: u8, effects: &mut Vec<Effect>) {
        self.observed_mode = Some(mode);
        effects.push(noise(mode));

        if self.orphaned_target == Some(mode) {
            self.clear_orphan(effects);
            return;
        }

        if let Some(write) = self.pending.take() {
            self.clear_orphan(effects);
            let outcome = if mode == write.target {
                WriteOutcome::Confirmed
            } else {
                WriteOutcome::Different
            };
            effects.push(Effect::Finish {
                request: write.request,
                outcome,
            });
        }
    }

    fn handle_status_mode(&mut self, mode: u8, effects: &mut Vec<Effect>) {
        self.observed_mode = Some(mode);
        effects.push(noise(mode));

        let Some(write) = self.pending else {
            return;
        };
        if mode == write.target && write.started_from != Some(write.target) {
            if self.orphaned_target == Some(mode) {
                self.clear_orphan(effects);
                return;
            }
            self.pending = None;
            self.clear_orphan(effects);
            effects.push(Effect::Finish {
                request: write.request,
                outcome: WriteOutcome::Confirmed,
            });
        }
    }

    fn receive(&mut self, bytes: &[u8]) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut became_ready = false;
        let mut frames = Vec::new();
        self.decoder.feed(bytes, |id, payload| {
            frames.push((id, payload.to_vec()));
        });

        for (id, payload) in frames {
            match (id, payload.as_slice()) {
                (STATUS, [_, left, right, _, _, _, case, charging, ..]) => {
                    self.mark_observed(&mut became_ready, &mut effects);
                    effects.push(battery([*left, *right, *case], Some(*charging)));
                }
                (EXTENDED_STATUS, [_, _, left, right, _, _, _, case, _, _, _, _, mode, _, ..]) => {
                    // Only the base extended status layout is established for this model.
                    self.mark_observed(&mut became_ready, &mut effects);
                    effects.push(battery([*left, *right, *case], None));
                    self.handle_status_mode(*mode, &mut effects);
                }
                (MODE_UPDATE, [mode, ..]) => {
                    self.mark_observed(&mut became_ready, &mut effects);
                    self.handle_attributable_mode(*mode, &mut effects);
                }
                (ACK, [MODE_SET, mode, ..]) => {
                    self.mark_observed(&mut became_ready, &mut effects);
                    self.handle_attributable_mode(*mode, &mut effects);
                }
                (DEBUG_ALL_DATA, payload) => {
                    if let Some(firmware) = parse_firmware(payload)
                        && self.firmware.as_deref() != Some(firmware.as_str())
                    {
                        self.firmware = Some(firmware);
                        if self.phase == Phase::Ready {
                            effects.push(Effect::Publish(Section::Identity(self.identity())));
                        }
                    }
                }
                _ => {}
            }
        }
        if became_ready {
            effects.push(Effect::Ready);
        }
        effects
    }

    fn set_mode(&mut self, request: RequestId, option: &str) -> Vec<Effect> {
        let Some(target) = mode_byte(option) else {
            return vec![Effect::Finish {
                request,
                outcome: WriteOutcome::Unavailable,
            }];
        };
        if self.phase != Phase::Ready || self.observed_mode.is_none() || self.pending.is_some() {
            return vec![Effect::Finish {
                request,
                outcome: WriteOutcome::Unavailable,
            }];
        }
        self.pending = Some(PendingWrite {
            request,
            target,
            started_from: self.observed_mode,
        });
        vec![Effect::Send(wire::encode(MODE_SET, &[target]))]
    }

    fn expire(&mut self, request: RequestId) -> Vec<Effect> {
        let Some(write) = self.pending.take_if(|write| write.request == request) else {
            return Vec::new();
        };
        self.orphaned_target = Some(write.target);
        vec![Effect::Arm {
            key: ORPHAN_DRAIN.into(),
            delay_ms: ORPHAN_DRAIN_MS,
        }]
    }
}

impl Engine for GalaxyBuds {
    fn step(&mut self, input: Input<'_>) -> Vec<Effect> {
        match input {
            Input::Closed(_) => {
                self.phase = Phase::Ended;
                self.pending = None;
                self.orphaned_target = None;
                Vec::new()
            }
            Input::Opened if self.phase == Phase::Idle => {
                self.phase = Phase::Handshaking;
                vec![Effect::Arm {
                    key: HANDSHAKE.into(),
                    delay_ms: HANDSHAKE_MS,
                }]
            }
            _ if matches!(self.phase, Phase::Idle | Phase::Ended) => Vec::new(),
            Input::Opened => Vec::new(),
            Input::Received(bytes) => self.receive(bytes),
            Input::SetMode {
                request, option, ..
            } => self.set_mode(request, option),
            Input::Expired(request) => self.expire(request),
            Input::TimerFired(HANDSHAKE) => {
                if self.phase == Phase::Handshaking {
                    self.phase = Phase::Ended;
                    vec![Effect::End(EndReason::Unresponsive)]
                } else {
                    Vec::new()
                }
            }
            Input::TimerFired(ORPHAN_DRAIN) => {
                self.orphaned_target = None;
                Vec::new()
            }
            Input::TimerFired(_) => Vec::new(),
        }
    }
}

fn mode_byte(option: &str) -> Option<u8> {
    MODES
        .iter()
        .position(|(id, _, _)| *id == option)
        .and_then(|index| u8::try_from(index).ok())
}

fn parse_firmware(payload: &[u8]) -> Option<String> {
    let field = payload.get(2..22)?;
    let end = field
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(field.len());
    let text = std::str::from_utf8(&field[..end]).ok()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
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
            // Device evidence for the registered model covers all four modes.
            write: WriteLevel::Verified,
            tag: Some(tag),
            restriction: None,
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
        assert_eq!(
            engine.step(Input::Opened),
            [Effect::Arm {
                key: HANDSHAKE.into(),
                delay_ms: HANDSHAKE_MS,
            }]
        );
        assert!(engine.step(Input::TimerFired("quiet")).is_empty());
        for (id, payload_len) in [
            (ACK, 1),
            (ACK, 2),
            (DEBUG_ALL_DATA, 22),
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
                Effect::Cancel(HANDSHAKE.into()),
                Effect::Publish(Section::Identity(Identity {
                    model_name: Some("Galaxy Buds4 Pro".into()),
                    firmware: None,
                })),
                Effect::Send(wire::encode(DEBUG_ALL_DATA, &[])),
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
    fn silent_device_ends_session_when_handshake_timer_fires() {
        let mut silent = create_engine("buds4-pro").unwrap();
        assert_eq!(
            silent.step(Input::Opened),
            [Effect::Arm {
                key: HANDSHAKE.into(),
                delay_ms: HANDSHAKE_MS,
            }]
        );
        assert_eq!(
            silent.step(Input::TimerFired(HANDSHAKE)),
            [Effect::End(EndReason::Unresponsive)]
        );
        assert!(silent.step(Input::TimerFired(HANDSHAKE)).is_empty());
        assert!(
            silent
                .step(Input::Received(&test_frame(MODE_UPDATE, &[1], 0)))
                .is_empty()
        );

        let mut noisy = create_engine("buds4-pro").unwrap();
        noisy.step(Input::Opened);
        assert!(
            noisy
                .step(Input::Received(&test_frame(STATUS, &[0; 7], 0)))
                .is_empty()
        );
        assert!(
            noisy
                .step(Input::Received(&test_frame(0xff, &[1, 2, 3], 0)))
                .is_empty()
        );
        assert_eq!(
            noisy.step(Input::TimerFired(HANDSHAKE)),
            [Effect::End(EndReason::Unresponsive)]
        );
    }

    #[test]
    fn handshake_timer_callback_after_readiness_is_ignored() {
        let mut engine = create_engine("buds4-pro").unwrap();
        assert_eq!(
            engine.step(Input::Opened),
            [Effect::Arm {
                key: HANDSHAKE.into(),
                delay_ms: HANDSHAKE_MS,
            }]
        );
        assert_eq!(
            engine.step(Input::Received(&test_frame(MODE_UPDATE, &[1], 0))),
            [
                Effect::Cancel(HANDSHAKE.into()),
                Effect::Publish(Section::Identity(Identity {
                    model_name: Some("Galaxy Buds4 Pro".into()),
                    firmware: None,
                })),
                Effect::Send(wire::encode(DEBUG_ALL_DATA, &[])),
                noise(1),
                Effect::Ready,
            ]
        );
        assert!(engine.step(Input::TimerFired(HANDSHAKE)).is_empty());
        assert_eq!(
            engine.step(Input::Received(&test_frame(MODE_UPDATE, &[2], 0))),
            [noise(2)]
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
    fn decodes_firmware_from_debug_all_data() {
        let mut engine = create_engine("buds4-pro").unwrap();
        engine.step(Input::Opened);
        engine.step(Input::Received(&test_frame(MODE_UPDATE, &[1], 0)));

        let mut debug = [0u8; 24];
        debug[2..14].copy_from_slice(b"R640XXU0AZD2");
        assert_eq!(
            engine.step(Input::Received(&test_frame(DEBUG_ALL_DATA, &debug, 0))),
            [Effect::Publish(Section::Identity(Identity {
                model_name: Some("Galaxy Buds4 Pro".into()),
                firmware: Some("R640XXU0AZD2".into()),
            }))]
        );
        // Duplicate firmware reports do not republish.
        assert!(
            engine
                .step(Input::Received(&test_frame(DEBUG_ALL_DATA, &debug, 0)))
                .is_empty()
        );
    }

    #[test]
    fn mode_write_confirms_via_ack_or_notification_and_reports_divergence() {
        let mut engine = create_engine("buds4-pro").unwrap();
        engine.step(Input::Opened);
        assert_eq!(
            engine.step(Input::SetMode {
                request: 1,
                option: "cancelling",
                timeout_ms: 2000,
            }),
            [Effect::Finish {
                request: 1,
                outcome: WriteOutcome::Unavailable,
            }]
        );

        let init = engine.step(Input::Received(&test_frame(MODE_UPDATE, &[0], 0)));
        let Some(Effect::Publish(Section::Noise(initial))) = init
            .iter()
            .find(|effect| matches!(effect, Effect::Publish(Section::Noise(_))))
        else {
            panic!("expected initial noise section");
        };
        assert_eq!(initial.current.as_deref(), Some("off"));
        assert!(
            initial
                .options
                .iter()
                .all(|option| option.write == WriteLevel::Verified)
        );

        // 0x42 delivery-only ACK (no mode byte) cannot confirm.
        assert_eq!(
            engine.step(Input::SetMode {
                request: 2,
                option: "cancelling",
                timeout_ms: 2000,
            }),
            [Effect::Send(wire::encode(MODE_SET, &[1]))]
        );
        assert!(
            engine
                .step(Input::Received(&test_frame(ACK, &[MODE_SET], 0)))
                .is_empty()
        );

        // 0x42 quoting the written mode publishes and confirms.
        assert_eq!(
            engine.step(Input::Received(&test_frame(ACK, &[MODE_SET, 1], 0))),
            [
                noise(1),
                Effect::Finish {
                    request: 2,
                    outcome: WriteOutcome::Confirmed,
                },
            ]
        );

        // 0x77 reporting a different mode settles as Different.
        assert_eq!(
            engine.step(Input::SetMode {
                request: 3,
                option: "adaptive",
                timeout_ms: 2000,
            }),
            [Effect::Send(wire::encode(MODE_SET, &[3]))]
        );
        assert_eq!(
            engine.step(Input::Received(&test_frame(MODE_UPDATE, &[2], 0x4000))),
            [
                noise(2),
                Effect::Finish {
                    request: 3,
                    outcome: WriteOutcome::Different,
                },
            ]
        );

        // Unknown option is unavailable.
        assert_eq!(
            engine.step(Input::SetMode {
                request: 4,
                option: "unknown",
                timeout_ms: 2000,
            }),
            [Effect::Finish {
                request: 4,
                outcome: WriteOutcome::Unavailable,
            }]
        );
    }

    #[test]
    fn stale_extended_status_does_not_fail_an_in_flight_write() {
        let mut engine = create_engine("buds4-pro").unwrap();
        engine.step(Input::Opened);

        let mut extended = [0u8; 14];
        extended[2] = 80;
        extended[3] = 80;
        extended[12] = 0; // Off
        engine.step(Input::Received(&test_frame(EXTENDED_STATUS, &extended, 0)));

        assert_eq!(
            engine.step(Input::SetMode {
                request: 1,
                option: "ambient",
                timeout_ms: 2000,
            }),
            [Effect::Send(wire::encode(MODE_SET, &[2]))]
        );

        // A stale 0x61 still showing Off publishes without finishing as Different.
        let stale_effects =
            engine.step(Input::Received(&test_frame(EXTENDED_STATUS, &extended, 0)));
        assert!(
            !stale_effects
                .iter()
                .any(|effect| matches!(effect, Effect::Finish { .. }))
        );

        // When 0x77 arrives with Ambient, the write confirms.
        assert_eq!(
            engine.step(Input::Received(&test_frame(MODE_UPDATE, &[2], 0))),
            [
                noise(2),
                Effect::Finish {
                    request: 1,
                    outcome: WriteOutcome::Confirmed,
                },
            ]
        );
    }

    #[test]
    fn expired_write_reply_cannot_confirm_or_contradict_the_next_request() {
        let mut engine = create_engine("buds4-pro").unwrap();
        engine.step(Input::Opened);
        engine.step(Input::Received(&test_frame(MODE_UPDATE, &[0], 0)));

        // Request 1 asks for Cancelling and expires.
        assert_eq!(
            engine.step(Input::SetMode {
                request: 1,
                option: "cancelling",
                timeout_ms: 2000,
            }),
            [Effect::Send(wire::encode(MODE_SET, &[1]))]
        );
        assert_eq!(
            engine.step(Input::Expired(1)),
            [Effect::Arm {
                key: ORPHAN_DRAIN.into(),
                delay_ms: ORPHAN_DRAIN_MS,
            }]
        );

        // Request 2 also asks for Cancelling.
        assert_eq!(
            engine.step(Input::SetMode {
                request: 2,
                option: "cancelling",
                timeout_ms: 2000,
            }),
            [Effect::Send(wire::encode(MODE_SET, &[1]))]
        );

        // The first Cancelling notification could belong to expired request 1.
        assert_eq!(
            engine.step(Input::Received(&test_frame(MODE_UPDATE, &[1], 0))),
            [noise(1), Effect::Cancel(ORPHAN_DRAIN.into())]
        );

        // The second reply confirms request 2.
        assert_eq!(
            engine.step(Input::Received(&test_frame(ACK, &[MODE_SET, 1], 0))),
            [
                noise(1),
                Effect::Finish {
                    request: 2,
                    outcome: WriteOutcome::Confirmed,
                },
            ]
        );

        // An expired write whose reply never arrives drains cleanly on timer expiry.
        engine.step(Input::SetMode {
            request: 3,
            option: "ambient",
            timeout_ms: 2000,
        });
        assert_eq!(
            engine.step(Input::Expired(3)),
            [Effect::Arm {
                key: ORPHAN_DRAIN.into(),
                delay_ms: ORPHAN_DRAIN_MS,
            }]
        );
        assert!(engine.step(Input::TimerFired(ORPHAN_DRAIN)).is_empty());

        engine.step(Input::SetMode {
            request: 4,
            option: "ambient",
            timeout_ms: 2000,
        });
        assert_eq!(
            engine.step(Input::Received(&test_frame(MODE_UPDATE, &[2], 0))),
            [
                noise(2),
                Effect::Finish {
                    request: 4,
                    outcome: WriteOutcome::Confirmed,
                },
            ]
        );

        assert!(engine.step(Input::Closed(CloseReason::HostStop)).is_empty());
    }
}
