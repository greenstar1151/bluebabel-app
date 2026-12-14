use bluebabel_device_contract::{Effect, Input};

use super::*;

const EXAMPLE: &str = include_str!("../../spec/0.2/examples/plugin.toml");
const SERVICE: Uuid = Uuid::from_u128(0x3dc1_457e_80ba_4383_a3ae_7ec2_ac86_46ed);
const STUDIO_PNP: Pnp = Pnp {
    source: PnpSource::Usb,
    vendor: 0x1234,
    product: 1,
};
const GENERIC: &str = r#"
format = "0.2"
id = "generic-audio"
version = "1.0.0"

[[model]]
id = "family"
service_uuid = "3dc1457e-80ba-4383-a3ae-7ec2ac8646ed"
"#;
const RIVAL_STUDIO: &str = r#"
format = "0.2"
id = "rival-audio"
version = "9.0.0"

[[model]]
id = "studio"
service_uuid = "3dc1457e-80ba-4383-a3ae-7ec2ac8646ed"
pnp = { source = "usb", vendor = 0x1234, product = 1 }
"#;
const UNSUPPORTED: &str = r#"
format = "0.1"
id = "example-audio"
version = "9.0.0"

[[model]]
id = "family"
service_uuid = "3dc1457e-80ba-4383-a3ae-7ec2ac8646ed"
"#;
const BASE_UUID_WITH_VENDOR_ONLY: &str = r#"
format = "0.2"
id = "serial-audio"
version = "1.0.0"

[[model]]
id = "serial"
service_uuid = "00001101-0000-1000-8000-00805f9b34fb"
pnp = { source = "usb", vendor = 0x1234 }
"#;

fn selection_only(manifest: &'static str) -> Registration {
    Registration {
        manifest,
        create_engine: |_| panic!("selection must leave the engine unstarted"),
    }
}

fn device(pnp: Option<Pnp>) -> DiscoveredDevice {
    DiscoveredDevice {
        services: vec![SERVICE],
        pnp,
    }
}

#[test]
fn specific_profile_outranks_service_only_matches() {
    let registry = Registry::new(&[selection_only(EXAMPLE), selection_only(GENERIC)]);
    let device = toml::from_str(
        r#"
services = ["3DC1457E-80BA-4383-A3AE-7EC2AC8646ED"]
pnp = { source = "usb", vendor = 0x1234, product = 1 }
"#,
    )
    .unwrap();
    let Selection::Matched(profile) = registry.select(&device) else {
        panic!("expected a match for the specific profile");
    };
    assert_eq!(profile.plugin_id(), "example-audio");
    assert_eq!(profile.model_id(), "studio");
    assert_eq!(profile.service_uuid(), SERVICE);
}

fn selected_model<'a>(selection: Selection<'a>) -> Option<&'a str> {
    match selection {
        Selection::Matched(profile) => Some(profile.model_id()),
        _ => None,
    }
}

#[test]
fn a_profile_matches_only_when_all_of_its_predicates_do() {
    let registry = Registry::new(&[selection_only(EXAMPLE)]);
    // PnP fact, selection from a completed query, selection from retained records.
    let cases = [
        (Some(STUDIO_PNP), Some("studio"), Some("studio")),
        (
            Some(Pnp {
                product: 2,
                ..STUDIO_PNP
            }),
            Some("series"),
            Some("series"),
        ),
        (
            Some(Pnp {
                source: PnpSource::Bluetooth,
                ..STUDIO_PNP
            }),
            Some("family"),
            None,
        ),
        (
            Some(Pnp {
                vendor: 0x5678,
                ..STUDIO_PNP
            }),
            Some("family"),
            None,
        ),
        (None, Some("family"), None),
    ];
    for (pnp, fresh, retained) in cases {
        assert_eq!(selected_model(registry.select(&device(pnp))), fresh);
        assert_eq!(
            selected_model(registry.select_retained(&device(pnp))),
            retained
        );
    }
    let missing_service = DiscoveredDevice {
        services: vec![],
        pnp: Some(STUDIO_PNP),
    };
    assert!(matches!(
        registry.select(&missing_service),
        Selection::NoMatch
    ));
    assert!(matches!(
        registry.select_retained(&missing_service),
        Selection::NoMatch
    ));
}

