use bluebabel_device_contract::{
    Availability, BatteryReading, Component, Noise, NoiseOption, NoiseTag, PlacementState,
    Restriction, WriteLevel,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    Cancelling,
    Ambient,
}

impl Mode {
    const ALL: [Self; 3] = [Self::Off, Self::Cancelling, Self::Ambient];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Cancelling => "cancelling",
            Self::Ambient => "ambient",
        }
    }

    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.id() == id)
    }

    fn option(self, writable: bool, removed: bool) -> NoiseOption {
        let (label, tag) = match self {
            Self::Off => ("Off", NoiseTag::Off),
            Self::Cancelling => ("Noise cancelling", NoiseTag::Cancelling),
            Self::Ambient => ("Ambient sound", NoiseTag::Ambient),
        };
        NoiseOption {
            id: self.id().into(),
            label: label.into(),
            // The plugin's device evidence covers every mode of its registered model.
            write: if writable {
                WriteLevel::Verified
            } else {
                WriteLevel::None
            },
            tag: Some(tag),
            // A headset that is not worn acknowledges the other modes and returns to off.
            restriction: (removed && self != Self::Off).then_some(Restriction::NeedsWorn),
        }
    }
}

/// The type 0x19 settings are written as one block, including both adaptive fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoiseSettings([u8; 8]);

impl NoiseSettings {
    pub(crate) fn mode(self) -> Mode {
        match (self.0[2], self.0[3]) {
            (0, _) => Mode::Off,
            (_, 0) => Mode::Cancelling,
            _ => Mode::Ambient,
        }
    }

    pub(crate) fn set_payload(self, mode: Mode) -> Vec<u8> {
        let mut body = self.0;
        body[2] = u8::from(mode != Mode::Off);
        // The off setting retains the NC/ambient selector used when the effect is enabled.
        if mode != Mode::Off {
            body[3] = u8::from(mode == Mode::Ambient);
        }
        let mut payload = vec![0x68];
        payload.extend(body);
        payload
    }
}

pub(crate) fn noise_state(
    settings: Option<NoiseSettings>,
    availability: Availability,
    writable: bool,
    removed: bool,
) -> Noise {
    match settings {
        Some(settings) => Noise {
            availability,
            options: Mode::ALL.map(|mode| mode.option(writable, removed)).into(),
            current: Some(settings.mode().id().into()),
        },
        None => Noise {
            availability,
            ..Noise::default()
        },
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Message<'a> {
    Protocol {
        table1: bool,
        table2: bool,
    },
    UnsupportedProtocol,
    Model(&'a str),
    Firmware(&'a str),
    Support(&'a [u8]),
    Battery {
        kind: u8,
        reading: BatteryReading,
    },
    Noise {
        reply: bool,
        settings: NoiseSettings,
    },
    UnsettledNoise {
        reply: bool,
    },
    /// The wear state on table 2. `None` is a state other than worn or removed.
    Wear(Option<PlacementState>),
    /// Whether head gesture training is available, on table 1. The headset pushes it as
    /// it is put on or taken off, and pushes no wear state of its own.
    GestureTraining,
}

pub(crate) fn decode(payload: &[u8]) -> Option<Message<'_>> {
    match *payload {
        [0x01, 0x00, _, _, _, _, table1 @ 0..=1, table2 @ 0..=1] => Some(Message::Protocol {
            table1: table1 == 0,
            table2: table2 == 0,
        }),
        [0x01, 0x00, _, _] => Some(Message::UnsupportedProtocol),
        [0x05, kind @ (1 | 2), length, ref text @ ..]
            if length != 0 && usize::from(length) == text.len() =>
        {
            let name = std::str::from_utf8(text).ok()?;
            Some(if kind == 1 {
                Message::Model(name)
            } else {
                Message::Firmware(name)
            })
        }
        [0x07, 0x00, count, ref entries @ ..] if entries.len() == usize::from(count) * 2 => {
            Some(Message::Support(entries))
        }
        [0x23 | 0x25, kind @ 0, level, charge] | [0x23 | 0x25, kind @ 8, level, charge, _] => {
            let reading = BatteryReading {
                component: Component::Headset,
                percent: (level <= 100).then_some(level),
                charging: match charge {
                    0 | 3 => Some(false), // Not charging or charge complete.
                    1 => Some(true),
                    _ => None,
                },
            };
            Some(Message::Battery { kind, reading })
        }
        [opcode @ (0x67 | 0x69), 0x19, ref tail @ ..] => match *tail {
            [
                1,
                on @ 0..=1,
                ambient @ 0..=1,
                voice @ 0..=1,
                level @ 0..=20,
                adaptive,
                sensitivity,
            ] => Some(Message::Noise {
                reply: opcode == 0x67,
                settings: NoiseSettings([
                    0x19,
                    1,
                    on,
                    ambient,
                    voice,
                    level,
                    adaptive,
                    sensitivity,
                ]),
            }),
            _ => Some(Message::UnsettledNoise {
                reply: opcode == 0x67,
            }),
        },
        [0xf3 | 0xf5, 0x00, state] => Some(Message::Wear(match state {
            0 => Some(PlacementState::Worn),
            4 => Some(PlacementState::Removed),
            _ => None,
        })),
        [0xf5, 0x10, _, _] => Some(Message::GestureTraining),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_writes_preserve_neighboring_settings() {
        let Some(Message::Noise { settings, .. }) =
            decode(&[0x67, 0x19, 1, 1, 1, 1, 17, 0xac, 0x84])
        else {
            panic!("expected final noise report")
        };
        assert_eq!(settings.mode(), Mode::Ambient);
        assert_eq!(
            settings.set_payload(Mode::Off),
            [0x68, 0x19, 1, 0, 1, 1, 17, 0xac, 0x84]
        );
        assert_eq!(
            settings.set_payload(Mode::Cancelling),
            [0x68, 0x19, 1, 1, 0, 1, 17, 0xac, 0x84]
        );
        assert_eq!(
            decode(&[0x69, 0x19, 0, 1, 1, 0, 14, 1, 2]),
            Some(Message::UnsettledNoise { reply: false })
        );
        assert_eq!(
            decode(&[0x67, 0x19, 1, 1, 7, 0, 14, 1, 2]),
            Some(Message::UnsettledNoise { reply: true })
        );
        assert_eq!(
            decode(&[0x67, 0x19, 1, 1, 1, 0, 14]),
            Some(Message::UnsettledNoise { reply: true })
        );
    }

    #[test]
    fn rejects_incomplete_identity_and_support_records() {
        assert_eq!(decode(&[5, 1, 0]), None);
        assert_eq!(decode(&[5, 1, 1, 0xff]), None);
        assert_eq!(decode(&[5, 2, 2, b'1']), None);
        assert_eq!(decode(&[7, 0, 2, 0x20, 0]), None);
    }

    #[test]
    fn distinguishes_empty_battery_from_unknown_measurements() {
        for (level, charge, percent, charging) in [
            (0, 0, Some(0), Some(false)),
            (100, 3, Some(100), Some(false)),
            (255, 2, None, None),
        ] {
            assert_eq!(
                decode(&[0x25, 0, level, charge]),
                Some(Message::Battery {
                    kind: 0,
                    reading: BatteryReading {
                        component: Component::Headset,
                        percent,
                        charging
                    }
                })
            );
        }
    }
}
