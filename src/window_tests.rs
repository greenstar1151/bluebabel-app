use bluebabel_macos_rfcomm::PairedDevice;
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
            cx.new(|cx| DeviceView::new(None, Some(Live::new(Registry::new(&[]))), window, cx))
        })
        .unwrap()
    });
    let device = PairedDevice {
        name: "Headset".into(),
        address: "AA".into(),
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
