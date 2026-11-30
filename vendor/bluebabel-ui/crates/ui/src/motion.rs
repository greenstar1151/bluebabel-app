//! Springs for component motion, resolved from the theme's motion scheme.
//!
//! Every animated value is a spring sampled while its component renders:
//!
//! ```ignore
//! let press = motion::animate((id.clone(), "press"), pressed, motion::spatial(Speed::Fast, cx), window, cx);
//! let fill = motion::animate_fraction((id.clone(), "fill"), selected, motion::effects(Speed::Default, cx), window, cx);
//! ```
//!
//! A spring keeps its position and velocity when its target changes, so a
//! value interrupted mid-flight turns around instead of restarting. A spring
//! at rest on its target requests no frame, and under reduced motion
//! ([`App::reduce_motion`]) every spring adopts its target immediately while
//! the final state stays visible.
//!
//! Animate a normalised progress and derive pixels, radii and colours from
//! it. Two rules follow from GPUI: a font size must never be animated, because
//! each distinct size is rasterised and cached separately, and elements have
//! no paint-time transform, so scale feedback resizes a box and must be laid
//! out where it cannot move its neighbours.

use std::time::Duration;

use bluebabel_ui_tokens::SpringSpec;
use gpui::{App, Window};
use gpui_base::{Spring, TransitionId};

use crate::theme::Theme;

/// Which spring of a family to use. Smaller elements move faster.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Speed {
    /// Small elements: a button, a thumb, a segment.
    Fast,
    /// Most elements.
    #[default]
    Default,
}

/// Settling tolerance for a spring over a normalised `0..=1` progress.
const PROGRESS_EPSILON: f32 = 0.001;

/// Converts a token spring into a gpui-base spring.
///
/// Tokens describe a unit-mass spring by stiffness; gpui-base describes it by
/// response, the period of one undamped oscillation. The damping ratio is the
/// same quantity in both.
///
/// The conversion is total, because tokens are plain data a theme may fill
/// with anything and every component converts them while it renders. A
/// stiffness that is not a positive finite number has no usable period; such
/// a spring adopts its target at once. A damping ratio that is negative or
/// not a number is read as zero, and an infinite one as critical damping.
pub(crate) fn spring(spec: SpringSpec) -> Spring {
    let response = Some(spec.response_secs())
        .filter(|secs| secs.is_finite() && *secs > 0.0)
        .and_then(|secs| Duration::try_from_secs_f32(secs).ok())
        .unwrap_or(Duration::ZERO);
    let damping = match spec.damping_ratio {
        ratio if ratio.is_nan() => 0.0,
        ratio if ratio.is_infinite() && ratio > 0.0 => 1.0,
        ratio => ratio.max(0.0),
    };
    Spring::new(response).with_damping(damping).with_epsilon(PROGRESS_EPSILON)
}

/// The spring for position, size and scale. It may pass its target and come
/// back, so sample it with [`animate`] and apply it only where a value beyond
/// the target is valid.
pub(crate) fn spatial(speed: Speed, cx: &App) -> Spring {
    let scheme = &Theme::get(cx).tokens.motion;
    spring(match speed {
        Speed::Fast => scheme.spatial_fast,
        Speed::Default => scheme.spatial_default,
    })
}

/// The spring for colour and opacity. It never passes a target it approaches
/// from rest; sample it with [`animate_fraction`], which also bounds a spring
/// retargeted mid-flight.
pub(crate) fn effects(speed: Speed, cx: &App) -> Spring {
    let scheme = &Theme::get(cx).tokens.motion;
    spring(without_overshoot(match speed {
        Speed::Fast => scheme.effects_fast,
        Speed::Default => scheme.effects_default,
    }))
}

/// The spring for corner radii: as fast as the spatial spring of the same
/// speed, so a shape changes in step with the box it belongs to, but
/// critically damped. A radius that passed its target could cross zero or
/// exceed half the box, which reads as a flicker. Sample it with
/// [`animate_fraction`].
pub(crate) fn shape(speed: Speed, cx: &App) -> Spring {
    let scheme = &Theme::get(cx).tokens.motion;
    spring(without_overshoot(match speed {
        Speed::Fast => scheme.spatial_fast,
        Speed::Default => scheme.spatial_default,
    }))
}

fn without_overshoot(spec: SpringSpec) -> SpringSpec {
    SpringSpec { damping_ratio: spec.damping_ratio.max(1.0), ..spec }
}

/// Samples the spring identified by `id` as it travels towards `target`.
///
/// The result is not bounded: a spatial spring overshoots, so use it for
/// values that tolerate it, such as a scale or an offset.
///
/// `id` names one animated value within the element being rendered; pair the
/// component's element id with a channel name. The first sample adopts the
/// target, so a component does not animate into its initial state. Call this
/// only while rendering.
pub(crate) fn animate(
    id: impl Into<TransitionId>,
    target: impl Into<Target>,
    spring: Spring,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    gpui_base::spring(id, target.into().0, spring, window, cx)
}

/// Like [`animate`], with the result clamped to `0..=1`.
///
/// Use it for every value that has hard bounds: colour, opacity and corner
/// radius. Clamping matters even for a critically damped spring, because one
/// that is retargeted while moving carries its velocity past the new target.
pub(crate) fn animate_fraction(
    id: impl Into<TransitionId>,
    target: impl Into<Target>,
    spring: Spring,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    animate(id, target, spring, window, cx).clamp(0.0, 1.0)
}

