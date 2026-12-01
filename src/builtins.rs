use bluebabel_app::{Recording, registry::Registration};
use bluebabel_device_contract::Engine;
use bluebabel_sony_mdr_v2 as mdr;

pub const PLUGINS: &[Registration] = &[Registration {
    manifest: mdr::MANIFEST,
    create_engine: |model| {
        mdr::create_engine(model).map(|engine| Box::new(engine) as Box<dyn Engine>)
    },
}];

pub const RECORDING: Recording<'static> = Recording {
    discovery: include_str!("../plugins/sony-mdr-v2/fixtures/wh-1000xm6-discovery.toml"),
    frames: include_str!("../plugins/sony-mdr-v2/fixtures/wh-1000xm6-session.txt"),
};

#[cfg(test)]
mod tests {
    use super::*;
    use bluebabel_app::registry::Registry;

    #[test]
    fn bundled_recording_supplies_the_desktop_readings() {
        let snapshot = RECORDING.replay(&Registry::new(PLUGINS)).unwrap();
        assert!(snapshot.identity.model_name.is_some());
        assert!(
            snapshot
                .battery
                .readings
                .iter()
                .any(|r| r.percent.is_some())
        );
        assert!(snapshot.noise_mode_label().is_some());
    }
}
