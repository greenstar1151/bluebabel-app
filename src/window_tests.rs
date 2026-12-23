use bluebabel_rfcomm::{BluetoothAuthorization, PairedDevice};
use gpui_base::test_support::find;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Entity, KeyDownEvent, KeyUpEvent, Keystroke, Render,
    TestAppContext, VisualTestContext, Window, WindowOptions,
};

use super::{
    CLOSE_WINDOW_KEY, DeviceView, Registry, devices::Devices, live::Live, register_window_commands,
};

/// The app's devices with no plugin registered and nothing listed yet.
pub(super) fn devices(authorization: BluetoothAuthorization, cx: &mut App) -> Entity<Devices> {
    cx.new(|_| Devices::new(Live::new(Registry::new(&[])), authorization))
}

/// Opens a window on the view `build` returns and waits until it is open.
pub(super) fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    let opening = cx.update(|cx| gpui_kit::open_window(options, cx, build));
    cx.foreground_executor().block_test(opening).unwrap()
}

/// Lists `paired` as the devices paired with this computer.
pub(super) fn set_paired(
    view: &Entity<DeviceView>,
    paired: Vec<PairedDevice>,
    cx: &mut TestAppContext,
) {
    view.read_with(cx, |view, _| view.devices.clone().unwrap())
        .update(cx, |devices, cx| devices.set_paired(paired, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_close_key_closes_after_the_focused_connection_button_disappears(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        register_window_commands(cx);
    });
    let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
        cx.new(|cx| {
            let devices = devices(BluetoothAuthorization::Allowed, cx);
            DeviceView::new(None, Some(devices), window, cx)
        })
    });
    let device = PairedDevice {
        name: "Headset".into(),
        address: "AA".into(),
        class_of_device: Some(0x240418),
    };
    set_paired(&view, vec![device], cx);
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    // Tab 1: Refresh button; Tab 2: Device row; Tab 3: About button; Tab 4: Connect button
    // in detail header.
    cx.simulate_keystrokes(handle, "tab tab tab tab");
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(
            find(window, &[], &"connect-selected-device".into())
                .unwrap()
                .focused(),
            Some(true)
        );
    })
    .unwrap();

    set_paired(&view, Vec::new(), cx);
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"connect-selected-device".into()).is_none());
    })
    .unwrap();
    cx.simulate_keystrokes(handle, CLOSE_WINDOW_KEY);
    assert!(
        cx.windows().is_empty(),
        "the close key should close the device window"
    );
}

#[gpui_kit::test]
fn preview_window_renders_battery_and_noise_control_group(cx: &mut TestAppContext) {
    use bluebabel_device_contract::{
        Availability, Battery, BatteryReading, Component, Identity, Noise, NoiseOption, NoiseTag,
        WriteLevel,
    };

    use super::DeviceSnapshot;

    let snapshot = DeviceSnapshot {
        identity: Identity {
            model_name: Some("Galaxy Buds4 Pro".into()),
            firmware: Some("R640XXU0AZD2".into()),
        },
        battery: Battery {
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
        },
        noise: Noise {
            availability: Availability::Available,
            options: vec![
                NoiseOption {
                    id: "off".into(),
                    label: "Off".into(),
                    write: WriteLevel::None,
                    tag: Some(NoiseTag::Off),
                    restriction: None,
                },
                NoiseOption {
                    id: "cancelling".into(),
                    label: "Noise cancelling".into(),
                    write: WriteLevel::None,
                    tag: Some(NoiseTag::Cancelling),
                    restriction: None,
                },
            ],
            current: Some("cancelling".into()),
        },
        placement: Default::default(),
    };

    cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
    });
    let (handle, _) = open_window(WindowOptions::default(), cx, |window, cx| {
        cx.new(|cx| DeviceView::new(Some(snapshot), None, window, cx))
    });
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"Left".into()).is_some());
        assert!(find(window, &[], &"Right".into()).is_some());
        let snapshots = gpui_base::test_support::snapshots(window);
        let cancelling = snapshots
            .iter()
            .find(|node| node.label() == Some("Noise cancelling"))
            .expect("Noise cancelling radio segment should be rendered");
        assert_eq!(cancelling.checked(), Some(true));
        let off = snapshots
            .iter()
            .find(|node| node.label() == Some("Off"))
            .expect("Off radio segment should be rendered");
        assert_eq!(off.checked(), Some(false));
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_feature_the_device_lacks_is_not_shown_as_one_that_is_still_awaited(cx: &mut TestAppContext) {
    use bluebabel_device_contract::{Availability, Battery, Noise};

    use super::{DeviceSnapshot, noise_placeholder};

    cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
    });
    for (availability, awaits_battery, noise) in [
        (Availability::Unknown, true, "Not reported"),
        (Availability::Available, true, "Not reported"),
        (
            Availability::Unsupported,
            false,
            "Not available on this device",
        ),
    ] {
        let snapshot = DeviceSnapshot {
            battery: Battery {
                availability,
                ..Default::default()
            },
            noise: Noise {
                availability,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(noise_placeholder(&snapshot), noise);
        let (handle, _) = open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| DeviceView::new(Some(snapshot), None, window, cx))
        });
        cx.update_window(handle, |_, window, cx| {
            window.draw(cx).clear(cx);
            let empty_meter = gpui_base::test_support::snapshots(window)
                .iter()
                .any(|node| node.label() == Some("Battery"));
            assert_eq!(empty_meter, awaits_battery);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn only_a_battery_level_can_be_the_last_known_one(cx: &mut TestAppContext) {
    use bluebabel_device_contract::{Availability, Battery, BatteryReading, Component};

    use super::DeviceSnapshot;

    cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
    });
    let (_, view) = open_window(WindowOptions::default(), cx, |window, cx| {
        cx.new(|cx| DeviceView::new(Some(DeviceSnapshot::default()), None, window, cx))
    });
    let reading = BatteryReading {
        component: Component::Headset,
        percent: Some(71),
        charging: None,
    };
    for (availability, readings, marked) in [
        (Availability::Available, vec![reading], true),
        (Availability::Available, vec![], false),
        (Availability::Unsupported, vec![], false),
    ] {
        let snapshot = DeviceSnapshot {
            battery: Battery {
                availability,
                readings,
            },
            ..Default::default()
        };
        view.update(cx, |view, cx| {
            let mark = |stale| view.render_battery_stale_mark(&snapshot, stale, cx);
            assert_eq!(mark(true).is_some(), marked);
            assert!(mark(false).is_none());
        });
    }
}

