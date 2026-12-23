//! Descriptions for pointer and keyboard users.

use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, ElementId, Entity, FocusHandle,
    InteractiveElement, IntoElement, MouseExitEvent, MouseMoveEvent, ParentElement, Pixels, Point,
    Render, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Subscription, WeakEntity,
    Window, canvas, div, px,
};
use gpui_base::{Placement, TooltipOverlay, TooltipRequest};

use crate::{Radius, Space, Text, Theme, interaction};

/// Shows a description after pointer hover or on keyboard focus within the trigger.
/// Give the same description to the focusable control (for example with
/// [`Button::accessibility_description`](crate::Button::accessibility_description)).
/// The trigger keeps its own accessible name and tab order.
#[derive(IntoElement)]
pub struct Tooltip {
    id: ElementId,
    description: SharedString,
    trigger: AnyElement,
}

impl Tooltip {
    pub fn new(
        id: impl Into<ElementId>,
        description: impl Into<SharedString>,
        trigger: impl IntoElement,
    ) -> Self {
        Self { id: id.into(), description: description.into(), trigger: trigger.into_any_element() }
    }
}

struct Trigger {
    focus: FocusHandle,
    overlay: Entity<TooltipOverlay>,
    /// Kept while the trigger lives, so that GPUI notices when the bubble moves away from
    /// under the pointer.
    bubble: Entity<Bubble>,
    bounds: Option<Bounds<Pixels>>,
    /// GPUI reports the pointer over the trigger. See [`Trigger::hovered`].
    over_trigger: bool,
    over_bubble: bool,
    /// The pointer has moved in the window since it entered.
    pointer_inside: bool,
    /// Where the pointer last was in the window.
    pointer: Point<Pixels>,
    /// The platform said that the pointer was over the window when it last moved.
    window_hovered: bool,
    keyboard: bool,
    dismissed: bool,
    _events: [Subscription; 4],
}

impl Trigger {
    fn new(description: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(false);
        // GPUI calls these listeners while it draws. A change made during a draw does not
        // request another frame, so the description changes after the draw.
        let focus_in = cx.on_focus_in(&focus, window, |_, window, cx| {
            cx.defer_in(window, |this, window, cx| {
                this.keyboard = window.last_input_was_keyboard();
                if this.keyboard {
                    this.dismissed = false;
                    this.show(window, cx);
                }
            });
        });
        let focus_out = cx.on_focus_out(&focus, window, |_, _, window, cx| {
            cx.defer_in(window, |this, window, cx| {
                this.keyboard = false;
                if !this.hovered() && !this.over_bubble {
                    this.hide(cx);
                } else if !this.dismissed {
                    this.show(window, cx);
                }
            });
        });
        let owner = window.window_handle();
        let escape = cx.observe_keystrokes(move |this, event, window, cx| {
            if window.window_handle() == owner && event.keystroke.key == "escape" {
                this.hide(cx);
            }
        });
        // On X11 a window switcher can take the pointer away without an exit event.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.leave(window, cx);
            }
        });
        let trigger = cx.weak_entity();
        Self {
            focus,
            overlay: cx.new(|_| TooltipOverlay::new()),
            bubble: cx.new(|_| Bubble { description, trigger }),
            bounds: None,
            over_trigger: false,
            over_bubble: false,
            pointer_inside: false,
            pointer: window.mouse_position(),
            window_hovered: false,
            keyboard: false,
            dismissed: false,
            _events: [focus_in, focus_out, escape, activation],
        }
    }

    fn show(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bounds) = self.bounds else { return };
        let bubble = self.bubble.clone();
        let request = TooltipRequest::new(bounds, move |_, _| bubble.clone().into())
            .with_placement(Placement::Bottom);
        let request = if self.keyboard { request.with_show_delay(Duration::ZERO) } else { request };
        self.overlay.update(cx, |overlay, cx| overlay.request_show(request, window, cx));
    }

    /// Whether the pointer rests on the trigger. GPUI alone does not tell: it keeps the last
    /// position in the window, and reports a hover there for a pointer that has left.
    fn hovered(&self) -> bool {
        self.over_trigger && self.pointer_inside
    }

    /// Records where the pointer is and lets the description follow it.
    fn point(
        &mut self,
        over_trigger: bool,
        inside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_hovered = self.hovered();
        let was_over_bubble = self.over_bubble;
        self.over_trigger = over_trigger;
        self.pointer_inside = inside;
        self.over_bubble &= inside;
        if self.hovered() && !was_hovered {
            self.dismissed = false;
            self.show(window, cx);
        } else if (was_hovered && !self.hovered()) || (was_over_bubble && !self.over_bubble) {
            self.request_hide(window, cx);
        }
    }

    /// The pointer has left the window.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window_hovered = false;
        self.point(self.over_trigger, false, window, cx);
    }

    /// Hides the description after a moment, unless something still holds it.
    fn request_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.hovered() && !self.over_bubble && !self.keyboard {
            self.overlay.update(cx, |overlay, cx| overlay.request_hide(window, cx));
        }
    }

    /// Shows the description again where the trigger was laid out, or hides it once the
    /// trigger is out of view.
    fn follow_trigger(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bounds.is_none() {
            self.hide(cx);
        } else if !self.dismissed && (self.keyboard || self.hovered()) {
            self.show(window, cx);
        }
    }

    /// Hides the description until the pointer or the keyboard focus comes to the trigger again.
    fn hide(&mut self, cx: &mut App) {
        self.dismissed = true;
        self.keyboard = false;
        self.over_bubble = false;
        self.overlay.update(cx, |overlay, cx| overlay.hide(cx));
    }
}

