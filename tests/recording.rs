use bluebabel_app::{
    Recording,
    registry::{Registration, Registry},
};

const EXAMPLE: &str = include_str!("../spec/0.2/examples/plugin.toml");
const DISCOVERY: &str = r#"services = ["3dc1457e-80ba-4383-a3ae-7ec2ac8646ed"]"#;

fn selection_only(manifest: &'static str) -> Registration {
    Registration {
        manifest,
        create_engine: |_| panic!("a recording needs a unique matching profile to start an engine"),
    }
}

fn replay_error(discovery: &str, plugins: &[Registration]) -> Box<dyn std::error::Error> {
    Recording {
        discovery,
        frames: "",
    }
    .replay(&Registry::new(plugins))
    .unwrap_err()
}

#[test]
fn malformed_discovery_fails_before_selection() {
    let error = replay_error("services = [", &[selection_only(EXAMPLE)]);
    assert!(error.is::<toml::de::Error>());
}

#[test]
fn a_recording_without_a_matching_service_has_no_engine() {
    let error = replay_error("services = []", &[selection_only(EXAMPLE)]);
    assert_eq!(error.to_string(), "no plugin matches the recorded device");
}

#[test]
fn equally_specific_profiles_leave_the_recording_unclaimed() {
    let rival = r#"
format = "0.2"
id = "alternative"
version = "1.0.0"
[[model]]
id = "family"
service_uuid = "3dc1457e-80ba-4383-a3ae-7ec2ac8646ed"
"#;
    let error = replay_error(DISCOVERY, &[selection_only(EXAMPLE), selection_only(rival)]);
    assert_eq!(
        error.to_string(),
        "multiple profiles match the recorded device equally well"
    );
}

#[test]
fn a_factory_that_declines_its_profile_identifies_the_plugin_and_model() {
    let plugin = Registration {
        manifest: EXAMPLE,
        create_engine: |model| {
            assert_eq!(model, "family");
            None
        },
    };
    let error = replay_error(DISCOVERY, &[plugin]);
    assert_eq!(
        error.to_string(),
        "plugin example-audio has no engine for model family"
    );
}
