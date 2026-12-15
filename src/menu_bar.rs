//! The menu bar item and the screen geometry its popover hangs from.
//!
//! This module talks to AppKit. AppKit runs the item's action from its own event
//! dispatch, where GPUI's `App` can already be borrowed further up the stack, so the
//! action does nothing but put the click on a channel for a GPUI task to take.

use std::time::Instant;

use gpui_kit::{Bounds, DisplayId, Pixels, point, px, size};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSImage, NSScreen, NSStatusBar, NSStatusItem, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSRect, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::shell::{ItemEvent, Placement};

/// `NSSquareStatusItemLength`: as wide as the menu bar is thick.
const SQUARE_LENGTH: f64 = -2.0;
/// The space between the menu bar and the popover.
const GAP: f32 = 6.;
const SCREEN_MARGIN: f32 = 8.;

struct ClickTargetIvars {
    clicks: async_channel::Sender<ItemEvent>,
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
            let _ = self
                .ivars()
                .clicks
                .try_send(ItemEvent::Clicked(Instant::now()));
        }
    }

    unsafe impl NSObjectProtocol for ClickTarget {}
);

impl ClickTarget {
    fn new(clicks: async_channel::Sender<ItemEvent>, mtm: MainThreadMarker) -> Retained<Self> {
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
struct Anchor {
    /// The horizontal centre of the item.
    center_x: f64,
    /// The edge a popover hangs from.
    bottom: f64,
    /// The whole screen that holds the item.
    screen: NSRect,
    /// The lower edge of the area that screen leaves to windows.
    floor: f64,
    /// The `CGDirectDisplayID` of that screen.
    display: u32,
}

fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("GPUI runs the app on the main thread")
}

impl MenuBarItem {
    /// Adds the item to the menu bar. It reports each click.
    pub(crate) fn new(label: &str, clicks: async_channel::Sender<ItemEvent>) -> Self {
        let mtm = main_thread();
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

    /// Where a popover of the given size opens: under the item, on the item's screen.
    /// `None` while the item is not on a screen, as when the menu bar has no room for it.
    pub(crate) fn popover_placement(&self, width: f32, height: f32) -> Option<Placement> {
        let anchor = self.anchor(main_thread())?;
        let max_height = max_popover_height(anchor, height);
        Some(Placement {
            bounds: popover_bounds(anchor, width, height.min(max_height)),
            display: DisplayId::new(u64::from(anchor.display)),
            max_height: px(max_height),
            grows_up: false,
        })
    }

    fn anchor(&self, mtm: MainThreadMarker) -> Option<Anchor> {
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

/// The space under the menu bar that the screen leaves to a popover. A popover that
/// opens `height` tall keeps at least half of that.
fn max_popover_height(anchor: Anchor, height: f32) -> f32 {
    ((anchor.bottom - anchor.floor) as f32 - GAP - SCREEN_MARGIN).max(height / 2.)
}

/// The bounds GPUI opens the popover with: the origin is the upper left corner of the
/// item's screen and y grows downwards. The popover is centred under the item and kept
/// on the screen.
fn popover_bounds(anchor: Anchor, width: f32, height: f32) -> Bounds<Pixels> {
    let screen_top = anchor.screen.origin.y + anchor.screen.size.height;
    // A fractional origin makes AppKit widen the frame to whole points.
    let x = ((anchor.center_x - anchor.screen.origin.x) as f32 - width / 2.).round();
    let max_x = anchor.screen.size.width as f32 - width - SCREEN_MARGIN;
    let y = (screen_top - anchor.bottom) as f32 + GAP;
    Bounds::new(
        point(px(x.clamp(SCREEN_MARGIN, max_x.max(SCREEN_MARGIN))), px(y)),
        size(px(width), px(height)),
    )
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

#[cfg(test)]
mod tests {
    use gpui_kit::{point, px, size};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    use super::{Anchor, max_popover_height, popover_bounds};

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
        let bounds = popover_bounds(anchor(1920. + 1000.), 340., 300.);
        assert_eq!(bounds.origin, point(px(830.), px(44.)));
        assert_eq!(bounds.size, size(px(340.), px(300.)));
    }

    #[test]
    fn a_popover_stays_on_the_screen_that_holds_its_item() {
        let at_the_right_edge = popover_bounds(anchor(1920. + 1500.), 340., 300.);
        assert_eq!(at_the_right_edge.origin.x, px(1512. - 340. - 8.));
        let at_the_left_edge = popover_bounds(anchor(1920. + 20.), 340., 300.);
        assert_eq!(at_the_left_edge.origin.x, px(8.));
    }

    #[test]
    fn a_popover_is_no_taller_than_the_space_under_the_menu_bar() {
        assert_eq!(max_popover_height(anchor(2000.), 360.), 944. - 6. - 8.);
    }
}
