use bluebabel_app::{Recording, registry::Registration};
use bluebabel_device_contract::Engine;
use bluebabel_galaxy_buds as galaxy;
use bluebabel_sony_mdr_v2 as mdr;

pub const PLUGINS: &[Registration] = &[
    Registration {
        manifest: mdr::MANIFEST,
        create_engine: |model| {
            mdr::create_engine(model).map(|engine| Box::new(engine) as Box<dyn Engine>)
        },
    },
    Registration {
        manifest: galaxy::MANIFEST,
        create_engine: |model| {
            galaxy::create_engine(model).map(|engine| Box::new(engine) as Box<dyn Engine>)
        },
    },
];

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
    use bluebabel_device_contract::{CloseReason, WriteLevel};

    const BUDS4_PRO: Recording<'static> = Recording {
        discovery: include_str!("../plugins/galaxy-buds/fixtures/buds4-pro-discovery.toml"),
        frames: include_str!("../plugins/galaxy-buds/fixtures/buds4-pro-status.txt"),
    };

    #[test]
    fn galaxy_recording_reports_both_earbuds_and_the_observed_mode() {
        use bluebabel_device_contract::{Availability, Component, NoiseTag};
        let registry = Registry::new(PLUGINS);
        assert!(registry.diagnostics().is_empty());
        let snapshot = BUDS4_PRO.replay(&registry).unwrap();
        assert_eq!(
            snapshot.identity.model_name.as_deref(),
            Some("Galaxy Buds4 Pro")
        );
        assert_eq!(snapshot.battery.availability, Availability::Available);
        let levels: Vec<_> = snapshot
            .battery
            .readings
            .iter()
            .map(|r| (r.component, r.percent))
            .collect();
        assert_eq!(levels.len(), 2);
        assert!(levels.contains(&(Component::Left, Some(85))));
        assert!(levels.contains(&(Component::Right, Some(70))));
        assert_eq!(snapshot.noise.availability, Availability::Available);
        let current = snapshot
            .noise
            .options
            .iter()
            .find(|option| Some(&option.id) == snapshot.noise.current.as_ref())
            .expect("the reported mode must name an option");
        assert_eq!(current.tag, Some(NoiseTag::Cancelling));
        assert!(
            snapshot
                .noise
                .options
                .iter()
                .all(|option| option.write == WriteLevel::Verified)
        );
    }

    #[test]
    fn galaxy_session_waits_for_observation_then_writes_noise_mode() {
        use bluebabel_app::session::RequestError;
        use bluebabel_device_contract::WriteOutcome;

        let registry = Registry::new(PLUGINS);
        let device = toml::from_str(BUDS4_PRO.discovery).unwrap();
        let Selection::Matched(profile) = registry.select(&device) else {
            panic!("expected the Galaxy recording to match");
        };

        let mut session = Session::open(profile.create_engine().unwrap());
        let generation = session.generation();
        let timeout = NonZeroU32::new(2000).unwrap();
        assert!(!session.is_ready());
        assert!(session.next_wakeup().is_some());
        assert!(session.published_snapshot().is_none());
        assert_eq!(
            session.set_mode("cancelling", timeout).unwrap_err(),
            RequestError::NotReady
        );

        let mut outgoing = Vec::new();
        assert_eq!(session.write_to(generation, &mut outgoing).unwrap(), 0);
        assert!(outgoing.is_empty());

        for line in BUDS4_PRO
            .frames
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
        {
            let frame = hex::decode(line).unwrap();
            session.receive(generation, &frame);
        }
        assert!(session.is_ready());
        assert!(session.next_wakeup().is_none());
        assert!(session.published_snapshot().is_some());
        while session.write_to(generation, &mut outgoing).unwrap() != 0 {}
        outgoing.clear();

        let request = session.set_mode("off", timeout).unwrap();
        while session.write_to(generation, &mut outgoing).unwrap() != 0 {}
        assert_eq!(outgoing, hex::decode("fd04007800f081dd").unwrap());
        assert_eq!(
            session.snapshot().noise.current.as_deref(),
            Some("cancelling")
        );
        assert_eq!(session.pending_request(), Some((request.id, "off")));

        let ack = hex::decode("fd0a0077001101000d0d014da6dd").unwrap();
        session.receive(generation, &ack);
        assert_eq!(
            request.result.try_recv(),
            Ok(RequestOutcome::Engine(WriteOutcome::Confirmed))
        );
        assert_eq!(session.pending_request(), None);
        assert_eq!(session.snapshot().noise.current.as_deref(), Some("off"));
    }

    #[test]
    fn a_traced_galaxy_session_replays_with_identical_effects() {
        use std::sync::{Arc, Mutex};

        use bluebabel_app::trace::{Discovery, FactSource, Header, Recorder, Trace, TraceError};

        #[derive(Clone, Default)]
        struct Sink(Arc<Mutex<Vec<u8>>>);

        impl std::io::Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().write(bytes)
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let registry = Registry::new(PLUGINS);
        let device: bluebabel_app::registry::DiscoveredDevice =
            toml::from_str(BUDS4_PRO.discovery).unwrap();
        let Selection::Matched(profile) = registry.select(&device) else {
            panic!("expected the Galaxy recording to match");
        };
        let header = Header::new(
            &profile,
            Discovery {
                source: FactSource::Fresh,
                services: device.services.clone(),
                pnp: device.pnp,
            },
        );
        let sink = Sink::default();
        let engine = Recorder::start(profile.create_engine().unwrap(), sink.clone(), &header);
        let mut session = Session::open(Box::new(engine.unwrap()));
        let generation = session.generation();
        for line in BUDS4_PRO
            .frames
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
        {
            session.receive(generation, &hex::decode(line).unwrap());
        }
        let request = session
            .set_mode("off", NonZeroU32::new(2000).unwrap())
            .unwrap();
        session.receive(
            generation,
            &hex::decode("fd0a0077001101000d0d014da6dd").unwrap(),
        );
        assert_eq!(
            request.result.try_recv(),
            Ok(RequestOutcome::Engine(
                bluebabel_device_contract::WriteOutcome::Confirmed
            ))
        );
        session.close(generation, CloseReason::Disconnected);

        let text = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
        let trace = Trace::parse(&text).unwrap();
        assert_eq!(trace.header.plugin.id, "galaxy-buds");
        assert_eq!(trace.header.model, "family");
        assert!(text.contains(r#""input":{"type":"set_mode","#));
        assert!(text.contains(r#"{"type":"send","bytes":"fd04007800f081dd"}"#));
        assert!(text.ends_with(
            "\"input\":{\"type\":\"closed\",\"reason\":\"disconnected\"},\"effects\":[]}\n"
        ));
        trace.replay(&registry).unwrap();

        // A trace whose effects differ from those the engine returns does not replay.
        let changed = text.replace(r#""outcome":"confirmed""#, r#""outcome":"different""#);
        assert_ne!(changed, text);
        assert!(matches!(
            Trace::parse(&changed).unwrap().replay(&registry),
            Err(TraceError::Diverged { .. })
        ));
    }

    #[test]
    fn galaxy_profile_matches_every_product_with_its_service_and_typed_vendor() {
        use bluebabel_app::registry::{DiscoveredDevice, Pnp, PnpSource};
        let registry = Registry::new(PLUGINS);
        let mut device: DiscoveredDevice = toml::from_str(BUDS4_PRO.discovery).unwrap();
        let Selection::Matched(profile) = registry.select(&device) else {
            panic!("expected the Galaxy recording to match");
        };
        assert_eq!(
            (profile.plugin_id(), profile.model_id()),
            ("galaxy-buds", "family")
        );
        assert!(matches!(
            registry.select_retained(&device),
            Selection::Matched(_)
        ));
        let pnp = device.pnp.take().unwrap();
        assert!(matches!(registry.select(&device), Selection::NoMatch));
        device.pnp = Some(Pnp {
            source: PnpSource::Usb,
            ..pnp
        });
        assert!(matches!(registry.select(&device), Selection::NoMatch));
        device.pnp = Some(Pnp {
            vendor: pnp.vendor ^ 1,
            ..pnp
        });
        assert!(matches!(registry.select(&device), Selection::NoMatch));
        device.pnp = Some(Pnp {
            product: pnp.product ^ 1,
            ..pnp
        });
        assert!(matches!(registry.select(&device), Selection::Matched(_)));
        device.pnp = Some(pnp);
        device.services.clear();
        assert!(matches!(registry.select(&device), Selection::NoMatch));
    }

    #[test]
    fn an_mdr_product_profile_takes_precedence_over_the_family() {
        use bluebabel_app::registry::{DiscoveredDevice, Pnp, PnpSource};
        let registry = Registry::new(PLUGINS);
        let mut device: DiscoveredDevice = toml::from_str(RECORDING.discovery).unwrap();
        let pnp = device.pnp.unwrap();
        for (fact, expected) in [
            (pnp, Some("wh-1000xm6")),
            (
                Pnp {
                    product: pnp.product ^ 1,
                    ..pnp
                },
                Some("family-usb-id"),
            ),
            (
                Pnp {
                    source: PnpSource::Bluetooth,
                    ..pnp
                },
                Some("family-bluetooth-id"),
            ),
            (
                Pnp {
                    vendor: pnp.vendor ^ 1,
                    ..pnp
                },
                None,
            ),
        ] {
            device.pnp = Some(fact);
            let selected = match registry.select(&device) {
                Selection::Matched(profile) => {
                    assert_eq!(profile.plugin_id(), "sony-mdr-v2");
                    Some(profile.model_id())
                }
                Selection::NoMatch => None,
                _ => panic!("expected one profile at most"),
            };
            assert_eq!(selected, expected);
        }
    }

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
            .find(|option| option.write == WriteLevel::Verified && option.id != observed)
            .expect("expected another verified noise mode")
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
