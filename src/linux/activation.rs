//! Bringing an open window to the front of a Wayland desktop.
//!
//! A Wayland desktop lets a program raise its window only with a token that comes from
//! something the user did. GPUI asks for a token itself, which a desktop refuses when the
//! user acted outside the app's windows. The tray and a launcher hand the app a token of
//! their own, and this passes it on for the window.

use gpui_kit::Window;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy as _, QueueHandle, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

/// Asks the desktop to bring the window to the front. Returns whether the token could be
/// passed on, which it cannot on X11.
pub(super) fn activate(window: &Window, token: String) -> bool {
    let (Ok(window), Ok(display)) = (
        HasWindowHandle::window_handle(window),
        HasDisplayHandle::display_handle(window),
    ) else {
        return false;
    };
    let (RawWindowHandle::Wayland(window), RawDisplayHandle::Wayland(display)) =
        (window.as_raw(), display.as_raw())
    else {
        return false;
    };
    // SAFETY: GPUI keeps the connection and the window's surface for as long as the window
    // is open, which it is until this function returns. The backend does not close a
    // connection that it did not open.
    let (backend, surface) = unsafe {
        (
            Backend::from_foreign_display(display.display.as_ptr().cast()),
            ObjectId::from_ptr(WlSurface::interface(), window.surface.as_ptr().cast()),
        )
    };
    let connection = Connection::from_backend(backend);
    let Some(surface) = surface
        .ok()
        .and_then(|surface| WlSurface::from_id(&connection, surface).ok())
    else {
        return false;
    };
    // The queue is separate from GPUI's, which keeps the events that belong to it.
    let Ok((globals, queue)) = registry_queue_init::<Globals>(&connection) else {
        return false;
    };
    let Ok(activation) = globals.bind::<XdgActivationV1, _, _>(&queue.handle(), 1..=1, ()) else {
        return false;
    };
    activation.activate(token, &surface);
    activation.destroy();
    connection.flush().is_ok()
}

struct Globals;

impl Dispatch<WlRegistry, GlobalListContents> for Globals {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Globals: XdgActivationV1);
