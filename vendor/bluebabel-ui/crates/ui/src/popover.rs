//! An anchored, non-modal dialog.

use std::{cell::Cell, rc::Rc};

use gpui::{
    Anchor, AnyElement, App, Bounds, Div, ElementId, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, RenderOnce, Role, SharedString, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, canvas, deferred, div, px,
};
use gpui_base::{Align, POPUP_PRIORITY, Placement, PopoverState, Positioner, layer_priority};

use crate::{Button, ButtonVariant, ControlSize, Radius, Space, Surface, Theme, interaction};

/// Last drawn anchor bounds, shared with the outside-press handler so the
/// trigger handles its own dismissal without immediately reopening the panel.
#[derive(Clone, Default)]
pub(crate) struct TriggerBounds(Rc<Cell<Option<Bounds<Pixels>>>>);

impl TriggerBounds {
    pub(crate) fn width(&self) -> Pixels {
        self.0.get().map_or(px(0.), |bounds| bounds.size.width)
    }

    pub(crate) fn contains(&self, point: Point<Pixels>) -> bool {
        self.0.get().is_some_and(|bounds| bounds.contains(&point))
    }
}

/// Anchors an interactive surface to a measured trigger. Side positioning
/// lets the surface flip above a trigger near the bottom of the window and
/// keeps the trigger available to dismiss it.
#[derive(IntoElement)]
pub(crate) struct AnchoredPanel {
    base: Stateful<Div>,
    bounds: TriggerBounds,
    content: Option<AnyElement>,
    anchor: Anchor,
    offset: Pixels,
}

impl AnchoredPanel {
    pub(crate) fn new(
        id: impl Into<ElementId>,
        trigger: impl IntoElement,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let id = id.into();
        let bounds = window
            .use_keyed_state((id.clone(), "bounds"), cx, |_, _| TriggerBounds::default())
            .read(cx)
            .clone();
        Self {
            base: div().id(id).relative().child(trigger),
            bounds,
            content: None,
            anchor: Anchor::TopLeft,
            offset: px(0.),
        }
    }

    pub(crate) fn trigger_bounds(&self) -> TriggerBounds {
        self.bounds.clone()
    }

    pub(crate) fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub(crate) fn offset(mut self, offset: Pixels) -> Self {
        self.offset = offset;
        self
    }

    pub(crate) fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }
}