#[test]
fn retained_selection_requires_a_unique_profile_with_a_pnp_predicate() {
    let device = device(Some(STUDIO_PNP));
    let registry = Registry::new(&[GENERIC, EXAMPLE].map(selection_only));
    let Selection::Matched(profile) = registry.select_retained(&device) else {
        panic!("expected an exact match for the retained record");
    };
    assert_eq!(profile.model_id(), "studio");
    assert_eq!(profile.service_uuid(), SERVICE);

    let registry = Registry::new(&[EXAMPLE, RIVAL_STUDIO].map(selection_only));
    assert!(matches!(
        registry.select_retained(&device),
        Selection::Ambiguous
    ));

    let registry = Registry::new(&[selection_only(GENERIC)]);
    assert!(matches!(
        registry.select_retained(&device),
        Selection::NoMatch
    ));
}

#[test]
fn ties_at_the_highest_rank_are_ambiguous_regardless_of_order() {
    for manifests in [[EXAMPLE, GENERIC], [GENERIC, EXAMPLE]] {
        let registry = Registry::new(&manifests.map(selection_only));
        assert!(matches!(
            registry.select(&device(None)),
            Selection::Ambiguous
        ));
    }
    for manifests in [[EXAMPLE, RIVAL_STUDIO], [RIVAL_STUDIO, EXAMPLE]] {
        let registry = Registry::new(&manifests.map(selection_only));
        assert!(matches!(
            registry.select(&device(Some(STUDIO_PNP))),
            Selection::Ambiguous
        ));
    }
}

#[test]
fn duplicate_valid_ids_are_excluded_without_affecting_other_plugins() {
    let registry = Registry::new(&[EXAMPLE, EXAMPLE, GENERIC, EXAMPLE].map(selection_only));
    assert_eq!(registry.diagnostics().len(), 1);
    assert!(registry.diagnostics()[0].contains("Duplicate plugin ID \"example-audio\""));
    assert!(matches!(
        registry.select(&device(Some(STUDIO_PNP))),
        Selection::Matched(MatchedPlugin {
            plugin_id: "generic-audio",
            ..
        })
    ));
}

#[test]
fn unsupported_manifest_does_not_register_or_disqualify_valid_ids() {
    let registry = Registry::new(&[selection_only(UNSUPPORTED)]);
    assert!(matches!(registry.select(&device(None)), Selection::NoMatch));
    let registry = Registry::new(&[selection_only(UNSUPPORTED), selection_only(EXAMPLE)]);
    assert!(matches!(
        registry.select(&device(None)),
        Selection::Matched(MatchedPlugin {
            plugin_id: "example-audio",
            ..
        })
    ));
}

#[test]
fn diagnostics_identify_invalid_registrations_without_excluding_valid_siblings() {
    let registry = Registry::new(&[
        selection_only("format = ]"),
        selection_only("format = '2.0'\nnew_field = true"),
        selection_only("format = '0.2'\nid = 'example-audio'\nversion = '1.0.0'\nmodel = []"),
        selection_only(EXAMPLE),
    ]);
    let messages = registry.diagnostics();
    assert_eq!(messages.len(), 3);
    assert!(messages[0].contains("registration #1"));
    assert!(messages[1].contains("unsupported manifest format \"2.0\""));
    assert!(messages[2].contains("plugin \"example-audio\": expected at least one model"));
    assert!(matches!(
        registry.select(&device(None)),
        Selection::Matched(_)
    ));
}

