//! A labelled button that opens an anchored menu of commands.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, Entity, FocusHandle, Global, Hsla, InteractiveElement as _,
    IntoElement, KeyBinding, KeyDownEvent, ParentElement as _, PathBuilder, RenderOnce, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, actions,
    canvas, div, prelude::FluentBuilder as _, px, transparent_black,
};
use gpui_base::{DeferredPopover, GlobalState, TestSupportExt as _};

use crate::{Radius, Space, Text, TextWeight, Theme, interaction, popover::AnchoredPanel};

const MENU_CONTEXT: &str = "BlueBabelMenu";
actions!(bluebabel_menu, [LeaveMenu]);

struct MenuKeymap;
impl Global for MenuKeymap {}

impl MenuKeymap {
    fn install(cx: &mut App) {
        if !cx.has_global::<Self>() {
            cx.bind_keys([
                KeyBinding::new("tab", LeaveMenu, Some(MENU_CONTEXT)),
                KeyBinding::new("shift-tab", LeaveMenu, Some(MENU_CONTEXT)),
                KeyBinding::new("escape", gpui_base::actions::Cancel, Some(MENU_CONTEXT)),
            ]);
            cx.set_global(Self);
        }
    }
}

pub(crate) type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A command in a menu. Its id is stable across reordering and unique in the menu.
pub struct MenuItem {
    id: ElementId,
    label: SharedString,
    disabled: bool,
    on_click: Option<ClickHandler>,
}

impl MenuItem {
    /// Creates a command whose visible label also serves as its accessible name.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), label: label.into(), disabled: false, on_click: None }
    }

    /// Keeps the command visible while excluding it from activation and arrow navigation.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Runs after the menu closes, so the action can move focus to another surface.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// An action menu. Enter, Space and Down open on the first available command.
/// Up opens on the last. While open, arrows wrap and Home and End move to the ends.
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    label: SharedString,
    items: Vec<MenuItem>,
    disabled: bool,
    trailing: bool,
}

impl Menu {
    /// Creates a menu with a visible text trigger and a disclosure arrow.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items: Vec::new(),
            disabled: false,
            trailing: false,
        }
    }

    /// Appends a command.
    pub fn item(mut self, item: MenuItem) -> Self {
        self.items.push(item);
        self
    }

    /// Disables the trigger and dismisses an open menu. An empty menu also disables its trigger.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn trailing(mut self) -> Self {
        self.trailing = true;
        self
    }
}

#[derive(Default)]
struct MenuState {
    open: Option<DeferredPopover>,
    scroll: ScrollHandle,
}

#[derive(Clone)]
struct Controls {
    state: Entity<MenuState>,
    trigger: FocusHandle,
    panel: FocusHandle,
    available: Rc<[(usize, FocusHandle)]>,
}

impl Controls {
    fn open(&self, last: bool, window: &mut Window, cx: &mut App) {
        self.state.update(cx, |state, cx| {
            state.open = Some(GlobalState::register_deferred_popover(cx));
            cx.notify();
        });
        self.focus(if last { self.available.last() } else { self.available.first() }, window, cx);
    }

    fn focus(&self, item: Option<&(usize, FocusHandle)>, window: &mut Window, cx: &mut App) {
        if let Some((index, handle)) = item {
            self.state.read(cx).scroll.scroll_to_item(*index);
            handle.focus(window, cx);
        } else {
            self.panel.focus(window, cx);
        }
    }

    fn close(&self, window: &mut Window, cx: &mut App) {
        self.state.update(cx, |state, cx| {
            state.open = None;
            cx.notify();
        });
        self.trigger.focus(window, cx);
    }