impl Styled for AnchoredPanel {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for AnchoredPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let view = window.current_view();
        let recorded = self.bounds.0.get();
        let open = self.content.is_some();
        let base = self.base.child(
            canvas(
                move |bounds, _, cx| {
                    if self.bounds.0.replace(Some(bounds)) != Some(bounds) && open {
                        cx.notify(view);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full(),
        );
        let (Some(bounds), Some(content)) = (recorded, self.content) else { return base };
        let (placement, align) = match self.anchor {
            Anchor::TopLeft => (Placement::Bottom, Align::Start),
            Anchor::TopCenter => (Placement::Bottom, Align::Center),
            Anchor::TopRight => (Placement::Bottom, Align::End),
            Anchor::BottomLeft => (Placement::Top, Align::Start),
            Anchor::BottomCenter => (Placement::Top, Align::Center),
            Anchor::BottomRight => (Placement::Top, Align::End),
            Anchor::LeftCenter => (Placement::Right, Align::Center),
            Anchor::RightCenter => (Placement::Left, Align::Center),
        };
        base.child(
            deferred(
                Positioner::side(bounds)
                    .placement(placement)
                    .align(align)
                    .offset(self.offset)
                    .margin(Theme::get(cx).space(Space::Small))
                    .occlude()
                    .child(content),
            )
            // Above the dialog that holds the trigger, when there is one.
            .with_priority(layer_priority(POPUP_PRIORITY)),
        )
    }
}

pub(crate) fn popup_surface(window: &Window, cx: &App, width: Pixels) -> Surface {
    let margin = Theme::get(cx).space(Space::Large);
    Surface::floating()
        .radius(Radius::Medium)
        .padding(Space::Small)
        .w(width.min((window.viewport_size().width - margin).max(px(1.))))
}

/// A named button that opens a floating dialog. Escape, activating the
/// trigger again or pressing outside the dialog dismisses it. Content is
/// scoped to the open dialog and can contain independent interactive controls.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    label: SharedString,
    content: AnyElement,
    anchor: Anchor,
    width: Pixels,
}

impl Popover {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        content: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            content: content.into_any_element(),
            anchor: Anchor::TopLeft,
            width: px(256.),
        }
    }

    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = width.max(px(1.));
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let trigger = interaction::focus_handle(&self.id, window, cx);
        let state = window.use_keyed_state((self.id.clone(), "popover"), cx, |_, cx| {
            PopoverState::new(false, cx)
        });
        let open = state.read(cx).is_open();
        let dialog_focus = state.focus_handle(cx);
        let button = Button::new((self.id.clone(), "trigger"))
            .label(self.label.clone())
            .expanded(open)
            .size(ControlSize::Compact)
            .variant(ButtonVariant::Tonal)
            .track_focus(&trigger)
            .on_click({
                let state = state.clone();
                move |_, window, cx| {
                    state.update(cx, |state, cx| {
                        if state.is_open() {
                            state.dismiss(window, cx);
                        } else {
                            trigger.focus(window, cx);
                            state.show(window, cx);
                        }
                    });
                }
            });
        let gap = Theme::get(cx).space(Space::ExtraSmall);
        let popup = AnchoredPanel::new(self.id, button, window, cx).anchor(self.anchor).offset(gap);
        if !open {
            return popup;
        }
        let bounds = popup.trigger_bounds();
        let max_height = (window.viewport_size().height - gap * 4.).max(px(1.));
        let surface = popup_surface(window, cx, self.width).child(
            div()
                .id("scroll")
                .overflow_y_scroll()
                .max_h((max_height - gap * 4.).max(px(1.)))
                .child(self.content),
        );
        popup.content(
            div()
                .id("dialog")
                .role(Role::Dialog)
                .aria_label(self.label)
                .occlude()
                .tab_group()
                .track_focus(&dialog_focus)
                .key_context("PopoverContent")
                // A gpui-base dialog around the popover confirms on an Enter
                // that nothing has claimed.
                .on_key_down(|event, window, _| {
                    let keystroke = &event.keystroke;
                    if keystroke.key == "enter" && !keystroke.modifiers.modified() {
                        window.prevent_default();
                    }
                })
                .on_action(window.listener_for(&state, PopoverState::on_action_cancel))
                .on_mouse_down_out(move |event, window, cx| {
                    if !bounds.contains(event.position) {
                        state.update(cx, |state, cx| state.dismiss(window, cx));
                    }
                })
                .child(surface),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Stage;
    use gpui::{Context, FocusHandle, Render, TestAppContext};

    struct Harness {
        focus: FocusHandle,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.focus)
                .size_full()
                .flex()
                .justify_end()
                .items_end()
                .child(Popover::new("details", "Details", Button::new("nested").label("Contents")))
        }
    }

    #[gpui::test]
    fn edge_popover_keeps_content_in_the_window_and_restores_focus(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Harness { focus });
        stage.key("tab");
        stage.key("enter");
        let content = stage.semantics("nested").bounds();
        let viewport = stage.cx.update(|window, _| window.viewport_size());
        assert!(content.top() >= px(0.) && content.bottom() <= viewport.height);
        assert!(content.left() >= px(0.) && content.right() <= viewport.width);
        stage.key("escape");
        let trigger = (ElementId::from("details"), "trigger");
        assert_eq!(stage.semantics(trigger.clone()).focused(), Some(true));
        assert_eq!(stage.semantics(trigger.clone()).expanded(), Some(false));
        let point = stage.semantics(trigger.clone()).bounds().center();
        stage.click(point);
        stage.click(point);
        let opened = stage.cx.update(|_, cx| gpui_base::GlobalState::is_in_deferred_context(cx));
        assert!(!opened);
    }

    const BACKDROP: gpui::Hsla = gpui::Hsla { h: 0.66, s: 1.0, l: 0.5, a: 1.0 };

    /// A gpui-base dialog with a popover in it.
    struct InDialog {
        focus: FocusHandle,
        dialog: FocusHandle,
        pressed: Rc<Cell<usize>>,
        closed: Rc<Cell<bool>>,
    }

    impl Render for InDialog {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (pressed, closed) = (self.pressed.clone(), self.closed.clone());
            let nested = Button::new("nested")
                .label("Contents")
                .on_click(move |_, _, _| pressed.set(pressed.get() + 1));
            div().track_focus(&self.focus).size_full().child(
                gpui_base::Dialog::new(cx)
                    .focus_handle(self.dialog.clone())
                    .on_open_change(move |open, _, _, _| closed.set(!open))
                    .backdrop(div().size_full().occlude().bg(BACKDROP))
                    .popup(
                        gpui_base::DialogPopup::new()
                            .child(Popover::new("details", "Details", nested)),
                    ),
            )
        }
    }

    #[gpui::test]
    fn a_popover_in_a_dialog_opens_above_it_and_keeps_enter(cx: &mut TestAppContext) {
        let dialog = cx.update(|cx| cx.focus_handle());
        let (pressed, closed) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
        let mut stage = Stage::open(cx, |focus| InDialog {
            focus,
            dialog: dialog.clone(),
            pressed: pressed.clone(),
            closed: closed.clone(),
        });
        stage.cx.update(|window, cx| dialog.focus(window, cx));
        stage.draw();
        let trigger = stage.semantics((ElementId::from("details"), "trigger")).bounds().center();
        stage.click(trigger);
        let nested = stage.semantics("nested").bounds().center();
        let on_top = stage.cx.update(|window, _| {
            let point = nested.scale(window.scale_factor());
            let mut quads = window.painted_quads();
            quads.retain(|quad| quad.bounds.contains(&point));
            quads.pop().and_then(|quad| quad.background.as_solid())
        });
        assert_ne!(on_top, Some(BACKDROP));
        stage.click(nested);
        assert_eq!(pressed.get(), 1);

        // Nothing in the popover acts on Enter while the popover itself has
        // focus, and the dialog must not take the key for its own.
        stage.click(trigger);
        stage.click(trigger);
        stage.key("enter");
        assert!(!closed.get());
        assert_eq!(pressed.get(), 1);
        stage.semantics("nested");
    }
}
