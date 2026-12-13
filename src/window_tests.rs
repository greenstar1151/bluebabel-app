use bluebabel_macos_rfcomm::{BluetoothAuthorization, PairedDevice};
use gpui_base::test_support::find;
use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};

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
    // Tab 1: Refresh button in sidebar; Tab 2: Connect button in detail header.
    cx.simulate_keystrokes(handle, "tab tab");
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
                    selectable: false,
                    tag: Some(NoiseTag::Off),
                },
                NoiseOption {
                    id: "cancelling".into(),
                    label: "Noise cancelling".into(),
                    selectable: false,
                    tag: Some(NoiseTag::Cancelling),
                },
            ],
            current: Some("cancelling".into()),
        },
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
