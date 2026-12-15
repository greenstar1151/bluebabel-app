//! Components for GPUI that follow Material 3 Expressive shape and motion
//! with a monochrome, neutral colour scheme.
//!
//! Behaviour (focus, keyboard, accessibility roles) comes from `gpui-base`;
//! this crate owns appearance. Colours, shape, type and motion are read from
//! [`Theme`], which wraps the plain-data tokens.
//! `use bluebabel_ui::prelude::*` brings the components into scope.
//!
//! # Starting up
//!
//! An application depends on GPUI and `gpui-base` itself, at the versions
//! this crate is built against, and at startup calls `gpui_base::init` and
//! [`init`] (or [`Theme::set`] with tokens of its own). Each window's root
//! view is a `gpui_base::Root`, which is what makes Tab move focus between
//! controls. Tab travels from the focused element, so one element of a
//! window, typically its outermost, tracks a focus handle that is given
//! focus when the window opens; in a window where nothing has focus, Tab
//! does nothing.
//!
//! # Values
//!
//! The caller owns selections and settings and receives requested changes
//! through callbacks. [`SearchState`] retains editing history and selection.
//! Menus, popovers and tooltips manage their own visibility and focus.
//!
//! # Size
//!
//! A control is as wide as its content unless it is asked to fill its
//! container with `full_width()`. Rows, search fields, sliders and virtual
//! lists fill the available width. Every interactive control is at least 44 px in both
//! directions where it responds to the pointer, also where its visible
//! container is smaller.
//!
//! # Focus outline
//!
//! Keyboard focus is shown by an outline around the focused control's
//! container. It is painted outside the container, with a gap, and takes no
//! part in layout, so showing it moves nothing. Where the container is as
//! large as the control, as for a regular [`Button`], a [`ButtonGroup`]
//! segment or the track end of a [`Switch`], the outline lies outside the
//! control's box by the outline's offset plus its width: 6 px with the
//! default tokens. A container that clips its content, such as one with
//! hidden overflow or a scrolling area, must leave that much room around
//! such a control, or the outline is cut off.
//!
//! The outline shows while the keyboard was the last input: focus that
//! follows a click has none, and neither has focus the application moves
//! after a click, until a key is pressed.

mod battery;
mod button;
mod button_group;
mod feedback;
mod filter_chip;
mod interaction;
mod list_item;
mod loading_indicator;
mod menu;
mod motion;
mod popover;
mod scroll_area;
mod search_field;
mod select;
mod setting_row;
mod slider;
mod split_button;
mod surface;
mod switch;
#[cfg(test)]
mod testing;
mod text;
mod theme;
mod toolbar;
mod tooltip;
mod virtual_list;

pub use bluebabel_ui_tokens as tokens;

pub use battery::{Battery, BatteryReading, BatteryResolution, BatteryRow};
pub use button::{Button, ButtonVariant};
pub use button_group::{ButtonGroup, Segment, SegmentWidth};
pub use feedback::{ConfirmDialog, Snackbar};
pub use filter_chip::FilterChip;
pub use list_item::ListItem;
pub use loading_indicator::{IndicatorSize, LoadingIndicator};
pub use menu::{Menu, MenuItem};
pub use popover::Popover;
pub use scroll_area::ScrollArea;
pub use search_field::{SearchEvent, SearchField, SearchState};
pub use select::{Select, SelectOption};
pub use setting_row::SettingRow;
pub use slider::Slider;
pub use split_button::SplitButton;
pub use surface::Surface;
pub use switch::Switch;
pub use text::{Text, TextRole, TextWeight};
pub use theme::{
    ActiveTheme, Appearance, ControlSize, Palette, Radius, Space, Theme, color, init, mix,
};
pub use toolbar::Toolbar;
pub use tooltip::Tooltip;
pub use virtual_list::VirtualList;

/// The names an application needs to build an interface from the components.
///
/// GPUI also exports `Menu`, `MenuItem`, `Surface` and `Text`. When using
/// both glob imports, explicitly import the component names the module uses.
///
/// ```rust
/// use bluebabel_ui::prelude::*;
/// use bluebabel_ui::{Menu, MenuItem, Surface, Text};
/// use gpui::*;
///
/// let menu = Menu::new("actions", "Actions").item(MenuItem::new("refresh", "Refresh"));
/// let panel = Surface::new()
///     .child(Text::title("Devices"))
///     .child(Toolbar::new("commands", "Device commands").child(menu));
/// ```
pub mod prelude {
    pub use crate::{
        ActiveTheme, Appearance, Battery, BatteryReading, BatteryResolution, BatteryRow, Button,
        ButtonGroup, ButtonVariant, ConfirmDialog, ControlSize, FilterChip, IndicatorSize,
        ListItem, LoadingIndicator, Menu, MenuItem, Popover, Radius, ScrollArea, SearchEvent,
        SearchField, SearchState, Segment, SegmentWidth, Select, SelectOption, SettingRow, Slider,
        Snackbar, Space, SplitButton, Surface, Switch, Text, TextRole, TextWeight, Theme, Toolbar,
        Tooltip, VirtualList,
    };
}
