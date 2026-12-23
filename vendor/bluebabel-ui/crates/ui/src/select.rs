//! A single-choice, anchored listbox with a caller-owned value.

use std::rc::Rc;

use gpui::{
    App, Context, Corners, ElementId, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder as _, px,
    transparent_black,
};
use gpui_base::{
    DeferredPopover, GlobalState,
    actions::{Confirm, SelectDown, SelectUp},
};

use crate::{
    ListItem, Radius, Space, Text, Theme, interaction,
    popover::{AnchoredPanel, popup_surface},
};

/// A value and its readable name. Each value in a select must be distinct.
#[derive(Clone)]
pub struct SelectOption<T> {
    value: T,
    label: SharedString,
    description: Option<SharedString>,
    disabled: bool,
}

impl<T> SelectOption<T> {
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self { value, label: label.into(), description: None, disabled: false }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

type ChangeHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

/// The caller supplies the committed selection on each render. Opening the
/// list highlights that option (or the first enabled option). Arrow keys and
/// Home/End move the highlight; Enter/Space commit and Escape cancels.
#[derive(IntoElement)]
pub struct Select<T: Clone + PartialEq + 'static> {
    id: ElementId,
    label: SharedString,
    placeholder: SharedString,
    options: Vec<SelectOption<T>>,
    selected: Option<T>,
    disabled: bool,
    width: Pixels,
    full_width: bool,
    focus_handle: Option<FocusHandle>,
    on_change: Option<ChangeHandler<T>>,
}