#[gpui_kit::test]
fn a_device_no_plugin_supports_is_not_offered_a_retry(cx: &mut TestAppContext) {
    use bluebabel_device_contract::{CloseReason, EndReason};

    use super::live::ConnectionOutcome;

    cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
    });
    let headset = PairedDevice {
        name: "Headset".into(),
        address: "AA".into(),
        class_of_device: Some(0x240418),
    };
    for (outcome, action) in [
        (
            ConnectionOutcome::Closed(CloseReason::HostStop),
            "Connect Headset",
        ),
        (ConnectionOutcome::TimedOut, "Retry Headset"),
        (
            ConnectionOutcome::Ended(EndReason::Unresponsive),
            "Retry Headset",
        ),
        (ConnectionOutcome::NoMatch, "Connect Headset"),
        (
            ConnectionOutcome::Ended(EndReason::Unsupported),
            "Connect Headset",
        ),
    ] {
        let message = (outcome != ConnectionOutcome::Closed(CloseReason::HostStop))
            .then(|| outcome.to_string());
        let unsupported = outcome.is_unsupported();
        let mut live = Live::new(Registry::new(&[]));
        live.attempt(&headset, outcome);
        let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
            let devices = cx.new(|_| Devices::new(live, BluetoothAuthorization::Allowed));
            cx.new(|cx| DeviceView::new(None, Some(devices), window, cx))
        });
        set_paired(&view, vec![headset.clone()], cx);
        view.read_with(cx, |view, cx| {
            let selected = view.selected(cx).unwrap();
            let promises = !view.render_connect_prompt(&selected).is_empty();
            assert_eq!(promises, !unsupported);
            assert_eq!(selected.error.map(|failure| failure.message), message);
        });
        cx.update_window(handle, |_, window, cx| {
            window.draw(cx).clear(cx);
            let connect = find(window, &[], &"connect-selected-device".into()).unwrap();
            assert_eq!(connect.label(), Some(action));
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn a_battery_readout_says_where_its_component_is_unless_it_is_worn(cx: &mut TestAppContext) {
    use bluebabel_device_contract::{
        Availability, Battery, BatteryReading, Component, Placement, PlacementReading,
        PlacementState,
    };

    use super::DeviceSnapshot;

    let snapshot = DeviceSnapshot {
        battery: Battery {
            availability: Availability::Available,
            readings: [Component::Left, Component::Right, Component::Case]
                .map(|component| BatteryReading {
                    component,
                    percent: Some(80),
                    charging: None,
                })
                .into(),
        },
        placement: Placement {
            availability: Availability::Available,
            readings: vec![
                PlacementReading {
                    component: Component::Left,
                    state: PlacementState::Worn,
                },
                PlacementReading {
                    component: Component::Right,
                    state: PlacementState::InCase,
                },
            ],
        },
        ..Default::default()
    };
    cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
    });
    let (handle, _) = open_window(WindowOptions::default(), cx, |window, cx| {
        cx.new(|cx| DeviceView::new(Some(snapshot), None, window, cx))
    });
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        let snapshots = gpui_base::test_support::snapshots(window);
        let mut names: Vec<_> = snapshots
            .iter()
            .filter_map(|node| node.label())
            .filter(|label| label.contains("battery"))
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["Case battery", "Left battery", "Right battery, in case"]
        );
    })
    .unwrap();
}

