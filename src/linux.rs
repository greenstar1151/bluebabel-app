//! The app on a Linux desktop: its window, and an icon in the tray of a desktop that has
//! one.
//!
//! The window is the app's main surface. With the icon in the tray the app keeps running
//! after the window closes, and the icon opens the window again. Without a tray nothing
//! on the screen would lead back to the app, so it quits with the window.
//!
//! A tray that goes away while the window is closed does not end the app: GNOME takes the
//! tray down whenever the screen is locked. Starting the app again shows the window of
//! the instance that runs, with or without a tray.

mod activation;
mod instance;
mod tray;

use std::io::{self, Write as _};

use gpui_kit::*;

use crate::devices::Devices;
use crate::single_window::SingleWindow;
pub(crate) use instance::{Claim, Launch};

/// What the desktop asks of the app.
enum Request {
    ShowWindow {
        /// Lets the window come to the front of a Wayland desktop.
        token: Option<String>,
        /// Hears that the app has taken the request. An app that quits drops it.
        taken: Option<async_channel::Sender<()>>,
    },
    Quit,
}

/// What the app has on the session's message bus.
pub(crate) struct Desktop {
    tray: tray::Tray,
    requests: async_channel::Receiver<Request>,
}

struct Shell {
    devices: Entity<Devices>,
    window: SingleWindow,
    /// Goes to the window that is opening once it is open.
    token: Option<String>,
    tray: Option<tray::Tray>,
}

impl Global for Shell {}

/// Opens the window, and adds the icon to the tray. Without a `desktop` the app is its
/// window alone.
pub(crate) fn start(devices: Entity<Devices>, desktop: Option<Desktop>, cx: &mut App) {
    // GPUI would quit the app as its last window closes.
    cx.set_quit_mode(QuitMode::Explicit);
    let (tray, requests) = desktop
        .map(|desktop| (desktop.tray, desktop.requests))
        .unzip();
    if let Some(tray) = tray.clone() {
        cx.background_spawn(async move {
            if let Err(error) = tray.keep_registered().await {
                let _ = writeln!(io::stderr(), "cannot follow the tray: {error}");
            }
        })
        .detach();
    }
    cx.set_global(Shell {
        devices,
        window: SingleWindow::Closed,
        token: None,
        tray,
    });
    cx.on_window_closed(|cx, _| forget_closed_window(cx))
        .detach();
    show_window(None, cx);
    if let Some(requests) = requests {
        cx.spawn(async move |cx| {
            while let Ok(request) = requests.recv().await {
                match request {
                    Request::ShowWindow { token, taken } => {
                        cx.update(|cx| show_window(token, cx));
                        if let Some(taken) = taken {
                            let _ = taken.try_send(());
                        }
                    }
                    Request::Quit => {
                        // Requests that follow are refused, so another launch takes over.
                        cx.update(|cx| cx.quit());
                        return;
                    }
                }
            }
        })
        .detach();
    }
}

/// Brings the window to the front, opening it if it is closed.
fn show_window(token: Option<String>, cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    match shell.window {
        SingleWindow::Closed => {
            shell.token = token;
            open_window(cx);
        }
        SingleWindow::Opening => shell.token = token.or(shell.token.take()),
        SingleWindow::Open(window) => {
            let _ = window.update(cx, |_, window, _| {
                let activated = token.is_some_and(|token| activation::activate(window, token));
                if !activated {
                    window.activate_window();
                }
            });
        }
    }
}

fn open_window(cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    shell.window = SingleWindow::Opening;
    let devices = shell.devices.clone();
    let opening = crate::open_device_window(None, Some(devices), cx);
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| match opened {
            Ok(window) => {
                let shell = cx.global_mut::<Shell>();
                shell.window = SingleWindow::Open(window);
                // Most desktops bring a new window to the front on their own. Others do
                // it for the token. Passing it on waits for an answer from the desktop,
                // so it is left to the first frame. Before that, the wait would let the
                // desktop's first message in ahead of the resize that makes room for the
                // window's shadow, and the window would open too small.
                if let Some(token) = shell.token.take() {
                    let _ = window.update(cx, |_, window, _| {
                        window.on_next_frame(|window, _| {
                            activation::activate(window, token);
                        });
                    });
                }
                // It may have closed before it was recorded as open.
                forget_closed_window(cx);
            }
            Err(error) => {
                let _ = writeln!(io::stderr(), "cannot open the window: {error:#}");
                cx.global_mut::<Shell>().window = SingleWindow::Closed;
                quit_without_tray(cx);
            }
        });
    })
    .detach();
}

fn forget_closed_window(cx: &mut App) {
    let open = cx.windows();
    let shell = cx.global_mut::<Shell>();
    if shell.window.has_closed(&open) {
        shell.window = SingleWindow::Closed;
        quit_without_tray(cx);
    }
}

/// Quits unless the tray shows the icon. The tray is asked each time, because not every
/// desktop tells when its tray goes away.
fn quit_without_tray(cx: &mut App) {
    let Some(tray) = cx.global::<Shell>().tray.clone() else {
        cx.quit();
        return;
    };
    cx.spawn(async move |cx| {
        let shown = tray.is_shown().await;
        cx.update(|cx| {
            // The window may have been asked for again in the meantime.
            if !shown && matches!(cx.global::<Shell>().window, SingleWindow::Closed) {
                cx.quit();
            }
        });
    })
    .detach();
}
