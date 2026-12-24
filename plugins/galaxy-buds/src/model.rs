//! The models whose noise mode the engine can read, and what it relies on for each.
//!
//! The identifiers 363 to 365 belong to a model that sends the same reports and has no
//! noise control, so they are left out and the model stays unknown.

use std::ops::RangeInclusive;

#[derive(Debug)]
pub(crate) struct Model {
    /// The identifiers of the model in an extended status report, one for each color.
    ids: RangeInclusive<u16>,
    pub(crate) name: &'static str,
    /// The noise modes of the model, as report values.
    pub(crate) modes: &'static [u8],
    /// The start of the build string in a debug report. `None` for a model that packs its
    /// build into three bytes, with Bluetooth addresses right behind them.
    pub(crate) build_prefix: Option<&'static str>,
    /// Whether the engine has full control of the model: how it answers a mode change,
    /// which modes it turns down as it is placed, and what the later bytes of its reports
    /// hold. Any other model is only read.
    pub(crate) verified: bool,
}

const OFF_CANCELLING: &[u8] = &[0, 1];
const OFF_CANCELLING_AMBIENT: &[u8] = &[0, 1, 2];
const ALL_MODES: &[u8] = &[0, 1, 2, 3];

static MODELS: [Model; 9] = [
    model(313..=321, "Galaxy Buds2", OFF_CANCELLING_AMBIENT, None),
    model(322..=323, "Galaxy Buds Core", OFF_CANCELLING_AMBIENT, None),
    model(325..=328, "Galaxy Buds2 Pro", OFF_CANCELLING_AMBIENT, None),
    model(330..=331, "Galaxy Buds FE", OFF_CANCELLING_AMBIENT, None),
    model(333..=334, "Galaxy Buds3", OFF_CANCELLING, Some("R530")),
    model(
        340..=341,
        "Galaxy Buds3 Pro",
        OFF_CANCELLING_AMBIENT,
        Some("R630"),
    ),
    model(
        347..=348,
        "Galaxy Buds3 FE",
        OFF_CANCELLING_AMBIENT,
        Some("R420"),
    ),
    model(355..=356, "Galaxy Buds4", ALL_MODES, Some("R540")),
    Model {
        verified: true,
        ..model(359..=361, "Galaxy Buds4 Pro", ALL_MODES, Some("R640"))
    },
];

const fn model(
    ids: RangeInclusive<u16>,
    name: &'static str,
    modes: &'static [u8],
    build_prefix: Option<&'static str>,
) -> Model {
    Model {
        ids,
        name,
        modes,
        build_prefix,
        verified: false,
    }
}

/// The model both earbuds identify as. Earbuds that disagree, or an identifier missing
/// from the list, leave the model unknown.
pub(crate) fn identify(earbuds: [u16; 2]) -> Option<&'static Model> {
    MODELS
        .iter()
        .find(|model| earbuds.iter().all(|id| model.ids.contains(id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_identifier_names_its_model() {
        let models = [
            (313..=321, "Galaxy Buds2"),
            (322..=323, "Galaxy Buds Core"),
            (325..=328, "Galaxy Buds2 Pro"),
            (330..=331, "Galaxy Buds FE"),
            (333..=334, "Galaxy Buds3"),
            (340..=341, "Galaxy Buds3 Pro"),
            (347..=348, "Galaxy Buds3 FE"),
            (355..=356, "Galaxy Buds4"),
            (359..=361, "Galaxy Buds4 Pro"),
        ];
        for id in 0..=u16::MAX {
            let expected = models.iter().find(|(ids, _)| ids.contains(&id));
            let model = identify([id; 2]);
            assert_eq!(
                model.map(|model| model.name),
                expected.map(|(_, name)| *name)
            );
            let verified = model.is_some_and(|model| model.verified);
            assert_eq!(verified, (359..=361).contains(&id), "{id}");
        }
    }
}
