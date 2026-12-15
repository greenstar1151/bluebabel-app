//! The macOS shell: a menu bar item whose popover is the app's main surface, and the
//! window that the popover opens.
//!
//! The app keeps running with neither open. It shows in the Dock only while the window
//! is open: the bundle declares the app an agent, and the app takes its place in the
//! Dock when it opens the window.

use std::time::{Duration, Instant};

use bluebabel_macos_rfcomm::BluetoothAuthorization;
use gpui_kit::*;
use objc2::MainThreadMarker;

use crate::DeviceView;
use crate::devices::Devices;
use crate::menu_bar::{Anchor, MenuBarItem, make_borderless};

const POPOVER_WIDTH: f32 = 340.;
/// The height a popover opens with. It takes the height of its content on the first frame.
const POPOVER_HEIGHT: f32 = 360.;
/// The space between the menu bar and the popover.
const GAP: f32 = 6.;
const SCREEN_MARGIN: f32 = 8.;
/// A click on the item takes focus from an open popover, which closes it. The click
/// that follows within this time is that same click and must not open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(250);

struct Shell {
    item: MenuBarItem,
    devices: Entity<Devices>,
    popover: Option<AnyWindowHandle>,
    window: Option<AnyWindowHandle>,
    popover_closed_at: Option<Instant>,
}

impl Global for Shell {}

fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("GPUI runs the app on the main thread")
}

/// Adds the menu bar item. The app then runs until it is asked to quit.
pub(crate) fn install(devices: Entity<Devices>, cx: &mut App) {
    let (clicks, clicked) = async_channel::unbounded();
    cx.set_global(Shell {
        item: MenuBarItem::new("BlueBabel", clicks, main_thread()),
        devices,
        popover: None,
        window: None,
        popover_closed_at: None,
    });
    cx.spawn(async move |cx| {
        while let Ok(clicked_at) = clicked.recv().await {
            cx.update(|cx| toggle_popover(clicked_at, cx));
        }
    })
    .detach();
    cx.on_window_closed(|cx, _| forget_closed_windows(cx))
        .detach();
}

pub(crate) fn is_installed(cx: &App) -> bool {
    cx.has_global::<Shell>()
}

fn forget_closed_windows(cx: &mut App) {
    let open = cx.windows();
    let shell = cx.global_mut::<Shell>();
    if shell
        .popover
        .is_some_and(|popover| !open.contains(&popover))
    {
        shell.popover = None;
        shell.popover_closed_at = Some(Instant::now());
    }
    if shell.window.is_some_and(|window| !open.contains(&window)) {
        shell.window = None;
        cx.set_activation_policy(ActivationPolicy::Accessory);
    }
}

fn toggle_popover(clicked_at: Instant, cx: &mut App) {
    let shell = cx.global::<Shell>();
    if let Some(popover) = shell.popover {
        let _ = popover.update(cx, |_, window, _| window.remove_window());
        return;
    }
    let closed_by_this_click = shell
        .popover_closed_at
        .is_some_and(|closed_at| clicked_at.saturating_duration_since(closed_at) < REOPEN_GUARD);
    if !closed_by_this_click {
        open_popover(cx);
    }
}

fn open_popover(cx: &mut App) {
    let shell = cx.global::<Shell>();
    let Some(anchor) = shell.item.anchor(main_thread()) else {
        return;
    };
    let devices = shell.devices.clone();
    let max_height = max_popover_height(anchor);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(popover_bounds(
            anchor,
            POPOVER_HEIGHT.min(max_height),
        ))),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: Some(DisplayId::new(u64::from(anchor.display))),
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        make_borderless(window);
        cx.new(|cx| DeviceView::popover(devices, px(max_height), window, cx))
    });
    if let Ok((popover, _)) = opened {
        cx.global_mut::<Shell>().popover = Some(popover);
    }
}

/// The space under the menu bar that the screen leaves to a popover.
fn max_popover_height(anchor: Anchor) -> f32 {
    ((anchor.bottom - anchor.floor) as f32 - GAP - SCREEN_MARGIN).max(POPOVER_HEIGHT / 2.)
}

