//! Design tokens as plain data.
//!
//! The tokens can be used and tested without opening a window. Dimensions
//! are in logical pixels, durations in milliseconds and colours in 0xRRGGBB.

/// The neutral colour roles of one appearance.
///
/// The scheme is monochrome: `accent` equals `on_surface`, so a primary or
/// selected control is the inverse of the surface it sits on rather than a
/// separate hue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorRoles {
    /// Window background behind every surface.
    pub background: u32,
    /// A workspace island resting on the background.
    pub surface: u32,
    /// A grouped or hovered area inside a surface.
    pub surface_raised: u32,
    /// Hairline separators and floating-surface boundaries.
    pub outline: u32,
    /// Text and icons on `background`, `surface` and `surface_raised`.
    pub on_surface: u32,
    /// Secondary text on the same three surfaces.
    pub on_surface_muted: u32,
    /// Fill of primary actions and selected controls.
    pub accent: u32,
    /// Text and icons on `accent`.
    pub on_accent: u32,
    /// Quiet fill for related controls.
    pub accent_surface: u32,
    /// Text and icons on `accent_surface`.
    pub on_accent_surface: u32,
    /// Error text on the neutral surfaces.
    pub error: u32,
}

/// Corner radii by scope: the larger the thing, the rounder its corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeScale {
    /// Inputs and small details.
    pub small: f32,
    /// Contained controls and menus.
    pub medium: f32,
    /// Workspace islands.
    pub large: f32,
    /// Spacious empty states.
    pub extra_large: f32,
}

/// Distances between and inside elements. Every step is a multiple of 4 so
/// that nested insets stay on one grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpacingScale {
    /// Between a value and its unit, or two lines of one label.
    pub extra_small: f32,
    /// Between an icon and its label, or two related controls.
    pub small: f32,
    /// Inset of a compact group.
    pub medium: f32,
    /// Inset of a popover; gutter of a narrow window.
    pub large: f32,
    /// Inset of a workspace island.
    pub extra_large: f32,
    /// Gutter of a wide window.
    pub extra_extra_large: f32,
}

/// The visual box of a control at one density.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlMetrics {
    /// Height of the visible container.
    pub height: f32,
    /// Space between the container edge and its content, on each side.
    pub padding: f32,
    /// Space between an icon and a label.
    pub gap: f32,
    /// Side of the square an icon is centred in.
    pub icon: f32,
}

/// Geometry shared by interactive controls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlTokens {
    /// Smallest width and height of the area that responds to the pointer.
    /// A control whose visible container is smaller keeps this area around it.
    pub min_target: f32,
    /// The default density.
    pub regular: ControlMetrics,
    /// A smaller visible container for popovers and toolbars. Its target is
    /// still `min_target`.
    pub compact: ControlMetrics,
    /// CSS-style weight of a control's label.
    pub label_weight: u16,
    /// Thickness of the keyboard focus outline.
    pub focus_outline_width: f32,
    /// Gap between a control's container and its focus outline. The gap keeps
    /// the outline visible around a container that is itself the foreground
    /// colour.
    pub focus_outline_offset: f32,
    /// Opacity of the foreground colour that fills the unfilled part of a
    /// slider track or a level bar. A tint of the foreground, unlike a fixed
    /// tone, stays visible on every surface the control is placed on.
    pub track_tint: f32,
}

/// How a control shows hover, press and unavailability.
///
/// Hover and press are a layer of the control's content colour over its
/// container, so the same two numbers work on an inverse fill, a quiet fill
/// and a transparent container.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateTokens {
    /// Opacity of the layer while the pointer is over the control.
    pub hover_layer: f32,
    /// Opacity of the layer while the control is pressed.
    pub pressed_layer: f32,
    /// Opacity of quiet fills on disabled buttons, segments and switches,
    /// and of a disabled slider as a whole.
    pub disabled_opacity: f32,
    /// Scale of a pressed control's container. Its label keeps its size.
    pub pressed_scale: f32,
}

/// Geometry of surfaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceTokens {
    /// Thickness of the boundary of a surface that floats over other
    /// content. It is a hairline: the boundary separates two areas of one
    /// tone and must not read as a control's outline.
    pub floating_outline_width: f32,
}

