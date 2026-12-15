use bluebabel_rfcomm::{BluetoothAuthorization, PairedDevice};
use gpui_base::test_support::find;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, TestAppContext, VisualTestContext, WindowOptions,
};

use super::window_tests::{devices, set_paired};
use super::{DeviceView, register_window_commands};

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