impl<T: Clone + PartialEq + 'static> Select<T> {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            placeholder: "Choose an option".into(),
            options: vec![],
            selected: None,
            disabled: false,
            width: px(240.),
            full_width: false,
            focus_handle: None,
            on_change: None,
        }
    }

    pub fn options(mut self, options: impl IntoIterator<Item = SelectOption<T>>) -> Self {
        self.options.extend(options);
        self
    }

    pub fn selected(mut self, value: T) -> Self {
        self.selected = Some(value);
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Preferred width of the option list. The list also accommodates the
    /// trigger width and stays within the window.
    pub fn popup_width(mut self, width: Pixels) -> Self {
        self.width = width.max(px(1.));
        self
    }

    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = Some(handle.clone());
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

struct ListState<T> {
    active: Option<T>,
    open: Option<DeferredPopover>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    _blur: Subscription,
}

impl<T: Clone + PartialEq + 'static> ListState<T> {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        // GPUI calls this listener while it draws. A change made during a draw does not
        // request another frame, so the list closes after the draw.
        let blur = cx.on_blur(&focus, window, |_, window, cx| {
            cx.defer_in(window, |state, _, cx| state.close(cx));
        });
        Self { active: None, open: None, focus, scroll: ScrollHandle::new(), _blur: blur }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            self.active = None;
            cx.notify();
        }
    }

    fn highlight(&mut self, index: usize, options: &[SelectOption<T>], cx: &mut Context<Self>) {
        self.active = Some(options[index].value.clone());
        self.scroll.scroll_to_item(index);
        cx.notify();
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for Select<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let options = Rc::new(self.options);
        let enabled = options.iter().position(|option| !option.disabled);
        let selected =
            options.iter().position(|option| Some(&option.value) == self.selected.as_ref());
        let initial = selected.filter(|&i| !options[i].disabled).or(enabled);
        let disabled = self.disabled || initial.is_none();
        let state = window.use_keyed_state((self.id.clone(), "options"), cx, ListState::<T>::new);
        let trigger =
            self.focus_handle.unwrap_or_else(|| interaction::focus_handle(&self.id, window, cx));
        let focus = state.read(cx).focus.clone();
        if disabled && state.read(cx).open.is_some() {
            state.update(cx, |state, cx| state.close(cx));
            if focus.is_focused(window) {
                trigger.focus(window, cx);
            }
        }
        let open = state.read(cx).open.is_some();
        let active = options
            .iter()
            .position(|o| !o.disabled && Some(&o.value) == state.read(cx).active.as_ref())
            .or(initial);
        let value = selected.map(|i| options[i].label.clone()).unwrap_or(self.placeholder);
        let toggle = {
            let state = state.clone();
            let options = options.clone();
            move |open: bool, window: &mut Window, cx: &mut App| {
                state.update(cx, |state, cx| {
                    if open && let Some(i) = initial {
                        state.open = Some(GlobalState::register_deferred_popover(cx));
                        state.highlight(i, &options, cx);
                        state.focus.focus(window, cx);
                    } else {
                        state.close(cx);
                    }
                });
            }
        };
        let palette = theme.control_palette(disabled);
        let height = px(theme.tokens.controls.min_target);
        let radius = theme.radius(Radius::Small);
        let trigger_face = div()
            .id("trigger")
            .relative()
            .flex()
            .min_w(height)
            .h(height)
            .items_center()
            .justify_between()
            .gap(theme.space(Space::Small))
            .px(theme.space(Space::Medium))
            .rounded(radius)
            .border_1()
            .border_color(palette.outline)
            .bg(palette.surface)
            .text_color(palette.on_surface)
            .when(!disabled, |face| {
                face.cursor_pointer().hover(|hover| hover.bg(palette.surface_raised)).on_mouse_down(
                    MouseButton::Left,
                    {
                        let toggle = toggle.clone();
                        let trigger = trigger.clone();
                        move |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            toggle(!open, window, cx);
                            if open {
                                trigger.focus(window, cx);
                            }
                        }
                    },
                )
            })
            .child(div().min_w_0().child(Text::body(value.clone()).truncate()))
            .child(Text::body(if open { "▴" } else { "▾" }).muted())
            .when(!disabled && interaction::focus_visible(&trigger, window), |face| {
                face.child(
                    interaction::focus_outline(None, height, cx).corners(Corners::all(radius)),
                )
            });
        let popup = AnchoredPanel::new((self.id.clone(), "anchor"), trigger_face, window, cx)
            .offset(theme.space(Space::ExtraSmall));
        let mut root = gpui_base::Select::new(self.id)
            .accessibility_label(self.label.clone())
            .accessibility_value(value)
            .focus_handle(&trigger)
            .content_focus_handle(&focus)
            .open(open)
            .disabled(disabled)
            .on_open_change(toggle)
            .when(self.full_width, |root| root.w_full());
        if !open {
            return root.child(popup);
        }

        let active = active.expect("open list has an enabled option");
        let choose = {
            let state = state.clone();
            let trigger = trigger.clone();
            let options = options.clone();
            move |i: usize, window: &mut Window, cx: &mut App| {
                state.update(cx, |state, cx| state.close(cx));
                trigger.focus(window, cx);
                if Some(i) != selected
                    && let Some(change) = &self.on_change
                {
                    change(&options[i].value, window, cx);
                }
            }
        };
        let highlight = {
            let state = state.clone();
            let options = options.clone();
            move |i: usize, cx: &mut App| {
                state.update(cx, |state, cx| state.highlight(i, &options, cx))
            }
        };
        let stepped = {
            let options = options.clone();
            let highlight = highlight.clone();
            move |forward: bool, cx: &mut App| {
                let next = if forward {
                    (active + 1..options.len()).find(|&i| !options[i].disabled)
                } else {
                    (0..active).rev().find(|&i| !options[i].disabled)
                };
                if let Some(i) = next {
                    highlight(i, cx);
                }
            }
        };
        let bounds = popup.trigger_bounds();
        let outer_padding = theme.space(Space::Large) * 2.;
        let max_height = (window.viewport_size().height - outer_padding).clamp(px(1.), px(360.));
        let list = div()
            .id("list")
            .role(Role::ListBox)
            .aria_label(self.label)
            .occlude()
            .track_focus(&focus)
            .max_h(max_height)
            .overflow_y_scroll()
            .track_scroll(&state.read(cx).scroll)
            .on_action({
                let stepped = stepped.clone();
                move |_: &SelectDown, _, cx| stepped(true, cx)
            })
            .on_action(move |_: &SelectUp, _, cx| stepped(false, cx))
            .on_action({
                let choose = choose.clone();
                move |_: &Confirm, window, cx| choose(active, window, cx)
            })
            .on_key_down({
                let options = options.clone();
                move |event, _, cx| {
                    let index = match event.keystroke.key.as_str() {
                        "home" => options.iter().position(|o| !o.disabled),
                        "end" => options.iter().rposition(|o| !o.disabled),
                        _ => return,
                    };
                    if let Some(i) = index {
                        highlight(i, cx);
                    }
                    cx.stop_propagation();
                }
            })
            .children(options.iter().enumerate().map(|(i, option)| {
                let row_palette = theme.control_palette(option.disabled);
                let row = ListItem::new("content", option.label.clone())
                    .when_some(option.description.clone(), |row, text| row.description(text))
                    .when(Some(i) == selected, |row| row.trailing(Text::body("✓")));
                gpui_base::Button::new(("option", i))
                    .role(Role::ListBoxOption)
                    .accessibility_label(option.label.clone())
                    .aria_selected(Some(i) == selected)
                    .when_some(option.description.clone(), |el, description| {
                        el.aria_description(description)
                    })
                    .when(i == active, |el| el.aria_active_descendant())
                    .disabled(option.disabled)
                    .focusable(false)
                    .w_full()
                    .min_w_0()
                    .px(theme.space(Space::Small))
                    .rounded(radius)
                    .border_1()
                    .border_color(if i == active {
                        palette.on_surface
                    } else {
                        transparent_black()
                    })
                    .text_color(row_palette.on_surface)
                    .when(Some(i) == selected, |el| el.bg(row_palette.accent_surface))
                    .when(!option.disabled, |el| {
                        el.cursor_pointer().hover(|s| s.bg(palette.surface_raised))
                    })
                    .on_click({
                        let choose = choose.clone();
                        move |_, window, cx| choose(i, window, cx)
                    })
                    .child(row)
            }));
        let surface = popup_surface(window, cx, self.width.max(bounds.width())).child(list);
        root = root.child(
            popup.content(
                div()
                    .id("panel")
                    .occlude()
                    .on_mouse_down_out(move |event, window, cx| {
                        if !bounds.contains(event.position) {
                            state.update(cx, |state, cx| state.close(cx));
                            if focus.is_focused(window) {
                                trigger.focus(window, cx);
                            }
                        }
                    })
                    .child(surface),
            ),
        );
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, testing::Stage};
    use gpui::{Render, TestAppContext, point};

    struct Harness {
        focus: FocusHandle,
        selected: usize,
        changes: usize,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.focus)
                .size_full()
                .p(px(40.))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(12.))
                .child(
                    Select::new("device", "Device")
                        .selected(self.selected)
                        .options([
                            SelectOption::new(0, "First"),
                            SelectOption::new(1, "Unavailable").disabled(true),
                            SelectOption::new(2, "Last"),
                        ])
                        .on_change(cx.listener(|view, &value, _, cx| {
                            view.selected = value;
                            view.changes += 1;
                            cx.notify();
                        })),
                )
                .child(Button::new("after").label("After"))
        }
    }

    #[gpui::test]
    fn keyboard_selection_skips_unavailable_options_and_restores_focus(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Harness { focus, selected: 0, changes: 0 });
        stage.key("tab");
        stage.key("space");
        assert_eq!(stage.semantics("device").expanded(), Some(true));
        assert_eq!(stage.semantics(("option", 1usize)).disabled(), Some(true));
        stage.key("down");
        stage.key("enter");
        assert_eq!(stage.read(|h| (h.selected, h.changes)), (2, 1));
        assert_eq!(stage.semantics("device").focused(), Some(true));
        stage.key("enter");
        stage.key("home");
        stage.key("escape");
        assert_eq!(stage.read(|h| (h.selected, h.changes)), (2, 1));
        assert_eq!(stage.semantics("device").focused(), Some(true));
        stage.key("space");
        stage.key("home");
        stage.key("space");
        assert_eq!(stage.read(|h| h.selected), 0);
    }

    #[gpui::test]
    fn pointer_can_toggle_dismiss_and_choose(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Harness { focus, selected: 0, changes: 0 });
        let trigger = stage.semantics("device").bounds().center();
        stage.click(trigger);
        assert_eq!(stage.semantics("device").expanded(), Some(true));
        stage.click(trigger);
        assert_eq!(stage.semantics("device").expanded(), Some(false));
        stage.click(trigger);
        stage.click(point(px(10.), px(10.)));
        assert_eq!(stage.semantics("device").expanded(), Some(false));
        assert_eq!(stage.read(|h| h.changes), 0);
        stage.click(trigger);
        let option = stage.semantics(("option", 2usize)).bounds().center();
        stage.click(option);
        assert_eq!(stage.read(|h| (h.selected, h.changes)), (2, 1));
        assert_eq!(stage.semantics("device").focused(), Some(true));
    }

    #[gpui::test]
    fn the_list_closes_with_the_focus_without_another_event(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Harness { focus, selected: 0, changes: 0 });
        stage.key("tab");
        stage.key("space");
        assert_eq!(stage.semantics("device").expanded(), Some(true));
        stage.key_without_drawing("tab");
        assert_eq!(stage.semantics("device").expanded(), Some(false));
    }
}