/// Geometry of a connected group of segments.
///
/// The segments of a group read as one control because they sit closer than
/// separate controls do and turn small corners towards each other, while the
/// group as a whole keeps a fully rounded outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentTokens {
    /// Space between neighbouring segments.
    pub gap: f32,
    /// Radius of the corners an unselected segment turns towards a neighbour.
    /// It is below the shape scale on purpose: these corners are a seam
    /// inside one control, not the corners of a container.
    pub inner_radius: f32,
    /// Radius of the corners a held segment turns towards a neighbour.
    pub pressed_inner_radius: f32,
    /// Space between a segment's edge and its content at the regular density.
    /// Segments share one row, so it is tighter than a button's padding.
    pub padding: f32,
    /// Space between a segment's edge and its content at the compact density.
    pub compact_padding: f32,
}

/// Geometry of a switch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwitchTokens {
    /// Width of the track.
    pub track_width: f32,
    /// Height of the track. The thumb travels between the two points that
    /// are half this height away from the track's ends.
    pub track_height: f32,
    /// Thickness of the boundary that sets an unchecked track apart from the
    /// surface behind it.
    pub outline_width: f32,
    /// Diameter of the thumb when the switch is off.
    pub thumb_off: f32,
    /// Diameter of the thumb when the switch is on.
    pub thumb_on: f32,
    /// Diameter of the thumb while the switch is held.
    pub thumb_pressed: f32,
}

/// Geometry of a slider.
///
/// The track is slimmer than the pointer target and is split by the handle:
/// the part before the handle is filled, the part after it is tinted, and a
/// gap on either side keeps the handle readable on both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderTokens {
    /// Height of the track.
    pub track_height: f32,
    /// Radius of the track corners that face the handle. The outer ends of
    /// the track are fully rounded.
    pub inner_radius: f32,
    /// Width of the handle at rest.
    pub handle_width: f32,
    /// Width of the handle while the slider is held.
    pub handle_pressed_width: f32,
    /// Height of the handle.
    pub handle_height: f32,
    /// Space between the handle and the track on each side. The focus outline
    /// of the handle is drawn in this space, so it must be at least the
    /// outline's offset plus its width.
    pub handle_gap: f32,
    /// Diameter of the dot that marks a step, or the end of the range, on
    /// the track.
    pub stop_size: f32,
    /// Least distance between the centres of two neighbouring stops. Steps
    /// that would be closer are not marked: dots without clear space between
    /// them read as a dotted line, not as positions.
    pub stop_spacing: f32,
    /// Smallest width of the slider.
    pub min_width: f32,
}

/// Geometry and thresholds of a battery readout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatteryTokens {
    /// The highest level, in percent, that is shown as low.
    pub low_level: u8,
    /// Height of the level bar.
    pub bar_height: f32,
    /// Smallest width of a readout, which is also the width of its bar when
    /// the readout does not fill its container.
    pub min_width: f32,
    /// Thickness of the outline that draws a level kept from an earlier
    /// connection, and of the dashed outline of an unknown level.
    pub outline_width: f32,
    /// Side of the square the charging and low marks are drawn in.
    pub mark_size: f32,
}

/// Geometry, opacity and timing of an overlay scrollbar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarTokens {
    /// Width of the pointer strip at the trailing edge of a scrolling region.
    /// Hovering this strip reveals the thumb, and pressing outside the thumb
    /// jumps along the track.
    pub track_width: f32,
    /// Thickness of the thumb at rest.
    pub thumb_width: f32,
    /// Thickness of the thumb while hovered or dragged.
    pub thumb_active_width: f32,
    /// Distance between the thumb and the trailing, top and bottom edges of
    /// its track.
    pub thumb_inset: f32,
    /// Smallest length of the thumb along the scrolling axis, including the
    /// inset at both ends.
    pub min_thumb_length: f32,
    /// Opacity of `on_surface` for the thumb at rest while visible.
    pub thumb_opacity: f32,
    /// Opacity of `on_surface` for the thumb while hovered.
    pub thumb_hover_opacity: f32,
    /// Opacity of `on_surface` for the thumb while dragged.
    pub thumb_active_opacity: f32,
    /// How long the thumb stays visible after scrolling, hovering or dragging
    /// ends, in milliseconds.
    pub idle_ms: u64,
    /// How long the thumb takes to fade in, in milliseconds.
    pub enter_ms: u64,
    /// How long the thumb takes to fade out once the idle hold ends, in
    /// milliseconds.
    pub exit_ms: u64,
    /// How long the thumb takes to widen or narrow, in milliseconds.
    pub expand_ms: u64,
}

