//! The menu bar item and the screen geometry its popover hangs from.
//!
//! This module talks to AppKit only. AppKit runs the item's action from its own event
//! dispatch, where GPUI's `App` can already be borrowed further up the stack, so the
//! action does nothing but put the click on a channel for a GPUI task to take.

use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSImage, NSScreen, NSStatusBar, NSStatusItem, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSRect, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// `NSSquareStatusItemLength`: as wide as the menu bar is thick.
const SQUARE_LENGTH: f64 = -2.0;

struct ClickTargetIvars {
    clicks: async_channel::Sender<Instant>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and the class has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "BlueBabelMenuBarClickTarget"]
    #[ivars = ClickTargetIvars]
    struct ClickTarget;

    impl ClickTarget {
        #[unsafe(method(menuBarItemClicked:))]
        fn menu_bar_item_clicked(&self, _sender: Option<&AnyObject>) {
            let _ = self.ivars().clicks.try_send(Instant::now());
        }
    }

    unsafe impl NSObjectProtocol for ClickTarget {}
);

impl ClickTarget {
    fn new(clicks: async_channel::Sender<Instant>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ClickTargetIvars { clicks });
        // SAFETY: `init` is the designated initializer of NSObject.
        unsafe { msg_send![super(this), init] }
    }
}

pub(crate) struct MenuBarItem {
    item: Retained<NSStatusItem>,
    // The button holds its target weakly.
    _target: Retained<ClickTarget>,
}

/// Where the item sits, in AppKit's global coordinates: the origin is the lower left
/// corner of the primary display and y grows upwards.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Anchor {
    /// The horizontal centre of the item.
    pub center_x: f64,
    /// The edge a popover hangs from.
    pub bottom: f64,
    /// The whole screen that holds the item.
    pub screen: NSRect,
    /// The lower edge of the area that screen leaves to windows.
    pub floor: f64,
    /// The `CGDirectDisplayID` of that screen.
    pub display: u32,
}

impl MenuBarItem {
    /// Adds the item to the menu bar. Each click sends the time it happened.
    pub(crate) fn new(
        label: &str,
        clicks: async_channel::Sender<Instant>,
        mtm: MainThreadMarker,
    ) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(SQUARE_LENGTH);
        let target = ClickTarget::new(clicks, mtm);
        if let Some(button) = item.button(mtm) {
            let label = NSString::from_str(label);
            match NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str("headphones"),
                Some(&label),
            ) {
                Some(image) => {
                    // A template image takes the menu bar's light or dark tint.
                    image.setTemplate(true);
                    button.setImage(Some(&image));
                }
                None => button.setTitle(&label),
            }
            button.setToolTip(Some(&label));
            // SAFETY: the target outlives the button, and the selector takes one object.
            unsafe {
                button.setTarget(Some(&target));
                button.setAction(Some(sel!(menuBarItemClicked:)));
            }
        }
        Self {
            item,
            _target: target,
        }
    }

    /// `None` while the item is not on a screen, as when the menu bar has no room for it.
    pub(crate) fn anchor(&self, mtm: MainThreadMarker) -> Option<Anchor> {
        let window = self.item.button(mtm)?.window()?;
        let screen = window.screen()?;
        let item = window.frame();
        let frame = screen.frame();
        let visible = screen.visibleFrame();
        // The item's window is as tall as the tallest menu bar among the displays and
        // is centred on shorter bars, so its own lower edge can lie below the bar. A
        // hidden menu bar leaves the visible area at the top of the screen.
        let menu_bar_bottom = visible.origin.y + visible.size.height;
        let bottom = if menu_bar_bottom < frame.origin.y + frame.size.height {
            item.origin.y.max(menu_bar_bottom)
        } else {
            item.origin.y
        };
        Some(Anchor {
            center_x: item.origin.x + item.size.width / 2.,
            bottom,
            screen: frame,
            floor: visible.origin.y,
            display: display_id(&screen)?,
        })
    }
}

impl Drop for MenuBarItem {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

fn display_id(screen: &NSScreen) -> Option<u32> {
    let description = screen.deviceDescription();
    // SAFETY: the description is a dictionary, and its screen number is an NSNumber.
    unsafe {
        let number: *mut AnyObject =
            msg_send![&*description, objectForKey: &*NSString::from_str("NSScreenNumber")];
        if number.is_null() {
            return None;
        }
        Some(msg_send![number, unsignedIntValue])
    }
}

/// Removes the title bar GPUI gives every macOS window and keeps the shadow, so the
/// window is only what its content draws.
pub(crate) fn make_borderless(window: &impl HasWindowHandle) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: GPUI reports its live content view, and windows are used on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    if let Some(window) = view.window() {
        set_borderless(&window);
    }
}

fn set_borderless(window: &NSWindow) {
    window.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
    window.setHasShadow(true);
    window.invalidateShadow();
}