/// The bounds GPUI opens the popover with: the origin is the upper left corner of the
/// item's screen and y grows downwards. The popover is centred under the item and kept
/// on the screen.
fn popover_bounds(anchor: Anchor, height: f32) -> Bounds<Pixels> {
    let screen_top = anchor.screen.origin.y + anchor.screen.size.height;
    // A fractional origin makes AppKit widen the frame to whole points.
    let x = ((anchor.center_x - anchor.screen.origin.x) as f32 - POPOVER_WIDTH / 2.).round();
    let max_x = anchor.screen.size.width as f32 - POPOVER_WIDTH - SCREEN_MARGIN;
    let y = (screen_top - anchor.bottom) as f32 + GAP;
    Bounds::new(
        point(px(x.clamp(SCREEN_MARGIN, max_x.max(SCREEN_MARGIN))), px(y)),
        size(px(POPOVER_WIDTH), px(height)),
    )
}

/// Brings the window to the front, opening it if it is closed.
/// Whether starting the app opens its window as well as adding the menu bar item.
///
/// The window opens while the app has no access to Bluetooth, to say what the app does
/// and to ask for that access where the user is looking. With access the app has devices
/// to show in its popover, and it starts in the menu bar alone.
pub(crate) fn opens_window_at_launch(authorization: BluetoothAuthorization) -> bool {
    authorization != BluetoothAuthorization::Allowed
}

pub(crate) fn show_window(cx: &mut App) {
    let shell = cx.global::<Shell>();
    if let Some(popover) = shell.popover {
        let _ = popover.update(cx, |_, window, _| window.remove_window());
    }
    let shown = cx.global::<Shell>().window.is_some_and(|window| {
        window
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    });
    if !shown {
        // The Dock shows the app while its window is open.
        cx.set_activation_policy(ActivationPolicy::Regular);
        let devices = cx.global::<Shell>().devices.clone();
        let window = crate::open_device_window(None, Some(devices), cx);
        cx.global_mut::<Shell>().window = Some(window);
    }
    cx.activate(true);
}

#[cfg(test)]
mod tests {
    use gpui_kit::{point, px, size};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    use bluebabel_macos_rfcomm::BluetoothAuthorization;

    use super::{Anchor, max_popover_height, opens_window_at_launch, popover_bounds};

    #[test]
    fn the_window_opens_at_launch_only_without_bluetooth_access() {
        assert!(!opens_window_at_launch(BluetoothAuthorization::Allowed));
        for authorization in [
            BluetoothAuthorization::NotDetermined,
            BluetoothAuthorization::Denied,
            BluetoothAuthorization::Restricted,
        ] {
            assert!(opens_window_at_launch(authorization), "{authorization:?}");
        }
    }

    fn anchor(center_x: f64) -> Anchor {
        // A 1512 by 982 screen placed to the right of and above the primary display.
        Anchor {
            center_x,
            bottom: 1944.,
            screen: NSRect::new(NSPoint::new(1920., 1000.), NSSize::new(1512., 982.)),
            floor: 1000.,
            display: 2,
        }
    }

    #[test]
    fn a_popover_hangs_centred_under_its_item() {
        let bounds = popover_bounds(anchor(1920. + 1000.), 300.);
        assert_eq!(bounds.origin, point(px(830.), px(44.)));
        assert_eq!(bounds.size, size(px(340.), px(300.)));
    }

    #[test]
    fn a_popover_stays_on_the_screen_that_holds_its_item() {
        let at_the_right_edge = popover_bounds(anchor(1920. + 1500.), 300.);
        assert_eq!(at_the_right_edge.origin.x, px(1512. - 340. - 8.));
        let at_the_left_edge = popover_bounds(anchor(1920. + 20.), 300.);
        assert_eq!(at_the_left_edge.origin.x, px(8.));
    }

    #[test]
    fn a_popover_is_no_taller_than_the_space_under_the_menu_bar() {
        assert_eq!(max_popover_height(anchor(2000.)), 944. - 6. - 8.);
    }
}