fn press_key(cx: &mut TestAppContext, handle: AnyWindowHandle, key: &str) {
    let keystroke = cx.update(|cx| Keystroke::parse_with_os(key, cx.platform_info().os).unwrap());
    let mut visual = VisualTestContext::from_window(handle, cx);
    visual.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    visual.simulate_event(KeyUpEvent { keystroke });
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

#[gpui_kit::test]
fn keyboard_selects_devices_and_expands_other_devices(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        register_window_commands(cx);
    });
    let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
        cx.new(|cx| {
            let devices = devices(BluetoothAuthorization::Allowed, cx);
            DeviceView::new(None, Some(devices), window, cx)
        })
    });
    let devices = vec![
        PairedDevice {
            name: "Alpha Headset".into(),
            address: "AA".into(),
            class_of_device: Some(0x240418),
        },
        PairedDevice {
            name: "Beta Earbuds".into(),
            address: "BB".into(),
            class_of_device: Some(0x240418),
        },
        PairedDevice {
            name: "Magic Keyboard".into(),
            address: "CC".into(),
            class_of_device: Some(0x002540),
        },
    ];
    set_paired(&view, devices, cx);
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.draw(cx).clear(cx);
    })
    .unwrap();

    // Tab 1: Refresh, Tab 2: Alpha Headset, Tab 3: Beta Earbuds.
    press_key(cx, handle, "tab");
    press_key(cx, handle, "tab");
    press_key(cx, handle, "tab");
    cx.update_window(handle, |_, window, _| {
        assert_eq!(
            find(window, &[], &"device-row-BB".into())
                .unwrap()
                .focused(),
            Some(true)
        );
    })
    .unwrap();
    press_key(cx, handle, "enter");
    assert_eq!(
        view.read_with(cx, |view, _| view.selected_address.clone()),
        Some("BB".into())
    );

    // Tab 4: Other devices toggle -> Space expands the group.
    press_key(cx, handle, "tab");
    cx.update_window(handle, |_, window, _| {
        let toggle = find(window, &[], &"toggle-other-devices".into()).unwrap();
        assert_eq!(toggle.focused(), Some(true));
        assert_eq!(toggle.expanded(), Some(false));
    })
    .unwrap();
    press_key(cx, handle, "space");
    cx.update_window(handle, |_, window, _| {
        let toggle = find(window, &[], &"toggle-other-devices".into()).unwrap();
        assert_eq!(toggle.expanded(), Some(true));
        assert!(find(window, &[], &"device-row-CC".into()).is_some());
    })
    .unwrap();
    assert!(view.read_with(cx, |view, _| view.show_other_devices));

    // Tab 5: Magic Keyboard row -> Enter selects it.
    press_key(cx, handle, "tab");
    cx.update_window(handle, |_, window, _| {
        assert_eq!(
            find(window, &[], &"device-row-CC".into())
                .unwrap()
                .focused(),
            Some(true)
        );
    })
    .unwrap();
    press_key(cx, handle, "enter");
    assert_eq!(
        view.read_with(cx, |view, _| view.selected_address.clone()),
        Some("CC".into())
    );
}

#[gpui_kit::test]
fn denied_authorization_keeps_permission_recovery_visible(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        register_window_commands(cx);
    });
    let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
        cx.new(|cx| {
            let devices = devices(BluetoothAuthorization::Denied, cx);
            DeviceView::new(None, Some(devices), window, cx)
        })
    });
    set_paired(&view, Vec::new(), cx);
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"open-privacy-settings".into()).is_some());
        assert!(find(window, &[], &"bluetooth-heading".into()).is_none());
    })
    .unwrap();

    view.read_with(cx, |view, _| view.devices.clone().unwrap())
        .update(cx, |devices, cx| {
            devices.set_authorization(BluetoothAuthorization::Restricted, cx);
        });
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"open-privacy-settings".into()).is_some());
        assert!(find(window, &[], &"bluetooth-heading".into()).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_listed_devices_outlive_the_window_that_listed_them(cx: &mut TestAppContext) {
    let devices = cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        register_window_commands(cx);
        devices(BluetoothAuthorization::Allowed, cx)
    });
    let open = |cx: &mut TestAppContext| {
        let devices = devices.clone();
        open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| DeviceView::new(None, Some(devices), window, cx))
        })
    };

    let (first, view) = open(cx);
    set_paired(
        &view,
        vec![PairedDevice {
            name: "Headset".into(),
            address: "AA".into(),
            class_of_device: Some(0x240418),
        }],
        cx,
    );
    cx.update_window(first, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(cx.windows().is_empty());

    // A window opened afterwards shows the same list and selects from it.
    let (second, view) = open(cx);
    cx.update_window(second, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"device-row-AA".into()).is_some());
    })
    .unwrap();
    assert_eq!(
        view.read_with(cx, |view, _| view.selected_address.clone()),
        Some("AA".into())
    );
}