/// A damped spring, in the parameters Compose and Material 3 Expressive use.
///
/// A meaningful spring has a positive, finite `stiffness` and a finite
/// `damping_ratio` of zero or more. The methods below return what the
/// formulas give for any other value, which may be infinite or not a number;
/// a consumer that turns a spec into motion decides what such a spring does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringSpec {
    /// 1.0 is critically damped; below 1.0 overshoots. Zero or more.
    pub damping_ratio: f32,
    /// Spring constant for a unit mass. Higher is faster. Above zero.
    pub stiffness: f32,
}

impl SpringSpec {
    /// The period of one undamped oscillation, in seconds: `2π / √stiffness`.
    ///
    /// Spring APIs that are parameterised by a response time instead of a
    /// stiffness take this value together with `damping_ratio`.
    pub fn response_secs(&self) -> f32 {
        std::f32::consts::TAU / self.stiffness.sqrt()
    }

    /// How far a spring released from rest passes its target, as a fraction
    /// of the distance it travels: `exp(-πζ / √(1 − ζ²))` for a damping ratio
    /// `ζ` below 1, and 0 otherwise.
    ///
    /// A value driven by an overshooting spring needs this much room beyond
    /// its target.
    pub fn overshoot(&self) -> f32 {
        let ratio = self.damping_ratio;
        if ratio >= 1.0 {
            return 0.0;
        }
        (-std::f32::consts::PI * ratio / (1.0 - ratio * ratio).sqrt()).exp()
    }
}

/// The springs of a motion scheme, by what they animate and how fast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionScheme {
    /// Position, size and scale of small elements. May overshoot.
    pub spatial_fast: SpringSpec,
    /// Position, size and scale. May overshoot.
    pub spatial_default: SpringSpec,
    /// Position, size and scale of large or full-window elements. May overshoot.
    pub spatial_slow: SpringSpec,
    /// Colour and opacity of small elements. Never overshoots.
    pub effects_fast: SpringSpec,
    /// Colour and opacity. Never overshoots.
    pub effects_default: SpringSpec,
    /// Colour and opacity of large or full-window elements. Never overshoots.
    pub effects_slow: SpringSpec,
}

/// Size, line height and weight of one type role.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeStyle {
    /// Font size.
    pub size: f32,
    /// Height of one line box.
    pub line_height: f32,
    /// CSS-style weight, 100 to 900.
    pub weight: u16,
}

/// The type roles and the tracking rule they share.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeScale {
    /// Font family name as the operating system reports it.
    pub family: &'static str,
    /// Page and window headings.
    pub heading: TypeStyle,
    /// Section headings and prominent values.
    pub title: TypeStyle,
    /// Ordinary text and control labels.
    pub body: TypeStyle,
    /// Captions, guidance and units.
    pub label: TypeStyle,
    /// Tracking for text without Hangul, in logical pixels at every size.
    pub tracking_latin_px: f32,
    /// Tracking for text with Hangul, in em.
    pub tracking_hangul_em: f32,
}

impl TypeScale {
    /// Tracking in logical pixels for `text` set at `size`.
    ///
    /// The rule is per string, not per character: one Hangul character makes
    /// the whole string use the Hangul value, so Latin words inside a Korean
    /// sentence are spaced like the sentence around them.
    pub fn tracking(&self, text: &str, size: f32) -> f32 {
        if contains_hangul(text) { self.tracking_hangul_em * size } else { self.tracking_latin_px }
    }
}

/// Whether `text` has a Hangul syllable or jamo.
pub fn contains_hangul(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c as u32,
            0x1100..=0x11FF   // Jamo
            | 0x3130..=0x318F // Compatibility Jamo
            | 0xA960..=0xA97F // Jamo Extended-A
            | 0xAC00..=0xD7A3 // Syllables
            | 0xD7B0..=0xD7FF // Jamo Extended-B
        )
    })
}

/// Every token of the design system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    /// Colour roles of the light appearance.
    pub light: ColorRoles,
    /// Colour roles of the dark appearance.
    pub dark: ColorRoles,
    /// Corner radii.
    pub shape: ShapeScale,
    /// Distances.
    pub spacing: SpacingScale,
    /// Surface geometry.
    pub surfaces: SurfaceTokens,
    /// Control geometry.
    pub controls: ControlTokens,
    /// Hover, press and disabled treatment.
    pub states: StateTokens,
    /// Connected segment geometry.
    pub segments: SegmentTokens,
    /// Switch geometry.
    pub switch: SwitchTokens,
    /// Slider geometry.
    pub slider: SliderTokens,
    /// Battery readout geometry and thresholds.
    pub battery: BatteryTokens,
    /// Overlay scrollbar geometry, opacity and timing.
    pub scrollbar: ScrollbarTokens,
    /// Springs.
    pub motion: MotionScheme,
    /// Type roles.
    pub typography: TypeScale,
}

