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

    fn reported(on: u8, selector: u8) -> Self {
        // A report of the off state can still carry either selector.
        match (on, selector) {
            (0, _) => Self::Off,
            (_, 0) => Self::Cancelling,
            _ => Self::Ambient,
        }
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

/// The settings of a settled noise report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoiseSettings {
    /// Type 0x17: the settled state, on, selector, voice and level. A mode change writes the
    /// whole block back with the type in front.
    Dual([u8; 5]),
    /// Type 0x19, written back the same way. Two adaptive fields follow those of 0x17.
    Adaptive([u8; 7]),
    /// A type the engine reads and does not write.
    ReadOnly { mode: Mode, modes: &'static [Mode] },
}

impl NoiseSettings {
    pub(crate) fn mode(self) -> Mode {
        match self {
            Self::Dual([_, on, selector, ..]) | Self::Adaptive([_, on, selector, ..]) => {
                Mode::reported(on, selector)
            }
            Self::ReadOnly { mode, .. } => mode,
        }
    }

    fn modes(self) -> &'static [Mode] {
        match self {
            Self::Dual(_) | Self::Adaptive(_) => &Mode::ALL,
            Self::ReadOnly { modes, .. } => modes,
        }
    }

    /// The type a mode change is written with, for a layout the engine can write.
    pub(crate) fn written_kind(self) -> Option<u8> {
        match self {
            Self::Dual(_) => Some(0x17),
            Self::Adaptive(_) => Some(0x19),
            Self::ReadOnly { .. } => None,
        }
    }

    pub(crate) fn set_payload(self, mode: Mode) -> Option<Vec<u8>> {
        let mut payload = vec![0x68, self.written_kind()?];
        match &self {
            Self::Dual(block) => payload.extend(block),
            Self::Adaptive(block) => payload.extend(block),
            Self::ReadOnly { .. } => return None,
        }
        payload[3] = u8::from(mode != Mode::Off);
        // The off setting retains the NC/ambient selector used when the effect is enabled.
        if mode != Mode::Off {
            payload[4] = u8::from(mode == Mode::Ambient);
        }
        Some(payload)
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
            options: settings
                .modes()
                .iter()
                .map(|mode| mode.option(writable, removed))
                .collect(),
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
        readings: Vec<BatteryReading>,
    },
    /// `settings` is `None` for a report from a transition or with an unknown layout.
    Noise {
        kind: u8,
        reply: bool,
        settings: Option<NoiseSettings>,
    },
    /// The wear state on table 2. `None` is a state other than worn or removed.
    Wear(Option<PlacementState>),
    /// Whether head gesture training is available, on table 1. A WH-1000XM6 pushes it as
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
        // The types that end in one more byte for each component state the level a firmware
        // update needs there.
        [0x23 | 0x25, kind @ (0x00 | 0x02), level, charge]
        | [0x23 | 0x25, kind @ (0x08 | 0x0a), level, charge, _] => {
            let component = match kind {
                0x00 | 0x08 => Component::Headset,
                _ => Component::Case,
            };
            let readings = battery_reading(component, level, charge);
            Some(Message::Battery {
                kind,
                readings: readings.into_iter().collect(),
            })
        }
        [
            0x23 | 0x25,
            kind @ 0x01,
            left,
            left_charge,
            right,
            right_charge,
        ]
        | [
            0x23 | 0x25,
            kind @ 0x09,
            left,
            left_charge,
            right,
            right_charge,
            _,
            _,
        ] => {
            let left = battery_reading(Component::Left, left, left_charge);
            let right = battery_reading(Component::Right, right, right_charge);
            Some(Message::Battery {
                kind,
                readings: left.into_iter().chain(right).collect(),
            })
        }
        [
            opcode @ (0x67 | 0x69),
            kind @ (0x15 | 0x17 | 0x19 | 0x22),
            ref tail @ ..,
        ] => Some(Message::Noise {
            kind,
            reply: opcode == 0x67,
            settings: noise_settings(kind, tail),
        }),
        [0xf3 | 0xf5, 0x00, state] => Some(Message::Wear(match state {
            0 => Some(PlacementState::Worn),
            4 => Some(PlacementState::Removed),
            _ => None,
        })),
        [0xf5, 0x10, _, _] => Some(Message::GestureTraining),
        _ => None,
    }
}

