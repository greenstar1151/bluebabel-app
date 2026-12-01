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
    use std::{num::NonZeroU32, sync::mpsc::TryRecvError};

    use super::*;
    use bluebabel_app::{
        registry::{Registry, Selection},
        session::{RequestOutcome, Session},
    };
    use bluebabel_device_contract::CloseReason;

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

    #[test]
    fn bundled_session_keeps_the_observed_mode_through_an_interrupted_request() {
        let registry = Registry::new(PLUGINS);
        let expected = RECORDING.replay(&registry).unwrap();
        let device = toml::from_str(RECORDING.discovery).unwrap();
        let Selection::Matched(profile) = registry.select(&device) else {
            panic!("expected a profile for the bundled recording")
        };

        let mut session = Session::open(profile.create_engine().unwrap());
        let generation = session.generation();
        let mut outgoing = Vec::new();
        while session.write_to(generation, &mut outgoing).unwrap() != 0 {}
        assert!(!outgoing.is_empty());

        for line in RECORDING
            .frames
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
        {
            let frame = hex::decode(line).unwrap();
            for chunk in frame.chunks(7) {
                session.receive(generation, chunk);
            }
            while session.write_to(generation, &mut outgoing).unwrap() != 0 {}
        }
        assert!(session.is_ready());
        let snapshot = session.snapshot();
        assert_eq!(snapshot.identity, expected.identity);
        assert_eq!(snapshot.battery, expected.battery);
        assert_eq!(snapshot.noise, expected.noise);
        let observed = snapshot.noise.current.as_deref().unwrap();
        let target = snapshot
            .noise
            .options
            .iter()
            .find(|option| option.selectable && option.id != observed)
            .expect("expected another selectable noise mode")
            .id
            .clone();

        outgoing.clear();
        let request = session
            .set_mode(&target, NonZeroU32::new(2000).unwrap())
            .unwrap();
        while session.write_to(generation, &mut outgoing).unwrap() != 0 {}
        assert!(!outgoing.is_empty());
        assert_eq!(
            session.pending_request(),
            Some((request.id, target.as_str()))
        );
        assert_eq!(session.snapshot().noise, expected.noise);
        assert_eq!(request.result.try_recv(), Err(TryRecvError::Empty));

        session.close(generation, CloseReason::Disconnected);
        assert_eq!(request.result.try_recv(), Ok(RequestOutcome::Interrupted));
        assert_eq!(session.pending_request(), None);
        assert_eq!(session.snapshot().noise, expected.noise);
    }
}