impl Tokens {
    /// The monochrome default: accent follows the foreground, and selected
    /// controls invert foreground and background.
    pub const DEFAULT: Tokens = Tokens {
        light: ColorRoles {
            background: 0xf3f3f3,
            surface: 0xffffff,
            surface_raised: 0xeaeaea,
            outline: 0xd9d9d9,
            on_surface: 0x202020,
            on_surface_muted: 0x666666,
            accent: 0x202020,
            on_accent: 0xffffff,
            accent_surface: 0xe5e5e5,
            on_accent_surface: 0x202020,
            error: 0xad3026,
        },
        dark: ColorRoles {
            background: 0x101010,
            surface: 0x1c1c1c,
            surface_raised: 0x2b2b2b,
            outline: 0x3c3c3c,
            on_surface: 0xeeeeee,
            on_surface_muted: 0xacacac,
            accent: 0xeeeeee,
            on_accent: 0x171717,
            accent_surface: 0x353535,
            on_accent_surface: 0xeeeeee,
            error: 0xf59e94,
        },
        shape: ShapeScale { small: 12.0, medium: 20.0, large: 28.0, extra_large: 36.0 },
        spacing: SpacingScale {
            extra_small: 4.0,
            small: 8.0,
            medium: 12.0,
            large: 16.0,
            extra_large: 24.0,
            extra_extra_large: 32.0,
        },
        surfaces: SurfaceTokens { floating_outline_width: 1.0 },
        controls: ControlTokens {
            min_target: 44.0,
            regular: ControlMetrics { height: 44.0, padding: 20.0, gap: 8.0, icon: 18.0 },
            compact: ControlMetrics { height: 32.0, padding: 14.0, gap: 6.0, icon: 16.0 },
            label_weight: 600,
            focus_outline_width: 2.0,
            focus_outline_offset: 4.0,
            track_tint: 0.12,
        },
        states: StateTokens {
            hover_layer: 0.08,
            pressed_layer: 0.14,
            disabled_opacity: 0.45,
            pressed_scale: 0.96,
        },
        segments: SegmentTokens {
            gap: 2.0,
            inner_radius: 8.0,
            pressed_inner_radius: 4.0,
            padding: 16.0,
            compact_padding: 12.0,
        },
        switch: SwitchTokens {
            track_width: 52.0,
            track_height: 32.0,
            outline_width: 2.0,
            thumb_off: 16.0,
            thumb_on: 24.0,
            thumb_pressed: 28.0,
        },
        slider: SliderTokens {
            track_height: 12.0,
            inner_radius: 2.0,
            handle_width: 4.0,
            handle_pressed_width: 2.0,
            handle_height: 32.0,
            handle_gap: 6.0,
            stop_size: 4.0,
            stop_spacing: 16.0,
            min_width: 88.0,
        },
        battery: BatteryTokens {
            low_level: 20,
            bar_height: 8.0,
            min_width: 72.0,
            outline_width: 2.0,
            mark_size: 14.0,
        },
        scrollbar: ScrollbarTokens {
            track_width: 16.0,
            thumb_width: 6.0,
            thumb_active_width: 8.0,
            thumb_inset: 4.0,
            min_thumb_length: 36.0,
            thumb_opacity: 0.32,
            thumb_hover_opacity: 0.50,
            thumb_active_opacity: 0.65,
            idle_ms: 1200,
            enter_ms: 120,
            exit_ms: 280,
            expand_ms: 150,
        },
        motion: MotionScheme::EXPRESSIVE,
        typography: TypeScale {
            family: "Pretendard",
            heading: TypeStyle { size: 20.0, line_height: 28.0, weight: 600 },
            title: TypeStyle { size: 18.0, line_height: 26.0, weight: 500 },
            body: TypeStyle { size: 14.0, line_height: 21.7, weight: 400 },
            label: TypeStyle { size: 12.0, line_height: 18.6, weight: 400 },
            tracking_latin_px: -0.4,
            tracking_hangul_em: -0.04,
        },
    };
}

