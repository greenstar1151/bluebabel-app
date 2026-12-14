use bluebabel_device_contract::{
    Availability, Battery, BatteryReading, Component, Effect, Engine, Identity, Input, NoiseTag,
    PlacementReading, PlacementState, Section, WriteLevel, WriteOutcome,
};
use bluebabel_galaxy_buds::create_engine;

const RECORDING: &str = include_str!("../fixtures/buds4-pro-status.txt");

fn recorded_frames() -> Vec<Vec<u8>> {
    RECORDING
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(decode_hex)
        .collect()
}

fn decode_hex(hex: &str) -> Vec<u8> {
    let (pairs, remainder) = hex.as_bytes().as_chunks::<2>();
    assert!(remainder.is_empty());
    pairs
        .iter()
        .map(|pair| {
            let pair = std::str::from_utf8(pair).unwrap();
            u8::from_str_radix(pair, 16).unwrap()
        })
        .collect()
}

#[test]
fn recorded_extended_status_reports_readings_and_becomes_ready_across_chunk_sizes() {
    let stream: Vec<u8> = recorded_frames().into_iter().flatten().collect();
    assert!(!stream.is_empty());

    for chunk_size in [1, 2, 3, 7, stream.len()] {
        let mut engine = create_engine("buds4-pro").unwrap();
        let opened = engine.step(Input::Opened);
        let [
            Effect::Arm {
                key: handshake_timer,
                delay_ms,
            },
        ] = opened.as_slice()
        else {
            panic!("expected a single handshake timer on open, got {opened:?}");
        };
        assert!(*delay_ms > 0);

        let mut effects = Vec::new();
        for chunk in stream.chunks(chunk_size) {
            effects.extend(engine.step(Input::Received(chunk)));
        }

        let [
            Effect::Cancel(cancelled_timer),
            Effect::Publish(Section::Identity(identity)),
            Effect::Send(debug_query),
            Effect::Publish(Section::Battery(battery)),
            Effect::Publish(Section::Noise(noise)),
            Effect::Ready,
        ] = effects.as_slice()
        else {
            panic!("unexpected effects for chunk size {chunk_size}: {effects:?}");
        };
        assert_eq!(cancelled_timer, handshake_timer);

        assert_eq!(
            identity,
            &Identity {
                model_name: Some("Galaxy Buds4 Pro".into()),
                firmware: None,
            }
        );
        assert_eq!(debug_query.first(), Some(&0xfd));
        assert_eq!(debug_query.get(3), Some(&0x26));
        assert_eq!(debug_query.last(), Some(&0xdd));
        assert_eq!(
            battery,
            &Battery {
                availability: Availability::Available,
                readings: vec![
                    BatteryReading {
                        component: Component::Left,
                        percent: Some(85),
                        charging: None,
                    },
                    BatteryReading {
                        component: Component::Right,
                        percent: Some(70),
                        charging: None,
                    },
                ],
            }
        );
        assert_eq!(noise.availability, Availability::Available);
        assert_eq!(noise.current.as_deref(), Some("cancelling"));
        let current = noise
            .options
            .iter()
            .find(|option| option.id == "cancelling")
            .unwrap();
        assert_eq!(current.tag, Some(NoiseTag::Cancelling));
        assert!(
            noise
                .options
                .iter()
                .all(|option| option.write == WriteLevel::Verified)
        );
    }
}

#[test]
fn mode_write_after_recorded_status_sends_expected_bytes_and_confirms() {
    let stream: Vec<u8> = recorded_frames().into_iter().flatten().collect();
    let mut engine = create_engine("buds4-pro").unwrap();
    engine.step(Input::Opened);
    engine.step(Input::Received(&stream));

    assert_eq!(
        engine.step(Input::SetMode {
            request: 7,
            option: "off",
            timeout_ms: 2000,
        }),
        [Effect::Send(decode_hex("fd04007800f081dd"))]
    );

    // Real 0x77 mode update frame reporting Off (0x00) with both earbuds worn (0x11).
    // The sanitized status carries no placement, so this frame is the first to state it.
    let update = decode_hex("fd0a0077001101000d0d014da6dd");
    let effects = engine.step(Input::Received(&update));
    let [
        Effect::Publish(Section::Placement(placement)),
        Effect::Publish(Section::Noise(noise)),
        Effect::Finish {
            request: 7,
            outcome: WriteOutcome::Confirmed,
        },
    ] = effects.as_slice()
    else {
        panic!("expected placement, noise and confirmation, got {effects:?}");
    };
    assert_eq!(
        placement.readings,
        [Component::Left, Component::Right].map(|component| PlacementReading {
            component,
            state: PlacementState::Worn,
        })
    );
    assert_eq!(noise.current.as_deref(), Some("off"));
    assert!(
        noise
            .options
            .iter()
            .all(|option| option.restriction.is_none())
    );

    assert_eq!(
        engine.step(Input::SetMode {
            request: 8,
            option: "cancelling",
            timeout_ms: 2000,
        }),
        [Effect::Send(decode_hex("fd04007801d191dd"))]
    );
    // Real 0x77 mode update frame with header flags 0x4000 reporting Cancelling (0x01).
    let update = decode_hex("fd0a4077011101000d0d012c1edd");
    let effects = engine.step(Input::Received(&update));
    let [
        Effect::Publish(Section::Noise(noise)),
        Effect::Finish {
            request: 8,
            outcome: WriteOutcome::Confirmed,
        },
    ] = effects.as_slice()
    else {
        panic!("expected noise publication and confirmation, got {effects:?}");
    };
    assert_eq!(noise.current.as_deref(), Some("cancelling"));
}