/// A spring target on the normalised scale, where `0.0` is the resting state
/// and `1.0` the fully changed one. A `bool` converts to one of the two ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Target(pub(crate) f32);

impl From<bool> for Target {
    fn from(active: bool) -> Self {
        Target(if active { 1.0 } else { 0.0 })
    }
}

impl From<f32> for Target {
    fn from(progress: f32) -> Self {
        Target(progress)
    }
}

/// Linear interpolation from `from` to `to`. `t` is not clamped, so an
/// overshooting progress carries through.
pub(crate) fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

#[cfg(test)]
mod tests {
    use super::*;
    use bluebabel_ui_tokens::Tokens;

    #[test]
    fn progress_converts_from_bool_and_fraction() {
        assert_eq!(Target::from(true), Target(1.0));
        assert_eq!(Target::from(false), Target(0.0));
        assert_eq!(Target::from(0.25), Target(0.25));
    }

    #[test]
    fn lerp_carries_overshoot_through() {
        assert_eq!(lerp(10.0, 20.0, 0.0), 10.0);
        assert_eq!(lerp(10.0, 20.0, 1.0), 20.0);
        assert_eq!(lerp(10.0, 20.0, 0.5), 15.0);
        assert_eq!(lerp(10.0, 20.0, 1.1), 21.0);
    }

    #[test]
    fn bounded_springs_are_never_underdamped() {
        let bouncy = SpringSpec { damping_ratio: 0.6, stiffness: 800.0 };
        assert_eq!(without_overshoot(bouncy), SpringSpec { damping_ratio: 1.0, stiffness: 800.0 });
        let overdamped = SpringSpec { damping_ratio: 1.3, stiffness: 800.0 };
        assert_eq!(without_overshoot(overdamped), overdamped);
        let scheme = Tokens::DEFAULT.motion;
        for spec in [scheme.effects_fast, scheme.effects_default, scheme.effects_slow] {
            assert_eq!(without_overshoot(spec), spec);
        }
    }

    #[test]
    fn every_spring_spec_converts() {
        // `Spring` keeps its parameters private; converting without a panic
        // is what can be observed here. Motion under such specs is covered
        // by the window test below.
        for stiffness in [800.0, 0.0, -4.0, 1e-30, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for damping_ratio in [1.0, 0.6, 0.0, -0.1, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let converted = spring(SpringSpec { damping_ratio, stiffness });
                assert_eq!(converted.epsilon(), PROGRESS_EPSILON, "{stiffness} {damping_ratio}");
            }
        }
    }

    /// A view that samples one spring per render and records the samples.
    struct Sampler {
        target: f32,
        spring: Spring,
        bounded: bool,
        samples: Vec<f32>,
    }

    impl gpui::Render for Sampler {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            let sample = if self.bounded {
                animate_fraction("value", self.target, self.spring, window, cx)
            } else {
                animate("value", self.target, self.spring, window, cx)
            };
            self.samples.push(sample);
            gpui::div()
        }
    }

    fn sampler(
        cx: &mut gpui::TestAppContext,
        spring: Spring,
        bounded: bool,
    ) -> crate::testing::Stage<'_, Sampler> {
        crate::testing::Stage::open(cx, |_| Sampler {
            target: 0.0,
            spring,
            bounded,
            samples: Vec::new(),
        })
    }

    /// Sends the spring to 1 and turns it back towards 0 while it is still
    /// moving fast, then lets it settle. Returns every sample taken.
    fn retargeted_mid_flight(stage: &mut crate::testing::Stage<'_, Sampler>) -> Vec<f32> {
        stage.change(|sampler| sampler.target = 1.0);
        for _ in 0..3 {
            stage.step();
            stage.next_frame();
        }
        stage.change(|sampler| sampler.target = 0.0);
        for _ in 0..3 {
            stage.step();
            stage.next_frame();
        }
        stage.change(|sampler| sampler.target = 1.0);
        stage.settle();
        stage.read(|sampler| sampler.samples.clone())
    }

    #[gpui::test]
    fn a_fraction_stays_within_bounds_when_its_spring_does_not(cx: &mut gpui::TestAppContext) {
        let bouncy = spring(SpringSpec { damping_ratio: 0.3, stiffness: 800.0 });

        let mut free = sampler(cx, bouncy, false);
        let samples = retargeted_mid_flight(&mut free);
        // The spring itself leaves the range, so the bound below is not
        // satisfied by accident.
        assert!(samples.iter().any(|sample| !(0.0..=1.0).contains(sample)), "{samples:?}");

        let mut bounded = sampler(cx, bouncy, true);
        let samples = retargeted_mid_flight(&mut bounded);
        assert!(samples.iter().all(|sample| (0.0..=1.0).contains(sample)), "{samples:?}");
        assert_eq!(samples.last(), Some(&1.0));
    }

    #[gpui::test]
    fn a_spring_without_a_usable_period_adopts_its_target_at_once(cx: &mut gpui::TestAppContext) {
        for stiffness in [0.0, -4.0, f32::NAN, f32::INFINITY] {
            let mut stage =
                sampler(cx, spring(SpringSpec { damping_ratio: 1.0, stiffness }), false);
            stage.change(|sampler| sampler.target = 1.0);
            assert_eq!(stage.read(|sampler| sampler.samples.last().copied()), Some(1.0));
            assert_eq!(stage.next_frame(), 0, "{stiffness}");
        }
    }
}
