//! The shell: an item in the menu bar or the notification area whose popover is the
//! app's main surface, and the window that the popover opens.
//!
//! The app keeps running with neither open. On macOS it shows in the Dock only while
//! that window or the About window is open: the bundle declares the app an agent, and the
//! app takes its place in the Dock when it opens one of them. On Windows the taskbar shows
//! the app's button while a window is open, as it does for any app.

use std::io::{self, Write as _};
use std::time::{Duration, Instant};

use bluebabel_rfcomm::BluetoothAuthorization;
use gpui_kit::*;

use crate::DeviceView;
#[cfg(target_os = "macos")]
use crate::about;
use crate::devices::Devices;
#[cfg(target_os = "macos")]
use crate::menu_bar::{MenuBarItem as Item, make_borderless};
use crate::single_window::SingleWindow;
#[cfg(target_os = "windows")]
use crate::tray::Item;

const POPOVER_WIDTH: f32 = 340.;
/// The height a popover opens with. It takes the height of its content on the first frame.
const POPOVER_HEIGHT: f32 = 360.;
/// A click on the item takes focus from an open popover, which closes it. The click
/// that follows within this time is that same click and must not open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(250);

/// What the item reports.
pub(crate) enum ItemEvent {
    /// A click on the item, with the time it happened.
    Clicked(Instant),
    /// The command of the item's menu that opens the window, or another launch of the
    /// app.
    #[cfg(target_os = "windows")]
    OpenWindow,
    /// The command of the item's menu that ends the app.
    #[cfg(target_os = "windows")]
    Quit,
}

/// Where a popover opens beside the item.
pub(crate) struct Placement {
    /// The bounds GPUI opens the window with on `display`.
    pub bounds: Bounds<Pixels>,
    pub display: DisplayId,
    /// The height the screen leaves to the popover.
    pub max_height: Pixels,
    /// Whether the popover opened above the item, and so keeps its lower edge when its
    /// height changes.
    pub grows_up: bool,
}

struct Shell {
    item: Item,
    devices: Entity<Devices>,
    popover: SingleWindow,
    popover_grows_up: bool,
    /// Whether the window took the popover's place since the popover was asked for.
    popover_dismissed: bool,
    window: SingleWindow,
    popover_closed_at: Option<Instant>,
    #[cfg(target_os = "macos")]
    in_dock: bool,
}

impl Global for Shell {}

/// Adds the item, and opens the window when a launch shows it. The app then runs until
/// it is asked to quit.
pub(crate) fn start(devices: Entity<Devices>, cx: &mut App) {
    let authorization = bluebabel_rfcomm::bluetooth_authorization();
    install(devices, cx);
    if opens_window_at_launch(authorization) {
        show_window(cx);
    }
    #[cfg(target_os = "macos")]
    update_dock(cx);
}

fn install(devices: Entity<Devices>, cx: &mut App) {
    // Outside macOS, GPUI quits an app as its last window closes. This app stays on as
    // its item with every window closed.
    cx.set_quit_mode(QuitMode::Explicit);
    let (events, reported) = async_channel::unbounded();
    cx.set_global(Shell {
        item: Item::new("BlueBabel", events),
        devices,
        popover: SingleWindow::Closed,
        popover_grows_up: false,
        popover_dismissed: false,
        window: SingleWindow::Closed,
        popover_closed_at: None,
        // GPUI gives the app a place in the Dock as it starts, whatever the bundle
        // declares.
        #[cfg(target_os = "macos")]
        in_dock: true,
    });
    cx.spawn(async move |cx| {
        while let Ok(event) = reported.recv().await {
            cx.update(|cx| {
                // What the item reported before the app was asked to quit can arrive
                // after the shell is gone.
                if !cx.has_global::<Shell>() {
                    return;
                }
                match event {
                    ItemEvent::Clicked(clicked_at) => toggle_popover(clicked_at, cx),
                    #[cfg(target_os = "windows")]
                    ItemEvent::OpenWindow => show_window(cx),
                    #[cfg(target_os = "windows")]
                    ItemEvent::Quit => cx.quit(),
                }
            });
        }
    })
    .detach();
    cx.on_window_closed(|cx, _| forget_closed_windows(cx))
        .detach();
    // Windows keeps showing the icon of a process that has ended until the pointer
    // passes over it, so the icon is removed before the app ends.
    #[cfg(target_os = "windows")]
    cx.on_app_quit(|cx| {
        if cx.has_global::<Shell>() {
            drop(cx.remove_global::<Shell>());
        }
        async {}
    })
    .detach();
}