impl MotionScheme {
    /// Material 3 Expressive spring tokens (androidx `ExpressiveMotionTokens`).
    pub const EXPRESSIVE: MotionScheme = MotionScheme {
        spatial_fast: SpringSpec { damping_ratio: 0.6, stiffness: 800.0 },
        spatial_default: SpringSpec { damping_ratio: 0.8, stiffness: 380.0 },
        spatial_slow: SpringSpec { damping_ratio: 0.8, stiffness: 200.0 },
        effects_fast: SpringSpec { damping_ratio: 1.0, stiffness: 3800.0 },
        effects_default: SpringSpec { damping_ratio: 1.0, stiffness: 1600.0 },
        effects_slow: SpringSpec { damping_ratio: 1.0, stiffness: 800.0 },
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(c: u32, shift: u32) -> f32 {
        let v = ((c >> shift) & 0xff) as f32 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    }

    fn luminance(c: u32) -> f32 {
        0.2126 * channel(c, 16) + 0.7152 * channel(c, 8) + 0.0722 * channel(c, 0)
    }

    /// WCAG 2 contrast ratio between two opaque colours.
    fn contrast(a: u32, b: u32) -> f32 {
        let (hi, lo) = {
            let (a, b) = (luminance(a), luminance(b));
            if a > b { (a, b) } else { (b, a) }
        };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn effects_springs_never_overshoot() {
        let m = Tokens::DEFAULT.motion;
        for s in [m.effects_fast, m.effects_default, m.effects_slow] {
            assert!(s.damping_ratio >= 1.0);
        }
    }

    #[test]
    fn faster_springs_are_stiffer() {
        let m = Tokens::DEFAULT.motion;
        assert!(m.spatial_fast.stiffness > m.spatial_default.stiffness);
        assert!(m.spatial_default.stiffness > m.spatial_slow.stiffness);
        assert!(m.effects_fast.stiffness > m.effects_default.stiffness);
        assert!(m.effects_default.stiffness > m.effects_slow.stiffness);
    }

    #[test]
    fn spring_response_is_the_undamped_period() {
        let spec = SpringSpec { damping_ratio: 1.0, stiffness: 400.0 };
        assert!((spec.response_secs() - std::f32::consts::TAU / 20.0).abs() < 1e-6);
        // Four times the stiffness halves the period.
        let stiffer = SpringSpec { damping_ratio: 1.0, stiffness: 1600.0 };
        assert!((spec.response_secs() / stiffer.response_secs() - 2.0).abs() < 1e-5);
    }

    #[test]
    fn selected_controls_invert_foreground_and_background() {
        let t = Tokens::DEFAULT;
        assert_eq!(t.light.accent, t.light.on_surface);
        assert_eq!(t.dark.accent, t.dark.on_surface);
    }

    #[test]
    fn text_meets_contrast_on_every_surface_it_is_used_on() {
        for c in [Tokens::DEFAULT.light, Tokens::DEFAULT.dark] {
            for surface in [c.background, c.surface, c.surface_raised] {
                assert!(contrast(c.on_surface, surface) >= 7.0, "{surface:06x}");
                assert!(contrast(c.on_surface_muted, surface) >= 4.5, "{surface:06x}");
                assert!(contrast(c.error, surface) >= 4.5, "{surface:06x}");
            }
            assert!(contrast(c.on_accent, c.accent) >= 7.0);
            assert!(contrast(c.on_accent_surface, c.accent_surface) >= 7.0);
        }
    }

    /// `foreground` at `opacity` over `backdrop`, per channel.
    fn tint(backdrop: u32, foreground: u32, opacity: f32) -> u32 {
        let channel = |shift: u32| {
            let (back, fore) = ((backdrop >> shift) & 0xff, (foreground >> shift) & 0xff);
            ((back as f32 + (fore as f32 - back as f32) * opacity).round() as u32) << shift
        };
        channel(16) | channel(8) | channel(0)
    }

    #[test]
    fn slider_boundary_and_stops_contrast_with_adjacent_colours() {
        let t = Tokens::DEFAULT;
        for c in [t.light, t.dark] {
            for surface in [c.background, c.surface, c.surface_raised] {
                assert!(contrast(c.on_surface_muted, surface) >= 3.0, "{surface:06x}");
                let track = tint(surface, c.on_surface, t.controls.track_tint);
                for layer in [0.0, t.states.hover_layer, t.states.pressed_layer] {
                    let unfilled = tint(track, c.on_surface, layer);
                    let filled = tint(c.accent, c.on_accent, layer);
                    assert!(contrast(c.on_surface, unfilled) >= 3.0);
                    assert!(contrast(c.on_accent, filled) >= 3.0);
                }
            }
        }
    }

    #[test]
    fn a_floating_boundary_is_thinner_than_a_focus_outline() {
        let t = Tokens::DEFAULT;
        assert!(0.0 < t.surfaces.floating_outline_width);
        assert!(t.surfaces.floating_outline_width < t.controls.focus_outline_width);
    }

    #[test]
    fn surfaces_are_told_apart_by_tone() {
        for c in [Tokens::DEFAULT.light, Tokens::DEFAULT.dark] {
            assert_ne!(c.background, c.surface);
            assert_ne!(c.surface, c.surface_raised);
            assert_ne!(c.surface, c.accent_surface);
            assert_ne!(c.surface, c.outline);
        }
    }

    #[test]
    fn shape_scale_grows_with_scope() {
        let s = Tokens::DEFAULT.shape;
        assert_eq!([s.small, s.medium, s.large, s.extra_large], [12.0, 20.0, 28.0, 36.0]);
    }

    #[test]
    fn spacing_steps_grow_on_a_four_pixel_grid() {
        let s = Tokens::DEFAULT.spacing;
        let steps = [s.extra_small, s.small, s.medium, s.large, s.extra_large, s.extra_extra_large];
        assert!(steps.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(steps.iter().all(|step| step % 4.0 == 0.0 && *step > 0.0));
    }

    #[test]
    fn every_control_keeps_a_44_pixel_target() {
        let c = Tokens::DEFAULT.controls;
        assert!(c.min_target >= 44.0);
        assert!(c.regular.height >= c.min_target);
        assert!(c.compact.height < c.regular.height);
        for size in [c.regular, c.compact] {
            assert!(size.icon < size.height);
            assert!(size.padding > 0.0 && size.gap > 0.0);
        }
    }

    #[test]
    fn compact_focus_outline_stays_inside_the_target() {
        let c = Tokens::DEFAULT.controls;
        let outline = c.focus_outline_offset + c.focus_outline_width;
        assert!(c.focus_outline_width >= 2.0);
        assert!(c.compact.height + 2.0 * outline <= c.min_target);
    }

    #[test]
    fn state_layers_strengthen_with_the_interaction() {
        let s = Tokens::DEFAULT.states;
        assert!(0.0 < s.hover_layer && s.hover_layer < s.pressed_layer);
        // A layer tints the container; it must not replace it.
        assert!(s.pressed_layer <= 0.2);
        assert!(0.0 < s.disabled_opacity && s.disabled_opacity < 1.0);
    }

    #[test]
    fn pressing_shrinks_a_control_slightly() {
        let scale = Tokens::DEFAULT.states.pressed_scale;
        assert!((0.9..1.0).contains(&scale));
    }

    #[test]
    fn overshoot_follows_the_damping_ratio() {
        let spring = |damping_ratio| SpringSpec { damping_ratio, stiffness: 800.0 };
        assert_eq!(spring(1.0).overshoot(), 0.0);
        assert_eq!(spring(1.4).overshoot(), 0.0);
        // exp(-π · 0.6 / 0.8)
        assert!((spring(0.6).overshoot() - 0.0948).abs() < 1e-3);
        assert!(spring(0.8).overshoot() < spring(0.6).overshoot());
        assert!(spring(0.0).overshoot() <= 1.0);
        // Stiffness changes the speed, not the shape.
        let slow = SpringSpec { damping_ratio: 0.6, stiffness: 200.0 };
        assert_eq!(slow.overshoot(), spring(0.6).overshoot());
    }

    #[test]
    fn segments_sit_closer_than_separate_controls() {
        let t = Tokens::DEFAULT;
        assert!(0.0 < t.segments.gap && t.segments.gap < t.spacing.extra_small);
    }

    #[test]
    fn segment_seams_are_tighter_than_any_container_corner() {
        let t = Tokens::DEFAULT;
        let s = t.segments;
        assert!(0.0 < s.pressed_inner_radius && s.pressed_inner_radius < s.inner_radius);
        assert!(s.inner_radius < t.shape.small);
        // At every density the seam must differ visibly from the full
        // rounding of a selected segment.
        for size in [t.controls.regular, t.controls.compact] {
            assert!(s.inner_radius <= size.height / 4.0);
        }
    }

    #[test]
    fn segment_padding_is_tighter_than_button_padding() {
        let t = Tokens::DEFAULT;
        assert!(0.0 < t.segments.compact_padding);
        assert!(t.segments.compact_padding <= t.segments.padding);
        assert!(t.segments.padding <= t.controls.regular.padding);
        assert!(t.segments.compact_padding <= t.controls.compact.padding);
    }

    #[test]
    fn switch_thumb_grows_from_off_to_on_to_pressed() {
        let s = Tokens::DEFAULT.switch;
        assert!(0.0 < s.thumb_off && s.thumb_off < s.thumb_on && s.thumb_on < s.thumb_pressed);
        // The largest thumb still sits inside the track's boundary.
        assert!(s.thumb_pressed + 2.0 * s.outline_width <= s.track_height);
        assert!(s.track_width > s.track_height);
    }

    #[test]
    fn switch_track_and_its_focus_outline_fit_the_target() {
        let t = Tokens::DEFAULT;
        let outline = t.controls.focus_outline_offset + t.controls.focus_outline_width;
        assert!(t.switch.track_height + 2.0 * outline <= t.controls.min_target);
        assert!(t.switch.track_width >= t.controls.min_target);
    }

    #[test]
    fn switch_thumb_overshoot_stays_inside_the_track() {
        let t = Tokens::DEFAULT;
        let s = t.switch;
        // The thumb's position and size ride one fast spatial spring, so at
        // the far end both pass their target by the spring's overshoot.
        let overshoot = t.motion.spatial_fast.overshoot();
        let travel = s.track_width - s.track_height;
        let radius = (s.thumb_on + (s.thumb_on - s.thumb_off) * overshoot) / 2.0;
        assert!(radius + travel * overshoot <= s.track_height / 2.0);
    }

    #[test]
    fn track_tint_stays_quiet_under_a_pressed_layer() {
        let t = Tokens::DEFAULT;
        assert!(0.0 < t.controls.track_tint);
        // The tinted part of a track must stay clearly lighter than the
        // filled part even while the control is pressed.
        assert!(t.controls.track_tint + t.states.pressed_layer <= 0.3);
    }

    #[test]
    fn slider_handle_and_its_focus_outline_fit_the_target() {
        let t = Tokens::DEFAULT;
        let outline = t.controls.focus_outline_offset + t.controls.focus_outline_width;
        assert!(t.slider.handle_height + 2.0 * outline <= t.controls.min_target);
        // The outline is drawn in the gap and must not cover the track.
        assert!(t.slider.handle_gap >= outline);
        assert!(t.slider.min_width >= 2.0 * t.controls.min_target);
    }

    #[test]
    fn slider_track_is_slimmer_than_its_handle() {
        let s = Tokens::DEFAULT.slider;
        assert!(0.0 < s.track_height && s.track_height < s.handle_height);
        assert!(0.0 < s.inner_radius && s.inner_radius < s.track_height / 2.0);
        assert!(0.0 < s.stop_size && s.stop_size < s.track_height);
    }

    #[test]
    fn slider_stops_keep_clear_space_between_them() {
        let s = Tokens::DEFAULT.slider;
        // At least three diameters of track show between two dots.
        assert!(s.stop_spacing >= 4.0 * s.stop_size);
    }

    #[test]
    fn spring_formulas_are_defined_for_meaningful_specs_only() {
        let spec = |damping_ratio, stiffness| SpringSpec { damping_ratio, stiffness };
        assert!(spec(1.0, 800.0).response_secs().is_finite());
        assert!(spec(1.0, 0.0).response_secs().is_infinite());
        assert!(spec(1.0, -4.0).response_secs().is_nan());
        assert_eq!(spec(1.0, f32::INFINITY).response_secs(), 0.0);
        let m = MotionScheme::EXPRESSIVE;
        for s in [
            m.spatial_fast,
            m.spatial_default,
            m.spatial_slow,
            m.effects_fast,
            m.effects_default,
            m.effects_slow,
        ] {
            assert!(s.stiffness.is_finite() && s.stiffness > 0.0);
            assert!(s.damping_ratio.is_finite() && s.damping_ratio >= 0.0);
        }
    }

    #[test]
    fn slider_handle_narrows_while_held_and_keeps_a_width_through_overshoot() {
        let t = Tokens::DEFAULT;
        let s = t.slider;
        assert!(0.0 < s.handle_pressed_width && s.handle_pressed_width < s.handle_width);
        // The width rides a fast spatial spring, which passes the held width
        // by its overshoot before settling.
        let overshoot = t.motion.spatial_fast.overshoot();
        assert!(
            s.handle_pressed_width - (s.handle_width - s.handle_pressed_width) * overshoot > 1.0
        );
    }

    #[test]
    fn battery_low_threshold_is_a_minority_of_the_range() {
        let b = Tokens::DEFAULT.battery;
        assert!(0 < b.low_level && b.low_level <= 25);
    }

    #[test]
    fn battery_bar_leaves_room_inside_its_outline() {
        let b = Tokens::DEFAULT.battery;
        // A level drawn as an outline needs an interior to read as hollow.
        assert!(b.outline_width > 0.0 && b.bar_height >= 3.0 * b.outline_width);
        assert!(b.min_width >= 4.0 * b.bar_height);
        assert!(b.mark_size > b.bar_height);
    }

    #[test]
    fn hangul_selects_em_tracking_for_the_whole_string() {
        let t = Tokens::DEFAULT.typography;
        assert_eq!(t.tracking("Noise cancelling", 14.0), -0.4);
        assert_eq!(t.tracking("Noise cancelling", 20.0), -0.4);
        assert_eq!(t.tracking("87 %", 12.0), -0.4);
        assert!((t.tracking("노이즈 캔슬링", 14.0) - -0.56).abs() < 1e-6);
        assert!((t.tracking("Headset 01 연결됨", 20.0) - -0.8).abs() < 1e-6);
        assert_eq!(t.tracking("", 14.0), -0.4);
    }

    #[test]
    fn hangul_detection_covers_syllables_and_jamo() {
        assert!(contains_hangul("한"));
        assert!(contains_hangul("ㄱ"));
        assert!(contains_hangul("\u{1100}\u{1161}"));
        assert!(!contains_hangul("日本語 かな"));
        assert!(!contains_hangul("Latin 123 -+%"));
    }

    #[test]
    fn type_roles_shrink_from_heading_to_label() {
        let t = Tokens::DEFAULT.typography;
        let roles = [t.heading, t.title, t.body, t.label];
        assert!(roles.windows(2).all(|pair| pair[0].size > pair[1].size));
        assert!(roles.iter().all(|role| role.line_height > role.size));
        assert!(roles.iter().all(|role| [400, 500, 600].contains(&role.weight)));
        assert!([400, 500, 600].contains(&Tokens::DEFAULT.controls.label_weight));
    }

    #[test]
    fn scrollbar_thumb_fits_its_track_and_grows_on_interaction() {
        let s = Tokens::DEFAULT.scrollbar;
        assert!(0.0 < s.thumb_width && s.thumb_width < s.thumb_active_width);
        assert!(s.thumb_inset > 0.0);
        assert!(s.track_width >= s.thumb_active_width + 2.0 * s.thumb_inset);
        assert!(s.min_thumb_length > 2.0 * s.thumb_inset + s.thumb_active_width);
    }

    #[test]
    fn scrollbar_thumb_strengthens_with_interaction_and_reads_on_every_surface() {
        let t = Tokens::DEFAULT;
        let s = t.scrollbar;
        assert!(
            0.0 < s.thumb_opacity
                && s.thumb_opacity < s.thumb_hover_opacity
                && s.thumb_hover_opacity < s.thumb_active_opacity
                && s.thumb_active_opacity <= 1.0
        );
        for c in [t.light, t.dark] {
            for surface in [c.background, c.surface, c.surface_raised] {
                let rest = tint(surface, c.on_surface, s.thumb_opacity);
                let hover = tint(surface, c.on_surface, s.thumb_hover_opacity);
                let active = tint(surface, c.on_surface, s.thumb_active_opacity);
                // Quiet at rest, clearly distinguishable from the surface, and
                // meeting 3:1 non-text contrast once interacted with.
                assert!(contrast(rest, surface) >= 1.8, "{surface:06x}");
                assert!(contrast(hover, surface) >= 3.0, "{surface:06x}");
                assert!(contrast(active, surface) >= 4.5, "{surface:06x}");
            }
        }
    }

    #[test]
    fn scrollbar_timings_are_positive() {
        let s = Tokens::DEFAULT.scrollbar;
        assert!(s.idle_ms > 0);
        assert!(s.enter_ms > 0 && s.exit_ms >= s.enter_ms);
        assert!(s.expand_ms > 0);
    }
}
