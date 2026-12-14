use bluebabel_macos_rfcomm::{BluetoothAuthorization, PairedDevice};
use gpui_base::test_support::find;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Entity, KeyDownEvent, KeyUpEvent, Keystroke,
    TestAppContext, VisualTestContext, WindowOptions,
};

use super::{DeviceView, Registry, devices::Devices, live::Live, register_window_commands};

/// The app's devices with no plugin registered and nothing listed yet.
fn devices(authorization: BluetoothAuthorization, cx: &mut App) -> Entity<Devices> {
    cx.new(|_| Devices::new(Live::new(Registry::new(&[])), authorization))
}

/// Lists `paired` as the devices paired with this computer.
fn set_paired(view: &Entity<DeviceView>, paired: Vec<PairedDevice>, cx: &mut TestAppContext) {
    view.read_with(cx, |view, _| view.devices.clone().unwrap())
        .update(cx, |devices, cx| devices.set_paired(paired, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn cmd_w_closes_after_the_focused_connection_button_disappears(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        register_window_commands(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                let devices = devices(BluetoothAuthorization::Allowed, cx);
                DeviceView::new(None, Some(devices), window, cx)
            })
        })
        .unwrap()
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

    set_paired(&view, Vec::new(), cx);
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
            cx.new(|cx| DeviceView::new(Some(snapshot), None, window, cx))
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
            cx.new(|cx| DeviceView::new(Some(snapshot), None, window, cx))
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
                let devices = devices(BluetoothAuthorization::Allowed, cx);
                DeviceView::new(None, Some(devices), window, cx)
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
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        register_window_commands(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                let devices = devices(BluetoothAuthorization::Denied, cx);
                DeviceView::new(None, Some(devices), window, cx)
            })
        })
        .unwrap()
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
        cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| DeviceView::new(None, Some(devices), window, cx))
            })
            .unwrap()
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

/// Opens the popover layout over `paired` and draws it.
fn open_popover(
    paired: Vec<PairedDevice>,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<DeviceView>) {
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        register_window_commands(cx);
        let devices = devices(BluetoothAuthorization::Allowed, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| DeviceView::popover(devices, gpui_kit::px(600.), window, cx))
        })
        .unwrap()
    });
    set_paired(&view, paired, cx);
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    cx.run_until_parked();
    (handle, view)
}

fn headset(name: &str, address: &str) -> PairedDevice {
    PairedDevice {
        name: name.into(),
        address: address.into(),
        class_of_device: Some(0x240418),
    }
}

#[gpui_kit::test]
fn a_popover_shows_one_audio_device_and_lists_the_others_below_it(cx: &mut TestAppContext) {
    let keyboard = PairedDevice {
        name: "Keyboard".into(),
        address: "KK".into(),
        class_of_device: Some(0x002540),
    };
    let (handle, view) = open_popover(vec![headset("Alpha", "AA"), keyboard], cx);
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        // The one audio device is chosen, and nothing is left to list.
        assert!(find(window, &[], &"device-row-AA".into()).is_none());
        assert!(find(window, &[], &"device-row-KK".into()).is_none());
        let connect = find(window, &[], &"connect-selected-device".into()).unwrap();
        assert_eq!(connect.label(), Some("Connect Alpha"));
        assert!(find(window, &[], &"open-window".into()).is_some());
        assert!(find(window, &[], &"quit".into()).is_some());
    })
    .unwrap();

    set_paired(
        &view,
        vec![headset("Alpha", "AA"), headset("Beta", "BB")],
        cx,
    );
    let row = cx
        .update_window(handle, |_, window, cx| {
            window.draw(cx).clear(cx);
            assert!(find(window, &[], &"device-row-AA".into()).is_none());
            find(window, &[], &"device-row-BB".into()).unwrap().bounds()
        })
        .unwrap();

    // Choosing the other device puts it in the place of the first.
    let mut visual = VisualTestContext::from_window(handle, cx);
    visual.simulate_click(row.center(), gpui_kit::Modifiers::none());
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"device-row-AA".into()).is_some());
        assert!(find(window, &[], &"device-row-BB".into()).is_none());
        let connect = find(window, &[], &"connect-selected-device".into()).unwrap();
        assert_eq!(connect.label(), Some("Connect Beta"));
    });
}

#[gpui_kit::test]
fn a_popover_without_an_audio_device_lists_every_paired_device(cx: &mut TestAppContext) {
    let keyboard = PairedDevice {
        name: "Keyboard".into(),
        address: "KK".into(),
        class_of_device: Some(0x002540),
    };
    let (handle, _) = open_popover(vec![keyboard], cx);
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"device-row-KK".into()).is_some());
        assert!(find(window, &[], &"connect-selected-device".into()).is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_popover_without_devices_explains_how_to_get_one_listed(cx: &mut TestAppContext) {
    let (handle, _) = open_popover(Vec::new(), cx);
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(find(window, &[], &"connect-selected-device".into()).is_none());
        assert!(find(window, &[], &"list-paired-devices".into()).is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn escape_closes_a_popover(cx: &mut TestAppContext) {
    let (handle, _) = open_popover(vec![headset("Alpha", "AA")], cx);
    cx.simulate_keystrokes(handle, "escape");
    assert!(cx.windows().is_empty());
}

#[gpui_kit::test]
fn a_popover_closes_when_it_loses_the_keyboard_focus(cx: &mut TestAppContext) {
    let (popover, _) = open_popover(vec![headset("Alpha", "AA")], cx);
    let other = cx.update(|cx| {
        let devices = devices(BluetoothAuthorization::Allowed, cx);
        let (other, _) = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| DeviceView::new(None, Some(devices), window, cx))
        })
        .unwrap();
        other
    });
    cx.update_window(other, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.windows(), [other]);
    let _ = popover;
}