#[cfg(target_os = "macos")]
pub(crate) fn is_installed(cx: &App) -> bool {
    cx.has_global::<Shell>()
}

fn forget_closed_windows(cx: &mut App) {
    // Windows close after the shell is gone when the app quits.
    if !cx.has_global::<Shell>() {
        return;
    }
    let open = cx.windows();
    let shell = cx.global_mut::<Shell>();
    if shell.popover.has_closed(&open) {
        shell.popover = SingleWindow::Closed;
        shell.popover_closed_at = Some(Instant::now());
    }
    if shell.window.has_closed(&open) {
        shell.window = SingleWindow::Closed;
    }
    #[cfg(target_os = "macos")]
    update_dock(cx);
}

/// Shows the app in the Dock while its window or the About window is open.
#[cfg(target_os = "macos")]
pub(crate) fn update_dock(cx: &mut App) {
    let about_closed = about::is_closed(cx);
    let Some(shell) = cx.has_global::<Shell>().then(|| cx.global_mut::<Shell>()) else {
        return;
    };
    let in_dock = !(about_closed && matches!(shell.window, SingleWindow::Closed));
    if shell.in_dock != in_dock {
        shell.in_dock = in_dock;
        cx.set_activation_policy(if in_dock {
            ActivationPolicy::Regular
        } else {
            ActivationPolicy::Accessory
        });
    }
}

fn toggle_popover(clicked_at: Instant, cx: &mut App) {
    let shell = cx.global::<Shell>();
    match shell.popover {
        SingleWindow::Closed => {}
        SingleWindow::Opening => return,
        SingleWindow::Open(popover) => {
            let _ = popover.update(cx, |_, window, _| window.remove_window());
            return;
        }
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
    let Some(placement) = shell.item.popover_placement(POPOVER_WIDTH, POPOVER_HEIGHT) else {
        return;
    };
    let devices = shell.devices.clone();
    let max_height = placement.max_height;
    // The popover asks which way it grows as it draws its first frame.
    cx.global_mut::<Shell>().popover_grows_up = placement.grows_up;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(placement.bounds)),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: Some(placement.display),
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        #[cfg(target_os = "macos")]
        make_borderless(window);
        #[cfg(target_os = "windows")]
        crate::tray::restore_border(window);
        cx.new(|cx| DeviceView::popover(devices, max_height, window, cx))
    });
    let shell = cx.global_mut::<Shell>();
    shell.popover = SingleWindow::Opening;
    shell.popover_dismissed = false;
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            // The app can be asked to quit before the popover is open.
            if !cx.has_global::<Shell>() {
                return;
            }
            let (popover, _) = match opened {
                Ok(opened) => opened,
                Err(error) => {
                    let _ = writeln!(io::stderr(), "cannot open the popover: {error:#}");
                    #[cfg(target_os = "windows")]
                    crate::failure::report_window(
                        crate::failure::WINDOW_FAILED,
                        format_args!("{error:#}"),
                    );
                    cx.global_mut::<Shell>().popover = SingleWindow::Closed;
                    return;
                }
            };
            let shell = cx.global_mut::<Shell>();
            shell.popover = SingleWindow::Open(popover);
            let dismissed = shell.popover_dismissed;
            let _ = popover.update(cx, |_, window, _| {
                if dismissed {
                    window.remove_window();
                } else if cfg!(target_os = "windows") {
                    // A popover closes when it loses the keyboard focus, so it has to
                    // take it. The click on the icon lets the app bring a window to the
                    // front.
                    window.activate_window();
                }
            });
            // It may have lost the focus and closed before it was recorded as open.
            forget_closed_windows(cx);
        });
    })
    .detach();
}