/// Level 0 on an earbud or the case is taken to mean that it is not connected and gives no
/// reading, unless it is charging. A headset at level 0 is still connected.
fn battery_reading(component: Component, level: u8, charge: u8) -> Option<BatteryReading> {
    let charging = match charge {
        0 | 3 => Some(false), // Not charging or charge complete.
        1 => Some(true),
        _ => None,
    };
    if level == 0 && component != Component::Headset && charging != Some(true) {
        return None;
    }
    Some(BatteryReading {
        component,
        percent: (level <= 100).then_some(level),
        charging,
    })
}

/// The settings in a noise report, from the byte that states whether they have settled.
fn noise_settings(kind: u8, report: &[u8]) -> Option<NoiseSettings> {
    let (mode, modes) = match (kind, report) {
        (
            0x19,
            &[
                1,
                on @ 0..=1,
                selector @ 0..=1,
                voice @ 0..=1,
                level @ 0..=20,
                adaptive,
                sensitivity,
            ],
        ) => {
            return Some(NoiseSettings::Adaptive([
                1,
                on,
                selector,
                voice,
                level,
                adaptive,
                sensitivity,
            ]));
        }
        (
            0x17,
            &[
                1,
                on @ 0..=1,
                selector @ 0..=1,
                voice @ 0..=1,
                level @ 0..=20,
            ],
        ) => {
            return Some(NoiseSettings::Dual([1, on, selector, voice, level]));
        }
        // Between the selector and the voice setting, this type states the kind of noise
        // cancelling, which keeps its value in every mode.
        (0x15, &[1, on @ 0..=1, selector @ 0..=1, 0..=5, 0..=1, 0..=20]) => {
            (Mode::reported(on, selector), &Mode::ALL[..])
        }
        // This type belongs to models with ambient sound alone.
        (0x22, &[1, on @ 0..=1, 0..=1, 0..=20]) => {
            (Mode::reported(on, 1), &[Mode::Off, Mode::Ambient][..])
        }
        _ => return None,
    };
    Some(NoiseSettings::ReadOnly { mode, modes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_writes_preserve_neighboring_settings() {
        let Some(Message::Noise {
            settings: Some(settings),
            ..
        }) = decode(&[0x67, 0x19, 1, 1, 1, 1, 17, 0xac, 0x84])
        else {
            panic!("expected final noise report")
        };
        assert_eq!(settings.mode(), Mode::Ambient);
        assert_eq!(
            settings.set_payload(Mode::Off),
            Some(vec![0x68, 0x19, 1, 0, 1, 1, 17, 0xac, 0x84])
        );
        assert_eq!(
            settings.set_payload(Mode::Cancelling),
            Some(vec![0x68, 0x19, 1, 1, 0, 1, 17, 0xac, 0x84])
        );
        assert_eq!(
            decode(&[0x69, 0x19, 0, 1, 1, 0, 14, 1, 2]),
            Some(Message::Noise {
                kind: 0x19,
                reply: false,
                settings: None
            })
        );
        assert_eq!(
            decode(&[0x67, 0x19, 1, 1, 7, 0, 14, 1, 2]),
            Some(Message::Noise {
                kind: 0x19,
                reply: true,
                settings: None
            })
        );
        assert_eq!(
            decode(&[0x67, 0x19, 1, 1, 1, 0, 14]),
            Some(Message::Noise {
                kind: 0x19,
                reply: true,
                settings: None
            })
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
                    readings: vec![BatteryReading {
                        component: Component::Headset,
                        percent,
                        charging
                    }]
                })
            );
        }
    }
}
