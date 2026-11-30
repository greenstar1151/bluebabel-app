//! Indeterminate progress for operations whose completion time is unknown.

use gpui::{
    App, Bounds, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    canvas, div, fill, point, px, size,
};

use crate::Theme;

/// A compact indeterminate progress indicator. The label names the operation
/// for assistive technology. Reduced motion leaves a stationary arc.
#[derive(IntoElement)]
pub struct LoadingIndicator {
    id: ElementId,
    label: SharedString,
    decorative: bool,
}

impl LoadingIndicator {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), label: label.into(), decorative: false }
    }

    /// Omits the progress node when adjacent live text already identifies the operation.
    pub fn decorative(mut self, decorative: bool) -> Self {
        self.decorative = decorative;
        self
    }
}

impl RenderOnce for LoadingIndicator {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let start = *window
            .use_keyed_state(crate::interaction::channel(&self.id, "loading-clock"), cx, |_, cx| {
                cx.background_executor().now()
            })
            .read(cx);
        let ink = Theme::get(cx).palette().on_surface;
        let glyph = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                if !bounds.intersects(&window.content_mask().bounds) {
                    return;
                }
                let phase = if cx.reduce_motion() {
                    0.
                } else {
                    window.request_animation_frame();
                    cx.background_executor().now().duration_since(start).as_secs_f32() % 1.
                };
                let center = bounds.center();
                let diameter = px(3.);
                for i in 0..7 {
                    let angle = std::f32::consts::TAU * (phase + i as f32 / 9.);
                    let dot = center + point(px(6.) * angle.cos(), px(6.) * angle.sin());
                    window.paint_quad(
                        fill(
                            Bounds::centered_at(dot, size(diameter, diameter)),
                            ink.opacity((i + 2) as f32 / 8.),
                        )
                        .corner_radii(diameter / 2.),
                    );
                }
            },
        )
        .size(px(18.));
        if self.decorative {
            div().flex_none().child(glyph).into_any_element()
        } else {
            gpui_base::Progress::new(self.id)
                .indeterminate(true)
                .accessibility_label(self.label)
                .flex_none()
                .child(glyph)
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Stage;
    use gpui::{Context, Render, Role, TestAppContext};

    struct Sample(bool);

    impl Render for Sample {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().children(self.0.then(|| LoadingIndicator::new("waiting", "Waiting for reply")))
        }
    }

    #[gpui::test]
    fn reduced_motion_keeps_progress_visible_without_requesting_frames(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |_| Sample(false));
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        stage.change(|s| s.0 = true);
        stage.settle();
        assert_eq!(stage.semantics_of(Role::ProgressIndicator).label(), Some("Waiting for reply"));
        assert_eq!(stage.next_frame(), 0);
    }
}