#[test]
fn malformed_manifests_fail_validation() {
    let cases = [
        EXAMPLE.replace(r#"format = "0.2""#, "format = 0.2"),
        EXAMPLE.replace("format =", "unknown = true\nformat ="),
        EXAMPLE.replace("source = \"usb\"", "source = \"other\""),
        EXAMPLE.replace(", product = 0x0001", ""),
        EXAMPLE.replace("vendor = 0x1234", "vendor = -1"),
        EXAMPLE.replace("example-audio", "example--audio"),
        EXAMPLE.replace("example-audio", &"a".repeat(65)),
        EXAMPLE.replace("studio", "Studio"),
        EXAMPLE.replace("studio", "family"),
        EXAMPLE.replace("1.2.0", "1.2.0-a.01"),
        EXAMPLE.replace("1.2.0", "1.2.0+a..b"),
        EXAMPLE.replace("[[model]]", "[[model]]\nunknown = 1"),
        EXAMPLE.replace("3dc1457e", "3DC1457E"),
        EXAMPLE.replace(&SERVICE.to_string(), "00001101-0000-1000-8000-00805f9b34fb"),
        BASE_UUID_WITH_VENDOR_ONLY.into(),
        EXAMPLE.replace("vendor = 0x1234, product", "product"),
        EXAMPLE.replace("vendor = 0x1234", "vendor = 4660.0"),
        EXAMPLE.replace("product = 0x0001", "product = 65536"),
        EXAMPLE.replace("product = 0x0001", "product = 0x0001, unknown = true"),
        EXAMPLE.replace(
            "pnp = { source = \"usb\", vendor = 0x1234, product = 0x0001 }",
            "",
        ),
        "format = \"0.2\"\nid = \"example-audio\"\nversion = \"1.2.0\"\nmodel = []".into(),
    ];
    for text in cases {
        assert!(Manifest::parse(&text).is_err(), "{text}");
    }
}

#[test]
fn a_base_uuid_profile_is_valid_with_a_pnp_product() {
    let text = BASE_UUID_WITH_VENDOR_ONLY.replace("0x1234 }", "0x1234, product = 1 }");
    assert!(Manifest::parse(&text).is_ok());
    assert!(Manifest::parse(EXAMPLE).is_ok());
}

#[test]
fn semver_accepts_non_numeric_prereleases_and_large_version_components() {
    for version in ["1.2.3--.A-2+000.00", "99999999999999999999999.0.0-00a.0"] {
        let text = EXAMPLE.replace("1.2.0", version);
        assert!(Manifest::parse(&text).is_ok());
    }
}

#[test]
fn the_factory_receives_the_matched_model_and_creates_a_fresh_engine() {
    struct TestEngine(bool);

    impl Engine for TestEngine {
        fn step(&mut self, _: Input<'_>) -> Vec<Effect> {
            assert!(!self.0);
            self.0 = true;
            vec![Effect::Ready]
        }
    }

    let registry = Registry::new(&[Registration {
        manifest: EXAMPLE,
        create_engine: |model| {
            assert_eq!(model, "studio");
            Some(Box::new(TestEngine(false)))
        },
    }]);
    let Selection::Matched(profile) = registry.select(&device(Some(STUDIO_PNP))) else {
        panic!("expected a match for the specific profile");
    };
    let mut first = profile.create_engine().unwrap();
    assert_eq!(first.step(Input::Opened), [Effect::Ready]);
    let mut second = profile.create_engine().unwrap();
    assert_eq!(second.step(Input::Opened), [Effect::Ready]);
}

#[test]
fn an_engine_can_be_created_for_a_declared_model_without_selection() {
    struct Idle;

    impl Engine for Idle {
        fn step(&mut self, _: Input<'_>) -> Vec<Effect> {
            Vec::new()
        }
    }

    let registry = Registry::new(&[Registration {
        manifest: EXAMPLE,
        create_engine: |model| (model != "family").then(|| Box::new(Idle) as Box<dyn Engine>),
    }]);
    assert!(registry.create_engine("example-audio", "series").is_some());
    // The factory decides for a declared model. It is not asked about any other.
    assert!(registry.create_engine("example-audio", "family").is_none());
    assert!(
        registry
            .create_engine("example-audio", "portable")
            .is_none()
    );
    assert!(registry.create_engine("other-audio", "series").is_none());

    let Selection::Matched(profile) = registry.select(&device(Some(STUDIO_PNP))) else {
        panic!("expected a match for the specific profile");
    };
    assert_eq!(profile.plugin_version(), "1.2.0");
}
