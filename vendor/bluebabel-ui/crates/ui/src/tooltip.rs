//! Descriptions for pointer and keyboard users.

use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, ElementId, Entity, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, canvas, div, px,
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
    description: SharedString,
    bounds: Option<Bounds<Pixels>>,
    hovered: bool,
    over_bubble: bool,
    keyboard: bool,
    dismissed: bool,
    _events: [Subscription; 3],
}

impl Trigger {
    fn new(description: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(false);
        let focus_in = cx.on_focus_in(&focus, window, |this, window, cx| {
            this.keyboard = window.last_input_was_keyboard();
            if this.keyboard {
                this.dismissed = false;
                this.show(window, cx);
            }
        });
        let focus_out = cx.on_focus_out(&focus, window, |this, _, window, cx| {
            this.keyboard = false;
            if !this.hovered && !this.over_bubble {
                this.hide(cx);
            } else if !this.dismissed {
                this.show(window, cx);
            }
        });
        let owner = window.window_handle();
        let escape = cx.observe_keystrokes(move |this, event, window, cx| {
            if window.window_handle() == owner && event.keystroke.key == "escape" {
                this.hide(cx);
            }
        });
        Self {
            focus,
            overlay: cx.new(|_| TooltipOverlay::new()),
            description,
            bounds: None,
            hovered: false,
            over_bubble: false,
            keyboard: false,
            dismissed: false,
            _events: [focus_in, focus_out, escape],
        }
    }

    fn show(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bounds) = self.bounds else { return };
        let trigger = cx.weak_entity();
        let bubble = cx.new(|_| Bubble { description: self.description.clone(), trigger });
        let request = TooltipRequest::new(bounds, move |_, _| bubble.clone().into())
            .with_placement(Placement::Bottom);
        let request = if self.keyboard { request.with_show_delay(Duration::ZERO) } else { request };
        self.overlay.update(cx, |overlay, cx| overlay.request_show(request, window, cx));
    }

    fn hide(&mut self, cx: &mut App) {
        self.dismissed = true;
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
                    if this.dismissed || this.over_bubble == *hovered {
                        return;
                    }
                    this.over_bubble = *hovered;
                    if *hovered {
                        this.show(window, cx);
                    } else if !this.hovered && !this.keyboard {
                        this.overlay.update(cx, |overlay, cx| overlay.request_hide(window, cx));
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
            if state.description != self.description {
                state.description = self.description;
                if !state.dismissed && (state.keyboard || state.hovered) {
                    state.show(window, cx);
                }
            }
        });
        let overlay = state.read(cx).overlay.clone();
        let focus = state.read(cx).focus.clone();
        let hit = state.clone();
        let anchor = state.clone();
        div()
            .id(self.id)
            .relative()
            .flex_none()
            .track_focus(&focus)
            .on_hover(move |hovered, window, cx| {
                hit.update(cx, |this, cx| {
                    this.hovered = *hovered;
                    if *hovered {
                        this.dismissed = false;
                        this.show(window, cx);
                    } else if !this.keyboard && !this.over_bubble {
                        this.overlay.update(cx, |overlay, cx| overlay.request_hide(window, cx));
                    }
                });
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
                                if visible.is_none() {
                                    this.hide(cx);
                                } else if !this.dismissed && (this.keyboard || this.hovered) {
                                    this.show(window, cx);
                                }
                            }
                        });
                    },
                    |_, _, _, _| {},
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
        Button,
        testing::{Probe, Stage, measured, probe},
    };
    use gpui::{TestAppContext, point};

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
}