    fn navigate(&self, event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let current = self.available.iter().position(|(_, handle)| handle.is_focused(window));
        let len = self.available.len();
        match event.keystroke.key.as_str() {
            "home" => self.focus(self.available.first(), window, cx),
            "end" => self.focus(self.available.last(), window, cx),
            "up" | "down" if len > 0 => {
                let next = if event.keystroke.key == "up" {
                    current.filter(|i| *i > 0).map_or(len - 1, |i| i - 1)
                } else {
                    current.map_or(0, |i| (i + 1) % len)
                };
                self.focus(self.available.get(next), window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActionPart {
    Standalone,
    Leading,
    Trailing,
}

pub(crate) fn action_button(
    id: ElementId,
    label: SharedString,
    focus: &FocusHandle,
    disabled: bool,
    part: ActionPart,
    window: &Window,
    cx: &App,
) -> gpui_base::Button {
    let theme = Theme::get(cx);
    let palette = theme.control_palette(disabled);
    let controls = theme.tokens.controls;
    let (fill, ink) = if part == ActionPart::Standalone {
        (palette.accent_surface, palette.on_accent_surface)
    } else {
        (palette.accent, palette.on_accent)
    };
    let hover = interaction::state_layer(fill, ink, theme.tokens.states.hover_layer);
    let pressed = interaction::state_layer(fill, ink, theme.tokens.states.pressed_layer);
    let outer = px(controls.regular.height / 2.);
    let inner = px(theme.tokens.segments.inner_radius);
    gpui_base::Button::new(id)
        .track_focus(focus)
        .accessibility_label(label.clone())
        .disabled(disabled)
        .flex_none()
        .items_center()
        .gap(px(controls.regular.gap))
        .min_h(px(controls.min_target))
        .min_w(px(controls.min_target))
        .rounded_l(if part == ActionPart::Trailing { inner } else { outer })
        .rounded_r(if part == ActionPart::Leading { inner } else { outer })
        .text_color(ink)
        .bg(fill)
        .border(px(controls.focus_outline_width))
        .border_color(transparent_black())
        .when(!disabled, |button| {
            button.cursor_pointer().hover(|s| s.bg(hover)).active(|s| s.bg(pressed))
        })
        .when(!disabled && interaction::focus_visible(focus, window), |button| {
            button.border_color(ink)
        })
        .when(part != ActionPart::Trailing, |button| {
            button
                .px(px(controls.regular.padding))
                .child(Text::label(label).weight(TextWeight::nearest(controls.label_weight)))
        })
        .when(part != ActionPart::Leading, |button| button.child(disclosure(ink)))
}

fn disclosure(ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mut triangle = PathBuilder::fill();
            triangle
                .add_polygon(&[bounds.origin, bounds.top_right(), bounds.bottom_center()], true);
            if let Ok(path) = triangle.build() {
                window.paint_path(path, ink);
            }
        },
    )
    .flex_none()
    .w(px(10.))
    .h(px(5.))
}

impl RenderOnce for Menu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        MenuKeymap::install(cx);
        interaction::debug_assert_named("Menu", &self.id, Some(&self.label));
        let theme = *Theme::get(cx);
        let palette = theme.palette();
        let disabled = self.disabled || self.items.is_empty();
        let state = window.use_keyed_state(interaction::channel(&self.id, "menu"), cx, |_, _| {
            MenuState::default()
        });
        let trigger = interaction::focus_handle(&self.id, window, cx);
        let panel = interaction::focus_handle(&interaction::channel(&self.id, "panel"), window, cx);
        let handles: Vec<_> = window.with_id(self.id.clone(), |window| {
            self.items.iter().map(|item| interaction::focus_handle(&item.id, window, cx)).collect()
        });
        let available = self
            .items
            .iter()
            .zip(&handles)
            .enumerate()
            .filter(|(_, (item, _))| !item.disabled)
            .map(|(index, (_, handle))| (index, handle.clone()))
            .collect();
        let controls = Controls { state, trigger, panel, available };
        let mut open = controls.state.read(cx).open.is_some();
        if open {
            let focus_on_trigger = controls.trigger.is_focused(window);
            let focus_in_panel = controls.panel.is_focused(window)
                || controls.panel.contains_focused(window, cx)
                || handles.iter().any(|handle| handle.is_focused(window));
            if disabled || !(focus_on_trigger || focus_in_panel) {
                controls.state.update(cx, |state, _| state.open = None);
                if disabled && focus_in_panel {
                    controls.trigger.focus(window, cx);
                }
                open = false;
            } else if focus_in_panel
                && !controls.available.iter().any(|(_, handle)| handle.is_focused(window))
            {
                // The focused command may have disappeared or become unavailable.
                controls.focus(controls.available.first(), window, cx);
            }
        }

        let trigger = action_button(
            self.id.clone(),
            self.label.clone(),
            &controls.trigger,
            disabled,
            if self.trailing { ActionPart::Trailing } else { ActionPart::Standalone },
            window,
            cx,
        )
        .aria_expanded(open)
        .on_click({
            let controls = controls.clone();
            move |_, window, cx| {
                if controls.state.read(cx).open.is_some() {
                    controls.close(window, cx);
                } else {
                    controls.open(false, window, cx);
                }
            }
        })
        .when(!disabled, |button| {
            button.on_key_down({
                let controls = controls.clone();
                move |event, window, cx| {
                    if !event.keystroke.modifiers.modified()
                        && matches!(event.keystroke.key.as_str(), "up" | "down")
                    {
                        controls.open(event.keystroke.key == "up", window, cx);
                        cx.stop_propagation();
                    }
                }
            })
        });
        let popup =
            AnchoredPanel::new(interaction::channel(&self.id, "popup"), trigger, window, cx)
                .flex_none()
                .offset(theme.space(Space::ExtraSmall));
        if !open {
            return popup;
        }

        let trigger_bounds = popup.trigger_bounds();
        let scroll = controls.state.read(cx).scroll.clone();
        let available_width = (window.viewport_size().width - px(16.)).max(px(1.));
        let mut panel = div()
            .id("actions")
            .test_support()
            .role(Role::Menu)
            .key_context(MENU_CONTEXT)
            .on_action({
                let controls = controls.clone();
                move |_: &gpui_base::actions::Cancel, window, cx| controls.close(window, cx)
            })
            .on_action({
                let controls = controls.clone();
                move |_: &LeaveMenu, window, cx| {
                    controls.close(window, cx);
                    // Let Root advance from the trigger within the active focus trap.
                    cx.propagate();
                }
            })
            .aria_label(self.label)
            .track_focus(&controls.panel.clone().tab_stop(false))
            .flex()
            .flex_col()
            .min_w(px(160.).min(available_width))
            .max_w(available_width)
            .max_h((window.viewport_size().height - px(16.)).max(px(1.)))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .p(theme.space(Space::ExtraSmall))
            .rounded(theme.radius(Radius::Small))
            .bg(palette.surface)
            .border_1()
            .border_color(palette.outline)
            .shadow_md()
            .on_key_down({
                let controls = controls.clone();
                move |event, window, cx| controls.navigate(event, window, cx)
            })
            .on_mouse_down_out({
                let controls = controls.clone();
                move |event, window, cx| {
                    if !trigger_bounds.contains(event.position) {
                        controls.close(window, cx);
                    }
                }
            });
        for (item, handle) in self.items.into_iter().zip(handles) {
            interaction::debug_assert_named("MenuItem", &item.id, Some(&item.label));
            let palette = theme.control_palette(item.disabled);
            let enabled = !item.disabled;
            let focus_visible = interaction::focus_visible(&handle, window);
            let button = gpui_base::Button::new(item.id)
                .role(Role::MenuItem)
                .accessibility_label(item.label.clone())
                .track_focus(&handle)
                .tab_stop(false)
                .disabled(item.disabled)
                .flex_none()
                .min_h(px(theme.tokens.controls.min_target))
                .justify_start()
                .px(theme.space(Space::Medium))
                .rounded(px(theme.tokens.segments.inner_radius))
                .text_color(palette.on_surface)
                .border(px(theme.tokens.controls.focus_outline_width))
                .border_color(transparent_black())
                .when(enabled, |button| {
                    button.cursor_pointer().hover(|s| s.bg(palette.surface_raised))
                })
                .when(enabled && focus_visible, |button| {
                    button.bg(palette.accent_surface).border_color(palette.on_surface)
                })
                .child(Text::body(item.label).truncate())
                .on_click({
                    let controls = controls.clone();
                    move |event, window, cx| {
                        controls.close(window, cx);
                        if let Some(action) = &item.on_click {
                            action(event, window, cx);
                        }
                        cx.stop_propagation();
                    }
                });
            panel = panel.child(button);
        }
        popup.content(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, SplitButton, Toolbar, testing::Stage};
    use gpui::{Context, Render, TestAppContext, point};

    struct Commands {
        focus: FocusHandle,
        invoked: Vec<&'static str>,
        disable_last: bool,
        disable_first: bool,
    }

    impl Render for Commands {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let menu = SplitButton::new("export", "Export", "Export options")
                .on_click(cx.listener(|view, _, _, cx| {
                    view.invoked.push("primary");
                    cx.notify();
                }))
                .item(MenuItem::new("copy", "Copy summary").disabled(self.disable_first).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.invoked.push("copy");
                        cx.notify();
                    }),
                ))
                .item(MenuItem::new("save", "Save to file").disabled(true))
                .item(MenuItem::new("share", "Share").disabled(self.disable_last).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.invoked.push("share");
                        cx.notify();
                    }),
                ));
            div()
                .id("commands")
                .track_focus(&self.focus)
                .size_full()
                .flex()
                .items_start()
                .child(Toolbar::new("bar", "Recording actions").child(menu))
                .child(Button::new("after").label("Close"))
        }
    }

    fn stage(cx: &mut TestAppContext) -> Stage<'_, Commands> {
        Stage::open(cx, |focus| Commands {
            focus,
            invoked: Vec::new(),
            disable_last: false,
            disable_first: false,
        })
    }

    fn options() -> ElementId {
        interaction::channel(&"export".into(), "options")
    }

    #[gpui::test]
    fn keyboard_distinguishes_the_default_command_from_the_menu(cx: &mut TestAppContext) {
        let mut stage = stage(cx);
        assert_eq!(stage.semantics("bar").role(), Some(Role::Toolbar));
        assert_eq!(stage.semantics("bar").label(), Some("Recording actions"));
        stage.key("tab");
        stage.key("enter");
        assert_eq!(stage.read(|view| view.invoked.clone()), ["primary"]);
        stage.key("right");
        assert_eq!(stage.semantics(options()).focused(), Some(true));
        assert_eq!(stage.semantics(options()).label(), Some("Export options"));
        stage.key("up");
        assert_eq!(stage.semantics(options()).expanded(), Some(true));
        assert_eq!(stage.semantics_of(Role::Menu).label(), Some("Export options"));
        assert_eq!(stage.semantics("share").focused(), Some(true));
        assert_eq!(stage.semantics("save").disabled(), Some(true));
        stage.key("down");
        assert_eq!(stage.semantics("copy").focused(), Some(true));
        stage.key("down");
        assert_eq!(stage.semantics("share").focused(), Some(true));
        stage.key("home");
        stage.key("end");
        stage.key("space");
        assert_eq!(stage.read(|view| view.invoked.clone()), ["primary", "share"]);
        assert_eq!(stage.semantics(options()).expanded(), Some(false));
        assert_eq!(stage.semantics(options()).focused(), Some(true));
    }

    #[gpui::test]
    fn the_menu_keeps_focus_when_its_commands_become_unavailable(cx: &mut TestAppContext) {
        let mut stage = stage(cx);
        stage.key("tab");
        stage.key("right");
        stage.key("up");
        stage.change(|view| view.disable_last = true);
        assert_eq!(stage.semantics("copy").focused(), Some(true));
        stage.change(|view| view.disable_first = true);
        assert_eq!(stage.semantics_of(Role::Menu).focused(), Some(true));
        stage.key("escape");
        stage.key("enter");
        assert_eq!(stage.semantics_of(Role::Menu).focused(), Some(true));
        stage.key("escape");
        assert_eq!(stage.semantics(options()).focused(), Some(true));
        assert!(stage.read(|view| view.invoked.is_empty()));
    }

    #[gpui::test]
    fn escape_tab_and_pointer_dismiss_without_running_an_action(cx: &mut TestAppContext) {
        let mut stage = stage(cx);
        stage.key("tab");
        stage.key("right");
        stage.key("enter");
        assert_eq!(stage.semantics("copy").focused(), Some(true));
        stage.key("escape");
        assert_eq!(stage.semantics(options()).focused(), Some(true));
        assert_eq!(stage.semantics(options()).expanded(), Some(false));
        stage.key("down");
        stage.key("tab");
        assert_eq!(stage.semantics("after").focused(), Some(true));
        assert_eq!(stage.semantics(options()).expanded(), Some(false));
        stage.key("shift-tab");
        stage.key("up");
        stage.key("shift-tab");
        assert_eq!(stage.semantics("export").focused(), Some(true));
        assert_eq!(stage.semantics(options()).expanded(), Some(false));
        let trigger = stage.semantics(options()).bounds().center();
        stage.click(trigger);
        assert_eq!(stage.semantics(options()).expanded(), Some(true));
        stage.click(trigger);
        assert_eq!(stage.semantics(options()).expanded(), Some(false));
        stage.click(trigger);
        stage.click(point(px(10.), px(400.)));
        assert_eq!(stage.semantics(options()).expanded(), Some(false));
        assert!(stage.read(|view| view.invoked.is_empty()));
    }
}