struct Bubble {
    description: SharedString,
    trigger: WeakEntity<Trigger>,
}

impl Render for Bubble {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let palette = theme.palette();
        let trigger = self.trigger.clone();
        let bubble = gpui_base::Tooltip::new("tooltip-bubble")
            .max_w((window.viewport_size().width - px(16.)).min(px(280.)).max(px(1.)))
            .rounded(theme.radius(Radius::Small))
            .bg(palette.on_surface)
            .px(theme.space(Space::Medium))
            .py(theme.space(Space::Small))
            .child(
                Text::label(self.description.clone())
                    .id("tooltip-description")
                    .color(palette.surface)
                    .wrap(),
            );
        div()
            .id("tooltip-hover")
            .on_hover(move |hovered, window, cx| {
                let _ = trigger.update(cx, |this, cx| {
                    let hovered = *hovered && this.pointer_inside;
                    if this.dismissed || this.over_bubble == hovered {
                        return;
                    }
                    this.over_bubble = hovered;
                    if hovered {
                        this.show(window, cx);
                    } else {
                        this.request_hide(window, cx);
                    }
                });
            })
            .child(bubble)
    }
}

impl RenderOnce for Tooltip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            interaction::channel(&self.id, "tooltip-state"),
            cx,
            |window, cx| Trigger::new(self.description.clone(), window, cx),
        );
        state.update(cx, |state, cx| {
            if state.bubble.read(cx).description != self.description {
                state.bubble.update(cx, |bubble, cx| {
                    bubble.description = self.description;
                    cx.notify();
                });
            }
        });
        let overlay = state.read(cx).overlay.clone();
        let focus = state.read(cx).focus.clone();
        let hit = state.clone();
        let anchor = state.clone();
        let pointer = state.clone();
        div()
            .id(self.id)
            .relative()
            .flex_none()
            .track_focus(&focus)
            .on_hover(move |hovered, window, cx| {
                hit.update(cx, |this, cx| this.point(*hovered, this.pointer_inside, window, cx));
            })
            .capture_any_mouse_down(move |_, _, cx| state.update(cx, |this, cx| this.hide(cx)))
            .child(self.trigger)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        anchor.update(cx, |this, cx| {
                            let visible =
                                bounds.intersects(&window.content_mask().bounds).then_some(bounds);
                            if this.bounds != visible {
                                this.bounds = visible;
                                // After the draw, for the same reason as a change of focus.
                                cx.defer_in(window, Trigger::follow_trigger);
                            }
                        });
                    },
                    move |_, _, window, cx| {
                        // Windows reports no exit. The window only stops being hovered.
                        if pointer.read(cx).window_hovered && !window.is_window_hovered() {
                            pointer.update(cx, |_, cx| cx.defer_in(window, Trigger::leave));
                        }
                        let entered = pointer.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase.bubble() {
                                entered.update(cx, |this, cx| {
                                    this.window_hovered = window.is_window_hovered();
                                    // Linux desktops report a move to the same place when another
                                    // window is activated.
                                    let last = std::mem::replace(&mut this.pointer, event.position);
                                    if !this.pointer_inside && event.position != last {
                                        // After GPUI has reported where the pointer came back.
                                        cx.defer_in(window, |this, window, cx| {
                                            this.point(this.over_trigger, true, window, cx);
                                        });
                                    }
                                });
                            }
                        });
                        window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
                            if phase.bubble() {
                                pointer.update(cx, |this, cx| this.leave(window, cx));
                            }
                        });
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .child(div().absolute().size_0().child(overlay))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Button, ScrollArea,
        testing::{Probe, Stage, measured, probe},
    };
    use gpui::{ScrollDelta, ScrollEvent, ScrollHandle, TestAppContext, point};

    struct Harness {
        focus: FocusHandle,
        bounds: Probe,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.focus).flex().items_start().child(Tooltip::new(
                "hint",
                "A backup copy",
                div().relative().child(probe(&self.bounds)).child(
                    Button::new("save").label("Save").accessibility_description("A backup copy"),
                ),
            ))
        }
    }

    #[gpui::test]
    fn hover_focus_and_escape_show_and_dismiss_the_description(cx: &mut TestAppContext) {
        let bounds = Probe::default();
        let mut stage = Stage::open(cx, |focus| Harness { focus, bounds: bounds.clone() });
        let shown = |stage: &mut Stage<'_, Harness>| {
            stage.text_nodes().iter().any(|(_, s)| s == "A backup copy")
        };
        assert_eq!(stage.semantics("save").description(), Some("A backup copy"));
        stage.move_to(point(px(400.), px(250.)));
        stage.move_to(measured(&bounds).center());
        stage.cx.run_until_parked();
        stage.cx.executor().advance_clock(Duration::from_secs(1));
        stage.cx.run_until_parked();
        assert!(shown(&mut stage));
        let trigger = measured(&bounds);
        stage.move_to(point(trigger.center().x, trigger.bottom() + px(10.)));
        stage.cx.executor().advance_clock(Duration::from_secs(1));
        stage.cx.run_until_parked();
        assert!(shown(&mut stage), "the tooltip stays open while reading it");
        stage.key("escape");
        assert!(!shown(&mut stage));
        stage.move_to(point(px(400.), px(250.)));
        stage.key("tab");
        assert_eq!(stage.semantics("save").focused(), Some(true));
        stage.cx.run_until_parked();
        assert!(shown(&mut stage));
        stage.key("escape");
        assert!(!shown(&mut stage));
    }

    /// Whether the last frame shows a description, without drawing another one. The bubble is
    /// the only thing filled with the text color.
    fn bubble_painted<V: Render + 'static>(stage: &mut Stage<'_, V>) -> bool {
        stage.cx.update(|window, cx| {
            let ink = Theme::get(cx).palette().on_surface;
            window.painted_quads().iter().any(|quad| quad.background.as_solid() == Some(ink))
        })
    }

    struct Two {
        focus: FocusHandle,
        bounds: Probe,
    }

    impl Render for Two {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.focus)
                .flex()
                .items_start()
                .child(Tooltip::new(
                    "hint",
                    "A backup copy",
                    div().relative().child(probe(&self.bounds)).child(
                        Button::new("save")
                            .label("Save")
                            .accessibility_description("A backup copy"),
                    ),
                ))
                .child(Button::new("other").label("Other"))
        }
    }

    #[gpui::test]
    fn the_description_follows_the_keyboard_focus_without_another_event(cx: &mut TestAppContext) {
        let bounds = Probe::default();
        let mut stage = Stage::open(cx, |focus| Two { focus, bounds: bounds.clone() });
        stage.key_without_drawing("tab");
        assert_eq!(stage.semantics("save").focused(), Some(true));
        assert!(bubble_painted(&mut stage));
        stage.key_without_drawing("tab");
        assert_eq!(stage.semantics("other").focused(), Some(true));
        assert!(!bubble_painted(&mut stage));
    }

    #[gpui::test]
    fn a_press_hides_the_description_until_the_pointer_returns(cx: &mut TestAppContext) {
        let bounds = Probe::default();
        let mut stage = Stage::open(cx, |focus| Harness { focus, bounds: bounds.clone() });
        let shown = |stage: &mut Stage<'_, Harness>| {
            stage.cx.executor().advance_clock(Duration::from_secs(1));
            stage.cx.run_until_parked();
            stage.text_nodes().iter().any(|(_, s)| s == "A backup copy")
        };
        stage.move_to(point(px(400.), px(250.)));
        let trigger = measured(&bounds).center();
        stage.move_to(trigger);
        assert!(shown(&mut stage));
        stage.press(trigger);
        assert!(!shown(&mut stage));
        stage.release(trigger);
        stage.move_to(trigger + point(px(1.), px(0.)));
        assert!(!shown(&mut stage), "the pointer has not left since the press");
        stage.move_to(point(px(400.), px(250.)));
        stage.move_to(trigger);
        assert!(shown(&mut stage));
    }

    #[gpui::test]
    fn the_description_goes_when_the_pointer_leaves_the_window(cx: &mut TestAppContext) {
        let bounds = Probe::default();
        let mut stage = Stage::open(cx, |focus| Harness { focus, bounds: bounds.clone() });
        let shown = |stage: &mut Stage<'_, Harness>| {
            // The frame reports a hover at the last position in the window.
            stage.draw();
            stage.cx.executor().advance_clock(Duration::from_secs(1));
            stage.cx.run_until_parked();
            stage.text_nodes().iter().any(|(_, s)| s == "A backup copy")
        };
        let trigger = measured(&bounds).center();
        stage.move_to(point(px(400.), px(250.)));
        stage.move_to(trigger);
        assert!(shown(&mut stage));
        stage.leave();
        assert!(!shown(&mut stage));
        stage.move_to(trigger + point(px(1.), px(0.)));
        assert!(shown(&mut stage), "the pointer came back onto the trigger");
        stage.leave();
        assert!(!shown(&mut stage));
        stage.move_to(point(px(400.), px(250.)));
        assert!(!shown(&mut stage), "the pointer came back beside the trigger");
        // A press that opens another window over the pointer.
        stage.move_to(trigger);
        assert!(shown(&mut stage));
        stage.click(trigger);
        stage.leave();
        assert!(!shown(&mut stage));
    }

    struct Late {
        focus: FocusHandle,
        mounted: bool,
    }

    impl Render for Late {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.focus).size_full().children(self.mounted.then(|| {
                Tooltip::new(
                    "hint",
                    "A backup copy",
                    Button::new("save").label("Save").accessibility_description("A backup copy"),
                )
            }))
        }
    }

    #[gpui::test]
    fn a_trigger_that_appears_waits_for_the_pointer_to_move(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Late { focus, mounted: false });
        let shown = |stage: &mut Stage<'_, Late>| {
            stage.draw();
            stage.cx.executor().advance_clock(Duration::from_secs(1));
            stage.cx.run_until_parked();
            stage.text_nodes().iter().any(|(_, s)| s == "A backup copy")
        };
        let place = point(px(10.), px(10.));
        stage.move_to(place);
        stage.leave();
        stage.change(|late| late.mounted = true);
        assert!(stage.semantics("save").bounds().contains(&place));
        assert!(!shown(&mut stage));
        stage.move_to(place + point(px(1.), px(0.)));
        assert!(shown(&mut stage));
    }

    struct Scrolled(FocusHandle);

    impl Render for Scrolled {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.0).size_full().child(
                ScrollArea::new("scroll")
                    .h(px(200.))
                    .child(Tooltip::new(
                        "hint",
                        "A backup copy",
                        Button::new("save")
                            .label("Save")
                            .accessibility_description("A backup copy"),
                    ))
                    .child(div().h(px(900.)).flex_none()),
            )
        }
    }

    #[gpui::test]
    fn the_description_goes_when_its_trigger_scrolls_out_of_view(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, Scrolled);
        stage.key_without_drawing("tab");
        assert!(bubble_painted(&mut stage));
        stage.cx.simulate_event(ScrollEvent {
            position: point(px(100.), px(100.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-400.))),
            ..Default::default()
        });
        stage.cx.run_until_parked();
        assert!(!bubble_painted(&mut stage));
    }

    /// Whether a description shows once the window has had time to change it.
    fn rests_shown<V: Render + 'static>(stage: &mut Stage<'_, V>) -> bool {
        stage.draw();
        stage.cx.executor().advance_clock(Duration::from_secs(1));
        stage.cx.run_until_parked();
        stage.draw();
        bubble_painted(stage)
    }

    #[gpui::test]
    fn a_dismissed_description_does_not_stay_after_the_next_hover(cx: &mut TestAppContext) {
        let bounds = Probe::default();
        let mut stage = Stage::open(cx, |focus| Harness { focus, bounds: bounds.clone() });
        let trigger = measured(&bounds).center();
        let away = point(px(400.), px(250.));
        for press in [true, false] {
            stage.move_to(away);
            stage.cx.update(|window, cx| window.blur(cx));
            stage.draw();
            stage.key("tab");
            assert!(rests_shown(&mut stage));
            if press {
                stage.move_to(trigger);
                stage.click(trigger);
            } else {
                stage.key("escape");
            }
            assert!(!rests_shown(&mut stage));
            stage.move_to(away);
            stage.move_to(trigger);
            assert!(rests_shown(&mut stage));
            stage.move_to(away);
            assert!(!rests_shown(&mut stage), "press: {press}");
        }
    }

    #[gpui::test]
    fn the_description_goes_when_the_window_is_deactivated(cx: &mut TestAppContext) {
        let bounds = Probe::default();
        let mut stage = Stage::open(cx, |focus| Harness { focus, bounds: bounds.clone() });
        let trigger = measured(&bounds).center();
        stage.move_to(point(px(400.), px(250.)));
        stage.move_to(trigger);
        assert!(rests_shown(&mut stage));
        stage.cx.deactivate_window();
        assert!(!rests_shown(&mut stage));
        stage.move_to(trigger);
        assert!(!rests_shown(&mut stage), "the pointer has not moved");
        stage.move_to(trigger + point(px(1.), px(0.)));
        assert!(rests_shown(&mut stage));
    }

    struct Live {
        focus: FocusHandle,
        scroll: ScrollHandle,
        description: &'static str,
    }

    impl Render for Live {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let hint = |id: &'static str, description: &'static str| {
                Tooltip::new(
                    (id, 0usize),
                    description,
                    Button::new(id).label("Save").accessibility_description(description),
                )
            };
            div().track_focus(&self.focus).size_full().child(
                ScrollArea::new("scroll")
                    .track_scroll(&self.scroll)
                    .h(px(280.))
                    .child(div().h(px(100.)).flex_none())
                    .child(hint("save", self.description))
                    .child(div().h(px(100.)).flex_none())
                    .child(hint("other", "Another"))
                    .child(div().h(px(900.)).flex_none()),
            )
        }
    }

    /// The place of the description the last frame shows.
    fn bubble_center<V: Render + 'static>(stage: &mut Stage<'_, V>) -> Point<Pixels> {
        stage.cx.update(|window, cx| {
            let ink = Theme::get(cx).palette().on_surface;
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let bubble = quads.iter().find(|quad| quad.background.as_solid() == Some(ink));
            let center = bubble.expect("a description").bounds.center();
            point(px(center.x.as_f32() / scale), px(center.y.as_f32() / scale))
        })
    }

    #[gpui::test]
    fn the_description_moves_and_changes_under_the_pointer(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Live {
            focus,
            scroll: ScrollHandle::new(),
            description: "A backup copy",
        });
        stage.key("tab");
        assert!(rests_shown(&mut stage));
        let place = bubble_center(&mut stage);
        stage.move_to(place);
        assert!(rests_shown(&mut stage));

        stage.change(|live| live.description = "The last copy");
        let texts = stage.text_nodes();
        assert!(texts.iter().any(|(_, text)| text == "The last copy"));
        assert!(!texts.iter().any(|(_, text)| text == "A backup copy"));

        // The wheel moves the bubble away from under the pointer.
        stage.cx.simulate_event(ScrollEvent {
            position: place,
            delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
            ..Default::default()
        });
        assert!(rests_shown(&mut stage), "the keyboard focus still holds it");
        assert_ne!(bubble_center(&mut stage), place);
        stage.move_to(point(px(400.), px(20.)));
        stage.key("tab");
        assert_eq!(stage.semantics("other").focused(), Some(true));
        rests_shown(&mut stage);
        let texts = stage.text_nodes();
        assert!(!texts.iter().any(|(_, text)| text == "The last copy"));
    }
}
