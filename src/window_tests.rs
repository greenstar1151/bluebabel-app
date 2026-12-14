use bluebabel_macos_rfcomm::{BluetoothAuthorization, PairedDevice};
use gpui_base::test_support::find;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext,
    VisualTestContext, WindowOptions,
};

use super::{DeviceView, Registry, live::Live, register_window_commands};

#[gpui_kit::test]
fn cmd_w_closes_after_the_focused_connection_button_disappears(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        register_window_commands(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                DeviceView::new(
                    None,
                    Some(Live::new(Registry::new(&[]))),
                    BluetoothAuthorization::Allowed,
                    window,
                    cx,
                )
            })
        })
        .unwrap()
    });
    let device = PairedDevice {
        name: "Headset".into(),
        address: "AA".into(),
        class_of_device: Some(0x240418),
    };
    view.update(cx, |view, cx| {
        view.selected_address = Some(device.address.clone());
        view.paired = Some(Ok(vec![device]));
        cx.notify();
    });
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    // Tab 1: Refresh button; Tab 2: Device row; Tab 3: Connect button in detail header.
    cx.simulate_keystrokes(handle, "tab tab tab");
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

    view.update(cx, |view, cx| {
        view.paired = Some(Ok(Vec::new()));
        cx.notify();
    });
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"connect-selected-device".into()).is_none());
    })
    .unwrap();
    cx.simulate_keystrokes(handle, "cmd-w");
    assert!(
        cx.windows().is_empty(),
        "Cmd-W should close the device window"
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

    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                DeviceView::new(
                    Some(snapshot),
                    None,
                    BluetoothAuthorization::NotDetermined,
                    window,
                    cx,
                )
            })
        })
        .unwrap()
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
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                DeviceView::new(
                    Some(snapshot),
                    None,
                    BluetoothAuthorization::NotDetermined,
                    window,
                    cx,
                )
            })
        })
        .unwrap()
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
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        register_window_commands(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                DeviceView::new(
                    None,
                    Some(Live::new(Registry::new(&[]))),
                    BluetoothAuthorization::Allowed,
                    window,
                    cx,
                )
            })
        })
        .unwrap()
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
    view.update(cx, |view, cx| {
        view.selected_address = Some("AA".into());
        view.paired = Some(Ok(devices));
        cx.notify();
    });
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
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        register_window_commands(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                DeviceView::new(
                    None,
                    Some(Live::new(Registry::new(&[]))),
                    BluetoothAuthorization::Denied,
                    window,
                    cx,
                )
            })
        })
        .unwrap()
    });
    view.update(cx, |view, cx| {
        view.paired = Some(Ok(Vec::new()));
        cx.notify();
    });
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"open-privacy-settings".into()).is_some());
        assert!(find(window, &[], &"bluetooth-heading".into()).is_none());
    })
    .unwrap();

    view.update(cx, |view, cx| {
        view.authorization = BluetoothAuthorization::Restricted;
        cx.notify();
    });
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"open-privacy-settings".into()).is_some());
        assert!(find(window, &[], &"bluetooth-heading".into()).is_none());
    })
    .unwrap();
}
