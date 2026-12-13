//! Indeterminate progress for operations whose completion time is unknown.

use bluebabel_ui_tokens::SpringSpec;
use gpui::{
    App, Bounds, ElementId, Hsla, IntoElement, ParentElement, PathBuilder, Pixels, Point,
    RenderOnce, SharedString, Styled, Window, canvas, div, point, px,
};

use crate::Theme;

const BEAT_SECS: f32 = 0.65;
const SAMPLES: usize = 72;
const MORPH_SPRING: SpringSpec = SpringSpec { damping_ratio: 0.6, stiffness: 380.0 };

/// Visual size of a [`LoadingIndicator`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IndicatorSize {
    /// 16 px glyph for compact slots and inline controls.
    Inline,
    /// 22 px glyph for headers and status rows.
    #[default]
    Small,
    /// 40 px glyph for prominent connecting states.
    Large,
}

impl IndicatorSize {
    fn glyph_px(self) -> f32 {
        match self {
            Self::Inline => 16.0,
            Self::Small => 22.0,
            Self::Large => 40.0,
        }
    }

    fn container_px(self) -> f32 {
        match self {
            Self::Inline => 24.0,
            Self::Small => 32.0,
            Self::Large => 52.0,
        }
    }
}

/// An indeterminate progress indicator that morphs between expressive geometric
/// shapes on a spring while rotating. The label names the operation for
/// assistive technology. Reduced motion leaves a stationary arc.
#[derive(IntoElement)]
pub struct LoadingIndicator {
    id: ElementId,
    label: SharedString,
    size: IndicatorSize,
    contained: bool,
    decorative: bool,
}

impl LoadingIndicator {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            size: IndicatorSize::default(),
            contained: false,
            decorative: false,
        }
    }

    /// Sets the indicator's visual size.
    pub fn size(mut self, size: IndicatorSize) -> Self {
        self.size = size;
        self
    }

    /// Places the morphing shape inside a circular `accent_surface` container.
    pub fn contained(mut self, contained: bool) -> Self {
        self.contained = contained;
        self
    }

    /// Omits the progress node when adjacent live text already identifies the operation.
    pub fn decorative(mut self, decorative: bool) -> Self {
        self.decorative = decorative;
        self
    }
}

fn shape_radius(shape: usize, theta: f32) -> f32 {
    match shape % 7 {
        0 => 0.80 + 0.14 * (8.0 * theta).cos(),
        1 => 0.76 + 0.19 * (4.0 * theta).cos(),
        2 => 0.81 + 0.12 * (5.0 * theta).cos() + 0.03 * (10.0 * theta).cos(),
        3 => 0.75 + 0.20 * (2.0 * theta).cos(),
        4 => 0.83 + 0.11 * (10.0 * theta).cos(),
        5 => 0.73 + 0.21 * (4.0 * theta - std::f32::consts::PI).cos() + 0.03 * (8.0 * theta).cos(),
        _ => 0.79 + 0.16 * (3.0 * theta).cos(),
    }
}

/// Evaluates the damped step response of `spec` at `tau` seconds.
fn spring_step(spec: SpringSpec, tau: f32) -> f32 {
    if !(spec.stiffness.is_finite() && spec.stiffness > 0.0) {
        return 1.0;
    }
    let wn = spec.stiffness.sqrt();
    let z = spec.damping_ratio.clamp(0.0, 1.0);
    if z >= 1.0 {
        return 1.0 - (-(wn * tau)).exp() * (1.0 + wn * tau);
    }
    let root = (1.0 - z * z).sqrt();
    let wd = wn * root;
    1.0 - (-z * wn * tau).exp() * ((wd * tau).cos() + (z / root) * (wd * tau).sin())
}