/// Gives the popover's window the height of its content, when it has another.
pub(crate) fn fit_popover(window: &mut Window, height: Pixels, cx: &mut App) {
    // A window is a whole number of device pixels tall, which a display scale such as
    // 1.5 turns into a height GPUI reports with a fraction. Heights are compared in
    // device pixels, where the window can have the one asked for.
    let scale = window.scale_factor();
    let viewport = window.viewport_size();
    let device_height = (height.as_f32() * scale).ceil();
    if device_height == (viewport.height.as_f32() * scale).round() {
        return;
    }
    #[cfg(target_os = "windows")]
    if cx
        .try_global::<Shell>()
        .is_some_and(|shell| shell.popover_grows_up)
    {
        crate::tray::grow_popover_up(window, device_height as i32, cx);
        return;
    }
    #[cfg(not(target_os = "windows"))]
    let _ = cx;
    window.resize(size(viewport.width, px(device_height / scale)));
}

/// Whether starting the app opens its window as well as adding the item.
///
/// On macOS the window opens while the app has no access to Bluetooth, to say what the
/// app does and to ask for that access where the user is looking. With access the app
/// has devices to show in its popover, and it starts in the menu bar alone.
///
/// On Windows the window always opens. Windows puts a new icon among the hidden ones,
/// where a launch that showed nothing else would look like no launch at all.
pub(crate) fn opens_window_at_launch(authorization: BluetoothAuthorization) -> bool {
    cfg!(target_os = "windows") || authorization != BluetoothAuthorization::Allowed
}

/// Brings the window to the front, opening it if it is closed.
pub(crate) fn show_window(cx: &mut App) {
    // A request made as the app quits can arrive after the shell is gone.
    if !cx.has_global::<Shell>() {
        return;
    }
    let shell = cx.global_mut::<Shell>();
    // A popover that is still opening closes once it is open.
    shell.popover_dismissed = true;
    if let SingleWindow::Open(popover) = shell.popover {
        let _ = popover.update(cx, |_, window, _| window.remove_window());
    }
    match cx.global::<Shell>().window {
        SingleWindow::Closed => open_window(cx),
        // The window comes to the front once it is open.
        SingleWindow::Opening => {}
        SingleWindow::Open(window) => {
            let _ = window.update(cx, |_, window, _| window.activate_window());
            cx.activate(true);
        }
    }
}

fn open_window(cx: &mut App) {
    cx.global_mut::<Shell>().window = SingleWindow::Opening;
    // The app takes its place in the Dock before the window opens.
    #[cfg(target_os = "macos")]
    update_dock(cx);
    let devices = cx.global::<Shell>().devices.clone();
    let opening = crate::open_device_window(None, Some(devices), cx);
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            // The app can be asked to quit before the window is open.
            if !cx.has_global::<Shell>() {
                return;
            }
            match opened {
                Ok(window) => {
                    cx.global_mut::<Shell>().window = SingleWindow::Open(window);
                    cx.activate(true);
                    // It may have closed before it was recorded as open.
                    forget_closed_windows(cx);
                }
                Err(error) => {
                    // The item stays, and the window can be asked for again.
                    let _ = writeln!(io::stderr(), "cannot open the window: {error:#}");
                    #[cfg(target_os = "windows")]
                    crate::failure::report_window(
                        crate::failure::WINDOW_FAILED,
                        format_args!("{error:#}"),
                    );
                    cx.global_mut::<Shell>().window = SingleWindow::Closed;
                    #[cfg(target_os = "macos")]
                    update_dock(cx);
                }
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use bluebabel_rfcomm::BluetoothAuthorization;

    use super::opens_window_at_launch;

    #[cfg(target_os = "macos")]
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

    #[cfg(target_os = "windows")]
    #[test]
    fn the_window_opens_at_every_launch() {
        assert!(opens_window_at_launch(BluetoothAuthorization::Allowed));
    }
}
