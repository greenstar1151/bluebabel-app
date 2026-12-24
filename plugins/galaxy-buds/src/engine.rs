use crate::{
    model::{self, Model},
    wire::{self, Decoder},
};
use bluebabel_device_contract::{
    Availability, Battery, BatteryReading, Component, Effect, EndReason, Engine, Identity, Input,
    Noise, NoiseOption, NoiseTag, Placement, PlacementReading, PlacementState, RequestId,
    Restriction, Section, WriteLevel, WriteOutcome,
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

// One nibble of a placement byte. The left earbud is the high nibble.
const WORN: u8 = 1;
const REMOVED: u8 = 2;
const IN_CASE: u8 = 3;

// The charging flags of a status report.
const LEFT_CHARGING: u8 = 0x10;
const RIGHT_CHARGING: u8 = 0x04;
const CASE_CHARGING: u8 = 0x01;

const MODES: [(&str, &str, NoiseTag); 4] = [
    ("off", "Off", NoiseTag::Off),
    ("cancelling", "Noise cancelling", NoiseTag::Cancelling),
    ("ambient", "Ambient sound", NoiseTag::Ambient),
    ("adaptive", "Adaptive", NoiseTag::Adaptive),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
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

#[derive(Default)]
pub(crate) struct GalaxyBuds {
    /// The model the earbuds identified as. Until then the engine publishes only the
    /// readings that every model reports alike.
    model: Option<&'static Model>,
    firmware: Option<String>,
    decoder: Decoder,
    phase: Phase,
    observed_mode: Option<u8>,
    /// The modes listed for the model and those its reports have named, in the
    /// order of `MODES`.
    offered: [bool; MODES.len()],
    /// The last placement byte whose two nibbles were both recognized.
    placement: Option<[u8; 2]>,
    /// The setting that lets a single worn earbud use every mode.
    single_earbud_control: Option<bool>,
    published_placement: Vec<PlacementReading>,
    published_restrictions: Restrictions,
    /// Levels of the left earbud, the right earbud and the case. Zero is an absent component.
    levels: [u8; 3],
    /// Whether each earbud is charging, with the placement it had when a report said so.
    earbuds_charging: [Option<(bool, u8)>; 2],
    /// Whether the case is charging, taken from the short status report alone.
    case_charging: Option<bool>,
    pending: Option<PendingWrite>,
    orphaned_target: Option<u8>,
}

/// One entry for each mode, in the order of `MODES`.
type Restrictions = [Option<Restriction>; MODES.len()];

impl GalaxyBuds {
    /// Whether the engine changes modes on this model and reads more than the report fields
    /// that all models share.
    fn is_verified(&self) -> bool {
        self.model.is_some_and(|model| model.verified)
    }

    /// The modes the earbuds turn down as they are placed. With no earbud worn they
    /// switch to off and keep it. A single worn earbud keeps off and ambient sound, and
    /// takes the other modes only when the single earbud setting is on. Every other
    /// combination, including one with a state this engine does not know, is unrestricted.
    /// Other models follow rules of their own, so these apply to the verified model alone.
    fn restrictions(&self) -> Restrictions {
        let Some(states) = self.placement.filter(|_| self.is_verified()) else {
            return Restrictions::default();
        };
        match states.iter().filter(|state| **state == WORN).count() {
            0 => {
                let needs_worn = Some(Restriction::NeedsWorn);
                [None, needs_worn, needs_worn, needs_worn]
            }
            1 if self.single_earbud_control == Some(false) => {
                let needs_both = Some(Restriction::NeedsBothWorn);
                [None, needs_both, None, needs_both]
            }
            _ => Restrictions::default(),
        }
    }

    fn noise(&mut self, mode: u8) -> Effect {
        self.published_restrictions = self.restrictions();
        let write = if self.is_verified() {
            WriteLevel::Verified
        } else {
            WriteLevel::None
        };
        noise(mode, self.offered, write, self.published_restrictions)
    }

    /// Records and publishes a reported mode. An unknown model may use the byte for
    /// something else, so its reports state no mode.
    fn observe_mode(&mut self, mode: u8, effects: &mut Vec<Effect>) {
        if self.model.is_none() {
            return;
        }
        self.observed_mode = Some(mode);
        if let Some(offered) = self.offered.get_mut(usize::from(mode)) {
            *offered = true;
        }
        effects.push(self.noise(mode));
    }

    /// The battery section as the reports so far describe it. A report replaces only
    /// what it states, so the section keeps the rest from earlier reports.
    fn battery(&self) -> Effect {
        let [left, right] = self
            .earbuds_charging
            .map(|state| state.map(|(charging, _)| charging));
        let readings = [
            (Component::Left, left),
            (Component::Right, right),
            (Component::Case, self.case_charging),
        ]
        .into_iter()
        .zip(self.levels)
        .filter(|(_, level)| *level != 0)
        .map(|((component, charging), level)| BatteryReading {
            component,
            percent: (level <= 100).then_some(level),
            charging,
        })
        .collect();
        Effect::Publish(Section::Battery(Battery {
            availability: Availability::Available,
            readings,
        }))
    }

    /// Records the charging flags of a report. A report without them keeps the state of an
    /// earbud that is still where it was, because going into or out of the case starts or
    /// stops the charging.
    fn observe_charging(&mut self, flags: Option<u8>, placement: u8) {
        let earbuds = [
            (LEFT_CHARGING, placement >> 4),
            (RIGHT_CHARGING, placement & 0x0f),
        ];
        for (charging, (mask, state)) in self.earbuds_charging.iter_mut().zip(earbuds) {
            *charging = match flags {
                Some(flags) => Some((flags & mask != 0, state)),
                None => charging.filter(|(_, at)| *at == state),
            };
        }
    }

    /// Records what a report says about placement and the single earbud setting, and
    /// publishes the placement when it changed. A report that carries no mode calls
    /// `refresh_restrictions` afterwards.
    fn observe_placement(
        &mut self,
        placement: Option<u8>,
        single_earbud_control: Option<u8>,
        effects: &mut Vec<Effect>,
    ) {
        match single_earbud_control {
            Some(0) => self.single_earbud_control = Some(false),
            Some(1) => self.single_earbud_control = Some(true),
            _ => {}
        }
        let Some(byte) = placement else {
            return;
        };
        let states = [byte >> 4, byte & 0x0f];
        let readings: Vec<_> = [Component::Left, Component::Right]
            .into_iter()
            .zip(states)
            .filter_map(|(component, state)| {
                let state = match state {
                    WORN => PlacementState::Worn,
                    REMOVED => PlacementState::Removed,
                    IN_CASE => PlacementState::InCase,
                    _ => return None,
                };
                Some(PlacementReading { component, state })
            })
            .collect();
        self.placement = (readings.len() == states.len()).then_some(states);
        if readings != self.published_placement {
            self.published_placement.clone_from(&readings);
            effects.push(Effect::Publish(Section::Placement(Placement {
                availability: Availability::Available,
                readings,
            })));
        }
    }

    /// Publishes the noise section again when a report without a mode changed which
    /// options the earbuds accept.
    fn refresh_restrictions(&mut self, effects: &mut Vec<Effect>) {
        if let Some(mode) = self.observed_mode
            && self.restrictions() != self.published_restrictions
        {
            effects.push(self.noise(mode));
        }
    }

    /// Settles the model on the first report whose identifiers name one.
    fn observe_model(&mut self, earbuds: [u16; 2], effects: &mut Vec<Effect>) {
        if self.model.is_some() {
            return;
        }
        let Some(model) = model::identify(earbuds) else {
            return;
        };
        self.model = Some(model);
        for &mode in model.modes {
            self.offered[usize::from(mode)] = true;
        }
        effects.push(identity(model, None));
        // The other models answer with a packed build and Bluetooth addresses right behind it.
        if model.build_prefix.is_some() {
            effects.push(Effect::Send(wire::encode(DEBUG_ALL_DATA, &[])));
        }
    }

    fn mark_observed(&mut self, became_ready: &mut bool, effects: &mut Vec<Effect>) {
        if self.phase == Phase::Handshaking {
            self.phase = Phase::Ready;
            *became_ready = true;
            effects.push(Effect::Cancel(HANDSHAKE.into()));
        }
    }

    fn clear_orphan(&mut self, effects: &mut Vec<Effect>) {
        if self.orphaned_target.take().is_some() {
            effects.push(Effect::Cancel(ORPHAN_DRAIN.into()));
        }
    }

    fn handle_attributable_mode(&mut self, mode: u8, effects: &mut Vec<Effect>) {
        self.observe_mode(mode, effects);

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
        self.observe_mode(mode, effects);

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
                (STATUS, [_, left, right, _, _, placement, case, tail @ ..]) => {
                    self.mark_observed(&mut became_ready, &mut effects);
                    self.levels = [*left, *right, *case];
                    // A report that ends before the flags still gives the rest.
                    let flags = tail.first().copied();
                    self.observe_charging(flags, *placement);
                    if let Some(flags) = flags {
                        self.case_charging = Some(flags & CASE_CHARGING != 0);
                    }
                    effects.push(self.battery());
                    self.observe_placement(Some(*placement), None, &mut effects);
                    self.refresh_restrictions(&mut effects);
                }
                (
                    EXTENDED_STATUS,
                    [
                        _,
                        _,
                        left,
                        right,
                        _,
                        _,
                        placement,
                        case,
                        _,
                        _,
                        _,
                        _,
                        mode,
                        _,
                        tail @ ..,
                    ],
                ) => {
                    self.mark_observed(&mut became_ready, &mut effects);
                    if let [l0, l1, r0, r1, ..] = *tail {
                        let earbuds = [[l0, l1], [r0, r1]].map(u16::from_le_bytes);
                        self.observe_model(earbuds, &mut effects);
                    }
                    // This report sends zero for the case level at times when the short
                    // status goes on reporting one, so its zero says nothing about the case.
                    let case = if *case == 0 { self.levels[2] } else { *case };
                    self.levels = [*left, *right, case];
                    // Byte 43 of the report holds the charging flags of the short status and
                    // byte 28 the single earbud setting. Other models can place other
                    // fields there. The case flag is left to the short status: this
                    // report rarely sets it, so a clear flag does not mean that the case is
                    // not charging.
                    let later = |index: usize| tail.get(index).filter(|_| self.is_verified());
                    let (flags, setting) = (later(29).copied(), later(14).copied());
                    self.observe_charging(flags, *placement);
                    effects.push(self.battery());
                    self.observe_placement(Some(*placement), setting, &mut effects);
                    self.handle_status_mode(*mode, &mut effects);
                }
                (MODE_UPDATE, [mode, tail @ ..]) => {
                    self.mark_observed(&mut became_ready, &mut effects);
                    let setting = tail.get(2).filter(|_| self.is_verified()).copied();
                    let placement = tail.first().copied();
                    if let Some(placement) = placement {
                        self.observe_charging(None, placement);
                    }
                    self.observe_placement(placement, setting, &mut effects);
                    self.handle_attributable_mode(*mode, &mut effects);
                }
                (ACK, [MODE_SET, mode, ..]) => {
                    self.mark_observed(&mut became_ready, &mut effects);
                    self.handle_attributable_mode(*mode, &mut effects);
                }
                (DEBUG_ALL_DATA, payload) => {
                    if let Some(model) = self.model
                        && let Some(firmware) = parse_firmware(payload, model)
                        && self.firmware.as_deref() != Some(firmware)
                    {
                        self.firmware = Some(firmware.to_owned());
                        effects.push(identity(model, self.firmware.clone()));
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
        let target = mode_byte(option).filter(|_| self.is_verified());
        let Some(target) = target else {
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

fn identity(model: &Model, firmware: Option<String>) -> Effect {
    Effect::Publish(Section::Identity(Identity {
        model_name: Some(model.name.into()),
        firmware,
    }))
}

/// The build string of a debug report. A model that packs its build into three bytes has
/// Bluetooth addresses within these 20 bytes, so only text that starts with the model's
/// own build prefix is accepted.
fn parse_firmware<'a>(payload: &'a [u8], model: &Model) -> Option<&'a str> {
    let field = payload.get(2..22)?;
    let end = field
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(field.len());
    let build = std::str::from_utf8(&field[..end]).ok()?;
    let is_build = build.starts_with(model.build_prefix?)
        && build.bytes().all(|byte| byte.is_ascii_alphanumeric());
    is_build.then_some(build)
}

fn noise(
    mode: u8,
    offered: [bool; MODES.len()],
    write: WriteLevel,
    restrictions: Restrictions,
) -> Effect {
    let current = MODES.get(usize::from(mode)).map(|(id, _, _)| (*id).into());
    let options = MODES
        .into_iter()
        .zip(offered)
        .zip(restrictions)
        .filter(|((_, offered), _)| *offered)
        .map(|(((id, label, tag), _), restriction)| NoiseOption {
            id: id.into(),
            label: label.into(),
            write,
            tag: Some(tag),
            restriction,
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

    const BUDS4_PRO: u16 = 359;

    /// A noise publication from Buds4 Pro that restrict no mode.
    fn noise(mode: u8) -> Effect {
        restricted(mode, [None; 4])
    }

    fn restricted(mode: u8, restrictions: Restrictions) -> Effect {
        super::noise(mode, [true; 4], WriteLevel::Verified, restrictions)
    }

    /// A noise publication from a model the engine does not write to.
    fn read_only(mode: u8, modes: &[u8]) -> Effect {
        let offered = [0, 1, 2, 3].map(|mode| modes.contains(&mode));
        super::noise(mode, offered, WriteLevel::None, [None; 4])
    }

    fn identity(model_name: &str, firmware: Option<&str>) -> Effect {
        Effect::Publish(Section::Identity(Identity {
            model_name: Some(model_name.into()),
            firmware: firmware.map(Into::into),
        }))
    }

    const NEEDS_BOTH: Restrictions = [
        None,
        Some(Restriction::NeedsBothWorn),
        None,
        Some(Restriction::NeedsBothWorn),
    ];
    const NEEDS_WORN: Restrictions = [
        None,
        Some(Restriction::NeedsWorn),
        Some(Restriction::NeedsWorn),
        Some(Restriction::NeedsWorn),
    ];

    /// A battery publication of components with their level and charging state.
    fn battery(readings: &[(Component, u8, Option<bool>)]) -> Effect {
        let readings = readings
            .iter()
            .map(|&(component, percent, charging)| BatteryReading {
                component,
                percent: Some(percent),
                charging,
            })
            .collect();
        Effect::Publish(Section::Battery(Battery {
            availability: Availability::Available,
            readings,
        }))
    }

    fn placement(states: [PlacementState; 2]) -> Effect {
        let readings = [Component::Left, Component::Right]
            .into_iter()
            .zip(states)
            .map(|(component, state)| PlacementReading { component, state })
            .collect();
        Effect::Publish(Section::Placement(Placement {
            availability: Availability::Available,
            readings,
        }))
    }

    /// A short status report with both earbuds at 96% and the case at 71%.
    fn status(placement: u8) -> Vec<u8> {
        test_frame(STATUS, &[1, 96, 96, 1, 1, placement, 71, 0], 0)
    }

    /// The payload of an extended status report from Buds4 Pro, with every other field zero.
    fn extended_payload() -> [u8; 62] {
        extended_payload_from([BUDS4_PRO; 2])
    }

    fn extended_payload_from([left, right]: [u16; 2]) -> [u8; 62] {
        let mut payload = [0; 62];
        payload[14..16].copy_from_slice(&left.to_le_bytes());
        payload[16..18].copy_from_slice(&right.to_le_bytes());
        payload
    }

    fn extended_status(placement: u8, mode: u8, single_earbud_control: u8) -> Vec<u8> {
        let mut payload = extended_payload();
        (payload[2], payload[3]) = (96, 96);
        payload[6] = placement;
        payload[12] = mode;
        payload[28] = single_earbud_control;
        test_frame(EXTENDED_STATUS, &payload, 0)
    }

    /// A mode notification with the layout the earbuds send for a placement change.
    fn mode_update(mode: u8, placement: u8, single_earbud_control: u8) -> Vec<u8> {
        let payload = [
            mode,
            placement,
            1,
            single_earbud_control,
            9,
            9,
            2,
            2,
            2,
            2,
            2,
        ];
        test_frame(MODE_UPDATE, &payload, 0)
    }

    fn opened_with(report: &[u8]) -> Box<dyn Engine> {
        let mut engine = create_engine("family").unwrap();
        engine.step(Input::Opened);
        engine.step(Input::Received(report));
        Box::new(engine)
    }

    fn published(effects: &[Effect]) -> Vec<Effect> {
        effects
            .iter()
            .filter(|effect| {
                matches!(
                    effect,
                    Effect::Publish(Section::Placement(_) | Section::Noise(_))
                )
            })
            .cloned()
            .collect()
    }

    #[test]
    fn placement_is_published_when_a_report_changes_it() {
        use PlacementState::{InCase, Removed, Worn};

        let mut engine = create_engine("family").unwrap();
        engine.step(Input::Opened);
        let first = engine.step(Input::Received(&extended_status(0x11, 1, 0)));
        assert_eq!(published(&first), [placement([Worn, Worn]), noise(1)]);
        // A report that repeats the placement publishes only what it carries besides.
        let repeated = engine.step(Input::Received(&extended_status(0x11, 1, 0)));
        assert_eq!(published(&repeated), [noise(1)]);

        let steps = [
            (status(0x12), [Worn, Removed]),
            (status(0x32), [InCase, Removed]),
            (mode_update(0, 0x33, 0), [InCase, InCase]),
            (extended_status(0x21, 0, 0), [Removed, Worn]),
        ];
        for (report, expected) in steps {
            let effects = engine.step(Input::Received(&report));
            assert!(effects.contains(&placement(expected)), "{effects:?}");
        }

        // A state the engine does not know leaves that earbud without a reading.
        let partial = engine.step(Input::Received(&status(0x01)));
        let expected = Effect::Publish(Section::Placement(Placement {
            availability: Availability::Available,
            readings: vec![PlacementReading {
                component: Component::Right,
                state: Worn,
            }],
        }));
        assert!(partial.contains(&expected), "{partial:?}");
    }

    #[test]
    fn a_single_worn_earbud_keeps_only_off_and_ambient_unless_the_setting_allows_more() {
        use PlacementState::{Removed, Worn};

        // With the setting off, taking one earbud out restricts two modes.
        let mut engine = opened_with(&extended_status(0x11, 1, 0));
        assert_eq!(
            published(&engine.step(Input::Received(&status(0x12)))),
            [placement([Worn, Removed]), restricted(1, NEEDS_BOTH)]
        );
        // The earbuds then announce the mode they fell back to.
        assert_eq!(
            engine.step(Input::Received(&mode_update(2, 0x12, 0))),
            [restricted(2, NEEDS_BOTH)]
        );
        // Wearing both again lifts the restriction with the report that says so.
        assert_eq!(
            published(&engine.step(Input::Received(&status(0x11)))),
            [placement([Worn, Worn]), noise(2)]
        );

        // With the setting on, a single earbud restricts nothing.
        let mut engine = opened_with(&extended_status(0x11, 2, 1));
        assert_eq!(
            published(&engine.step(Input::Received(&status(0x12)))),
            [placement([Worn, Removed])]
        );
        // A mode notification carries the setting too, so a change to it takes effect.
        assert_eq!(
            engine.step(Input::Received(&mode_update(2, 0x12, 0))),
            [restricted(2, NEEDS_BOTH)]
        );
        assert_eq!(
            engine.step(Input::Received(&mode_update(2, 0x12, 1))),
            [noise(2)]
        );

        // Until a report states the setting, the engine claims no restriction.
        let mut short = extended_payload();
        (short[6], short[12]) = (0x11, 1);
        let mut engine = opened_with(&test_frame(EXTENDED_STATUS, &short[..18], 0));
        assert_eq!(
            published(&engine.step(Input::Received(&status(0x12)))),
            [placement([Worn, Removed])]
        );
    }

    #[test]
    fn only_off_stays_available_while_no_earbud_is_worn() {
        use PlacementState::{InCase, Removed, Worn};

        for setting in [0, 1] {
            let mut engine = opened_with(&extended_status(0x11, 1, setting));
            engine.step(Input::Received(&status(0x12)));
            assert_eq!(
                engine.step(Input::Received(&extended_status(0x22, 0, setting))),
                [
                    battery(&[
                        (Component::Left, 96, Some(false)),
                        (Component::Right, 96, Some(false)),
                        (Component::Case, 71, Some(false)),
                    ]),
                    placement([Removed, Removed]),
                    restricted(0, NEEDS_WORN),
                ]
            );
            assert_eq!(
                published(&engine.step(Input::Received(&status(0x32)))),
                [placement([InCase, Removed])]
            );
            assert_eq!(
                engine.step(Input::Received(&mode_update(0, 0x33, setting))),
                [placement([InCase, InCase]), restricted(0, NEEDS_WORN)]
            );
            assert_eq!(
                published(&engine.step(Input::Received(&status(0x11)))),
                [placement([Worn, Worn]), noise(0)]
            );
        }

        // An earbud in an unknown state says too little to restrict anything.
        let mut engine = opened_with(&extended_status(0x22, 0, 0));
        assert_eq!(
            published(&engine.step(Input::Received(&status(0x02)))).last(),
            Some(&noise(0))
        );
    }

    #[test]
    fn a_request_the_earbuds_turn_down_settles_on_the_mode_they_keep() {
        let mut engine = opened_with(&extended_status(0x12, 0, 0));
        assert_eq!(
            engine.step(Input::SetMode {
                request: 7,
                option: "adaptive",
                timeout_ms: 2_000,
            }),
            [Effect::Send(wire::encode(MODE_SET, &[3]))]
        );
        // The acknowledgement quotes the mode in effect where it would quote the target.
        assert_eq!(
            engine.step(Input::Received(&test_frame(ACK, &[MODE_SET, 0], 0))),
            [
                restricted(0, NEEDS_BOTH),
                Effect::Finish {
                    request: 7,
                    outcome: WriteOutcome::Different,
                },
            ]
        );
    }

    /// The effects of a whole extended status with every field set that differs by model.
    fn first_report(ids: [u16; 2], mode: u8) -> (Box<dyn Engine>, Vec<Effect>) {
        let mut payload = extended_payload_from(ids);
        (payload[2], payload[3], payload[6]) = (96, 42, 0x12);
        (payload[12], payload[43]) = (mode, LEFT_CHARGING);
        let mut engine = create_engine("family").unwrap();
        engine.step(Input::Opened);
        let effects = engine.step(Input::Received(&test_frame(EXTENDED_STATUS, &payload, 0)));
        (Box::new(engine), effects)
    }

    const UNKNOWN_CHARGING: [(Component, u8, Option<bool>); 2] =
        [(Component::Left, 96, None), (Component::Right, 42, None)];

    #[test]
    fn other_models_are_named_and_read_without_writes_or_buds4_pro_rules() {
        use PlacementState::{InCase, Removed, Worn};

        for (id, name, modes) in [
            (313, "Galaxy Buds2", &[0, 1, 2][..]),
            (321, "Galaxy Buds2", &[0, 1, 2]),
            (322, "Galaxy Buds Core", &[0, 1, 2]),
            (328, "Galaxy Buds2 Pro", &[0, 1, 2]),
            (330, "Galaxy Buds FE", &[0, 1, 2]),
            (334, "Galaxy Buds3", &[0, 1]),
            (340, "Galaxy Buds3 Pro", &[0, 1, 2]),
            (347, "Galaxy Buds3 FE", &[0, 1, 2]),
            (356, "Galaxy Buds4", &[0, 1, 2, 3]),
        ] {
            let (mut engine, mut effects) = first_report([id; 2], 1);
            // Only the models from Buds3 on answer the debug query with a build string.
            let query = Effect::Send(wire::encode(DEBUG_ALL_DATA, &[]));
            let asked = effects.iter().position(|effect| *effect == query);
            assert_eq!(asked.is_some(), id >= 333, "{name}");
            if let Some(index) = asked {
                effects.remove(index);
            }
            assert_eq!(
                effects,
                [
                    Effect::Cancel(HANDSHAKE.into()),
                    identity(name, None),
                    battery(&UNKNOWN_CHARGING),
                    placement([Worn, Removed]),
                    read_only(1, modes),
                    Effect::Ready,
                ]
            );
            assert_eq!(
                engine.step(Input::SetMode {
                    request: 1,
                    option: "off",
                    timeout_ms: 2_000,
                }),
                [Effect::Finish {
                    request: 1,
                    outcome: WriteOutcome::Unavailable,
                }]
            );

            // The mode notification carries the mode and the placement, and its other bytes
            // differ by model. The short status supplies the charging state.
            assert_eq!(
                engine.step(Input::Received(&mode_update(0, 0x33, 1))),
                [placement([InCase, InCase]), read_only(0, modes)]
            );
            assert_eq!(
                engine.step(Input::Received(&status(0x33))),
                [battery(&[
                    (Component::Left, 96, Some(false)),
                    (Component::Right, 96, Some(false)),
                    (Component::Case, 71, Some(false)),
                ])]
            );
        }
    }

    #[test]
    fn a_reported_mode_joins_the_modes_the_model_is_known_to_have() {
        let (mut engine, effects) = first_report([333; 2], 2);
        assert_eq!(published(&effects).last(), Some(&read_only(2, &[0, 1, 2])));
        assert_eq!(
            published(&engine.step(Input::Received(&mode_update(0, 0x12, 0)))),
            [read_only(0, &[0, 1, 2])]
        );
        // A value without a meaning leaves the current mode unknown and adds nothing.
        assert_eq!(
            published(&engine.step(Input::Received(&mode_update(4, 0x12, 0)))),
            [read_only(4, &[0, 1, 2])]
        );
    }

    #[test]
    fn earbuds_that_name_no_known_model_state_only_battery_and_placement() {
        for ids in [
            [0; 2],
            [362; 2],
            [364; 2],
            [359, 340],
            [313, 0],
            [0x6701; 2],
        ] {
            let (mut engine, effects) = first_report(ids, 1);
            assert_eq!(
                effects,
                [
                    Effect::Cancel(HANDSHAKE.into()),
                    battery(&UNKNOWN_CHARGING),
                    placement([PlacementState::Worn, PlacementState::Removed]),
                    Effect::Ready,
                ],
                "{ids:?}"
            );
            for frame in [
                test_frame(MODE_UPDATE, &[1], 0),
                test_frame(ACK, &[MODE_SET, 1], 0),
                test_frame(DEBUG_ALL_DATA, &debug_reply(b"R640XXU0AZD2"), 0),
            ] {
                assert_eq!(engine.step(Input::Received(&frame)), []);
            }
        }
    }

    #[test]
    fn the_model_settles_on_the_first_report_that_names_one() {
        let mut engine = opened_with(&status(0x12));
        assert_eq!(
            engine.step(Input::Received(&extended_status(0x12, 0, 0))),
            [
                identity("Galaxy Buds4 Pro", None),
                Effect::Send(wire::encode(DEBUG_ALL_DATA, &[])),
                battery(&[
                    (Component::Left, 96, Some(false)),
                    (Component::Right, 96, Some(false)),
                    (Component::Case, 71, Some(false)),
                ]),
                restricted(0, NEEDS_BOTH),
            ]
        );
        // A later report that names another model or none changes nothing about it.
        for ids in [[313; 2], [0; 2]] {
            let mut payload = extended_payload_from(ids);
            (payload[6], payload[12]) = (0x12, 2);
            assert_eq!(
                published(&engine.step(Input::Received(&test_frame(EXTENDED_STATUS, &payload, 0)))),
                [restricted(2, NEEDS_BOTH)]
            );
        }
    }

    /// A debug reply with a build field, followed by the bytes of an address.
    fn debug_reply(build: &[u8]) -> Vec<u8> {
        let mut payload = vec![0; 2];
        payload.extend_from_slice(build);
        payload.resize(22, 0);
        payload.extend_from_slice(b"\x01ABCDEFGHIJKL");
        payload
    }

    #[test]
    fn only_a_build_string_of_the_model_becomes_the_firmware() {
        for (id, build, expected) in [
            (340, &b"R630XXU0AZL1"[..], Some("R630XXU0AZL1")),
            (340, b"R640XXU0AZD2", None),
            (340, b"R630 XU0AZL1", None),
            (340, b"\x01\xa5\x01\x07ABCDEFGHIJKL", None),
            // A packed build whose bytes and the address behind them are valid text.
            (313, b"\x01A1\x07ABCDEFGHIJKL", None),
            (313, b"R177XXU0AYF1", None),
        ] {
            let (mut engine, _) = first_report([id; 2], 1);
            let reply = test_frame(DEBUG_ALL_DATA, &debug_reply(build), 0);
            let expected: Vec<_> = expected
                .map(|build| identity("Galaxy Buds3 Pro", Some(build)))
                .into_iter()
                .collect();
            assert_eq!(engine.step(Input::Received(&reply)), expected);
        }
    }

    #[test]
    fn opens_passively_and_waits_for_valid_device_observations() {
        assert!(create_engine("other").is_none());
        let mut engine = create_engine("family").unwrap();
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
            (STATUS, 6),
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
                Effect::Publish(Section::Battery(expected_battery.clone())),
                placement([PlacementState::InCase, PlacementState::InCase]),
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
        let mut silent = create_engine("family").unwrap();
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

        let mut noisy = create_engine("family").unwrap();
        noisy.step(Input::Opened);
        assert!(
            noisy
                .step(Input::Received(&test_frame(STATUS, &[0; 6], 0)))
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
        let mut engine = create_engine("family").unwrap();
        assert_eq!(
            engine.step(Input::Opened),
            [Effect::Arm {
                key: HANDSHAKE.into(),
                delay_ms: HANDSHAKE_MS,
            }]
        );
        assert_eq!(
            engine.step(Input::Received(&extended_status(0x11, 1, 0))),
            [
                Effect::Cancel(HANDSHAKE.into()),
                identity("Galaxy Buds4 Pro", None),
                Effect::Send(wire::encode(DEBUG_ALL_DATA, &[])),
                battery(&[
                    (Component::Left, 96, Some(false)),
                    (Component::Right, 96, Some(false)),
                ]),
                placement([PlacementState::Worn, PlacementState::Worn]),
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
    fn an_extended_status_replaces_what_it_states_and_keeps_the_rest() {
        use Component::{Case, Left, Right};

        let mut engine = create_engine("family").unwrap();
        engine.step(Input::Opened);
        let short = test_frame(STATUS, &[1, 50, 62, 1, 1, 0, 80, 0x15], 0);
        let effects = engine.step(Input::Received(&short));
        assert!(effects.contains(&battery(&[
            (Left, 50, Some(true)),
            (Right, 62, Some(true)),
            (Case, 80, Some(true)),
        ])));

        // The report states the earbud levels and flags. Its case level is zero and its
        // flags leave out the case, so the case keeps what the short status stated.
        let mut extended = extended_payload();
        extended[2] = 0xff;
        extended[3] = 42;
        extended[12] = 3;
        extended[43] = 0x10;
        let frame = test_frame(EXTENDED_STATUS, &extended, 0xc400);
        let effects = engine.step(Input::Received(&frame));
        assert_eq!(
            effects,
            [
                identity("Galaxy Buds4 Pro", None),
                Effect::Send(wire::encode(DEBUG_ALL_DATA, &[])),
                Effect::Publish(Section::Battery(Battery {
                    availability: Availability::Available,
                    readings: vec![
                        BatteryReading {
                            component: Left,
                            percent: None,
                            charging: Some(true)
                        },
                        BatteryReading {
                            component: Right,
                            percent: Some(42),
                            charging: Some(false)
                        },
                        BatteryReading {
                            component: Case,
                            percent: Some(80),
                            charging: Some(true)
                        },
                    ],
                })),
                noise(3),
            ]
        );

        // A report cut short of the flags keeps the earbud flags as well.
        extended[2] = 70;
        let frame = test_frame(EXTENDED_STATUS, &extended[..14], 0);
        let effects = engine.step(Input::Received(&frame));
        assert_eq!(
            effects[0],
            battery(&[
                (Left, 70, Some(true)),
                (Right, 42, Some(false)),
                (Case, 80, Some(true)),
            ])
        );

        // A zero earbud level removes that earbud. The case level stays known.
        extended[2] = 0;
        extended[3] = 0;
        let frame = test_frame(EXTENDED_STATUS, &extended[..14], 0);
        let effects = engine.step(Input::Received(&frame));
        assert_eq!(effects[0], battery(&[(Case, 80, Some(true))]));

        // A case level in an extended status replaces the kept one.
        extended[7] = 64;
        let frame = test_frame(EXTENDED_STATUS, &extended[..14], 0);
        let effects = engine.step(Input::Received(&frame));
        assert_eq!(effects[0], battery(&[(Case, 64, Some(true))]));
    }

    #[test]
    fn charging_is_unknown_until_a_report_states_it() {
        use Component::{Case, Left, Right};

        let mut engine = create_engine("family").unwrap();
        engine.step(Input::Opened);

        // An extended status cut short of the flags states no charging.
        let mut extended = extended_payload();
        (extended[2], extended[3], extended[7]) = (96, 96, 71);
        let frame = test_frame(EXTENDED_STATUS, &extended[..18], 0);
        let effects = engine.step(Input::Received(&frame));
        assert!(effects.contains(&battery(&[
            (Left, 96, None),
            (Right, 96, None),
            (Case, 71, None),
        ])));

        // A whole one states it for the earbuds and not for the case.
        extended[43] = 0x04;
        let frame = test_frame(EXTENDED_STATUS, &extended, 0);
        let effects = engine.step(Input::Received(&frame));
        assert_eq!(
            effects[0],
            battery(&[
                (Left, 96, Some(false)),
                (Right, 96, Some(true)),
                (Case, 71, None),
            ])
        );

        // A mode notification carries nothing about the batteries.
        let effects = engine.step(Input::Received(&mode_update(0, 0x23, 0)));
        assert!(
            effects
                .iter()
                .all(|effect| !matches!(effect, Effect::Publish(Section::Battery(_))))
        );

        // A short status states the case as well.
        let short = test_frame(STATUS, &[1, 96, 96, 1, 1, 0x23, 71, 0x05], 0);
        let effects = engine.step(Input::Received(&short));
        assert_eq!(
            effects[0],
            battery(&[
                (Left, 96, Some(false)),
                (Right, 96, Some(true)),
                (Case, 71, Some(true)),
            ])
        );
    }

    #[test]
    fn a_report_without_charging_flags_keeps_them_only_for_an_earbud_that_stayed_put() {
        let charging = |engine: &mut Box<dyn Engine>, frame: &[u8]| {
            let effects = engine.step(Input::Received(frame));
            effects.into_iter().find_map(|effect| match effect {
                Effect::Publish(Section::Battery(battery)) => Some(
                    battery
                        .readings
                        .iter()
                        .map(|r| r.charging)
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
        };
        // Byte 43 is read for the verified model alone.
        let extended = |placement| {
            let mut payload = extended_payload_from([340, 341]);
            (payload[2], payload[3], payload[6], payload[7]) = (90, 90, placement, 70);
            payload[43] = 0x14;
            test_frame(EXTENDED_STATUS, &payload, 0)
        };
        let short = test_frame(STATUS, &[1, 90, 90, 1, 1, 0x33, 70, 0x15], 0);
        let (yes, unknown) = (Some(true), None);

        let mut engine = opened_with(&extended(0x33));
        assert_eq!(charging(&mut engine, &short), Some(vec![yes; 3]));
        assert_eq!(charging(&mut engine, &extended(0x33)), Some(vec![yes; 3]));
        let left_out = charging(&mut engine, &extended(0x13));
        assert_eq!(left_out, Some(vec![unknown, yes, yes]));
        // Back in the case, the earbud charges or it does not.
        let left_back = charging(&mut engine, &extended(0x33));
        assert_eq!(left_back, Some(vec![unknown, yes, yes]));

        // A move that a mode notification reports counts as well.
        charging(&mut engine, &short);
        charging(&mut engine, &mode_update(1, 0x31, 0));
        let right_back = charging(&mut engine, &extended(0x33));
        assert_eq!(right_back, Some(vec![yes, unknown, yes]));
    }

    #[test]
    fn a_short_status_without_charging_flags_still_states_the_rest() {
        let mut engine = create_engine("family").unwrap();
        engine.step(Input::Opened);
        let report = test_frame(STATUS, &[1, 96, 42, 1, 1, 0x13, 71], 0);
        assert_eq!(
            engine.step(Input::Received(&report)),
            [
                Effect::Cancel(HANDSHAKE.into()),
                battery(&[
                    (Component::Left, 96, None),
                    (Component::Right, 42, None),
                    (Component::Case, 71, None),
                ]),
                placement([PlacementState::Worn, PlacementState::InCase]),
                Effect::Ready,
            ]
        );
    }

    #[test]
    fn decodes_firmware_from_debug_all_data() {
        let mut engine = opened_with(&extended_status(0x11, 1, 0));

        let mut debug = [0u8; 24];
        debug[2..14].copy_from_slice(b"R640XXU0AZD2");
        assert_eq!(
            engine.step(Input::Received(&test_frame(DEBUG_ALL_DATA, &debug, 0))),
            [identity("Galaxy Buds4 Pro", Some("R640XXU0AZD2"))]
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
        let mut engine = create_engine("family").unwrap();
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

        let init = engine.step(Input::Received(&extended_status(0x11, 0, 0)));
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
        let mut engine = create_engine("family").unwrap();
        engine.step(Input::Opened);

        let extended = extended_status(0x11, 0, 0);
        engine.step(Input::Received(&extended));

        assert_eq!(
            engine.step(Input::SetMode {
                request: 1,
                option: "ambient",
                timeout_ms: 2000,
            }),
            [Effect::Send(wire::encode(MODE_SET, &[2]))]
        );

        // A stale 0x61 still showing Off publishes without finishing as Different.
        let stale_effects = engine.step(Input::Received(&extended));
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
        let mut engine = opened_with(&extended_status(0x11, 0, 0));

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