fn paint_indicator(bounds: Bounds<Pixels>, elapsed: Option<f32>, ink: Hsla, window: &mut Window) {
    let center = bounds.center();
    let radius = bounds.size.width.min(bounds.size.height) * 0.5;

    let Some(t) = elapsed else {
        let stroke = (radius * 0.22).max(px(1.75));
        let r = (radius - stroke * 0.6).max(px(1.));
        let mut pts = [Point::default(); 25];
        for (i, slot) in pts.iter_mut().enumerate() {
            let a = -std::f32::consts::FRAC_PI_2 + (i as f32 / 24.0) * (1.5 * std::f32::consts::PI);
            *slot = center + point(r * a.cos(), r * a.sin());
        }
        let mut arc = PathBuilder::stroke(stroke);
        arc.add_polygon(&pts, false);
        if let Ok(path) = arc.build() {
            window.paint_path(path, ink);
        }
        return;
    };

    let beat = (t / BEAT_SECS).floor() as usize;
    let tau = t.rem_euclid(BEAT_SECS);
    let m = spring_step(MORPH_SPRING, tau);
    let rotation = t * 1.35 + (beat as f32 + m) * std::f32::consts::FRAC_PI_2;
    let headroom = 1.0 / (1.0 + MORPH_SPRING.overshoot());

    let mut pts = [Point::default(); SAMPLES];
    for (i, slot) in pts.iter_mut().enumerate() {
        let theta = std::f32::consts::TAU * (i as f32 / SAMPLES as f32);
        let r0 = shape_radius(beat, theta);
        let r1 = shape_radius(beat + 1, theta);
        let r = radius * headroom * (r0 + (r1 - r0) * m);
        let a = theta + rotation;
        *slot = center + point(r * a.cos(), r * a.sin());
    }

    let mut shape = PathBuilder::fill();
    shape.add_polygon(&pts, true);
    if let Ok(path) = shape.build() {
        window.paint_path(path, ink);
    }
}

impl RenderOnce for LoadingIndicator {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let start = *window
            .use_keyed_state(crate::interaction::channel(&self.id, "loading-clock"), cx, |_, cx| {
                cx.background_executor().now()
            })
            .read(cx);
        let palette = Theme::get(cx).palette();
        let ink = if self.contained { palette.on_accent_surface } else { palette.on_surface };
        let glyph_size = px(self.size.glyph_px());

        let glyph = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                if !bounds.intersects(&window.content_mask().bounds) {
                    return;
                }
                let elapsed = if cx.reduce_motion() {
                    None
                } else {
                    window.request_animation_frame();
                    Some(cx.background_executor().now().duration_since(start).as_secs_f32())
                };
                paint_indicator(bounds, elapsed, ink, window);
            },
        )
        .size(glyph_size);

        let visual = if self.contained {
            let box_size = px(self.size.container_px());
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .size(box_size)
                .rounded_full()
                .bg(palette.accent_surface)
                .child(glyph)
                .into_any_element()
        } else {
            div().flex_none().child(glyph).into_any_element()
        };

        if self.decorative {
            visual
        } else {
            gpui_base::Progress::new(self.id)
                .indeterminate(true)
                .accessibility_label(self.label)
                .flex_none()
                .child(visual)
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
            div().children(self.0.then(|| {
                LoadingIndicator::new("waiting", "Waiting for reply")
                    .size(IndicatorSize::Large)
                    .contained(true)
            }))
        }
    }

    #[test]
    fn morph_spring_settles_within_one_beat() {
        let settled = spring_step(MORPH_SPRING, BEAT_SECS);
        assert!((settled - 1.0).abs() < 0.01, "expected settled morph, got {settled}");
        assert!(spring_step(MORPH_SPRING, 0.0).abs() < 1e-6);
    }

    #[test]
    fn shape_radii_stay_bounded_and_distinct() {
        for shape in 0..7 {
            let mut min_r = f32::INFINITY;
            let mut max_r = f32::NEG_INFINITY;
            for i in 0..SAMPLES {
                let theta = std::f32::consts::TAU * (i as f32 / SAMPLES as f32);
                let r = shape_radius(shape, theta);
                min_r = min_r.min(r);
                max_r = max_r.max(r);
            }
            assert!(min_r > 0.45 && max_r <= 0.98, "shape {shape}: [{min_r}, {max_r}]");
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
