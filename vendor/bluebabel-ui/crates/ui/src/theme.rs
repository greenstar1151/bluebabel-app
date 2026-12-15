//! The active tokens and appearance, and their conversion into GPUI values.

use std::time::Duration;

use bluebabel_ui_tokens::{ColorRoles, Tokens};
use gpui::{App, Global, Hsla, Pixels, Rgba, WindowAppearance, px, rgb, transparent_black};
use gpui_base::{
    ScrollbarEntrance, ScrollbarMode, ScrollbarMotion, ScrollbarStyles, ScrollbarTheme,
};

/// Which set of colour roles is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Appearance {
    /// Dark text on light surfaces.
    #[default]
    Light,
    /// Light text on dark surfaces.
    Dark,
}

impl Appearance {
    /// Whether this is [`Appearance::Dark`].
    pub fn is_dark(self) -> bool {
        self == Appearance::Dark
    }
}

impl From<WindowAppearance> for Appearance {
    /// Vibrant window appearances map to their plain counterpart: the colour
    /// roles are opaque, so vibrancy does not change them.
    fn from(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
        }
    }
}

/// A step of the spacing scale. See
/// [`SpacingScale`](bluebabel_ui_tokens::SpacingScale) for what each step is
/// meant for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Space {
    /// No space.
    #[default]
    None,
    /// 4 px in the default tokens.
    ExtraSmall,
    /// 8 px in the default tokens.
    Small,
    /// 12 px in the default tokens.
    Medium,
    /// 16 px in the default tokens.
    Large,
    /// 24 px in the default tokens.
    ExtraLarge,
    /// 32 px in the default tokens.
    ExtraExtraLarge,
}

/// A step of the shape scale. See
/// [`ShapeScale`](bluebabel_ui_tokens::ShapeScale) for what each step is
/// meant for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Radius {
    /// 12 px in the default tokens.
    Small,
    /// 20 px in the default tokens.
    Medium,
    /// 28 px in the default tokens.
    Large,
    /// 36 px in the default tokens.
    ExtraLarge,
}

/// The density of a control: how tall its visible container is and how much
/// room its content has. [`Button`](crate::Button) and the segments of a
/// [`ButtonGroup`](crate::ButtonGroup) come in both.
///
/// The measurements of each density are the
/// [`ControlMetrics`](bluebabel_ui_tokens::ControlMetrics) of the tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ControlSize {
    /// A container as tall as the minimum pointer target.
    #[default]
    Regular,
    /// A shorter container for popovers and toolbars. The pointer target
    /// keeps the minimum height, so the control still takes that much room
    /// vertically and responds to a press just above or below its container.
    Compact,
}

/// The colour roles of the active appearance as GPUI colours.
///
/// Fields mirror [`ColorRoles`]; see it for what each role is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Window background behind every surface.
    pub background: Hsla,
    /// A workspace island resting on the background.
    pub surface: Hsla,
    /// A grouped or hovered area inside a surface.
    pub surface_raised: Hsla,
    /// Hairline separators and floating-surface boundaries.
    pub outline: Hsla,
    /// Text and icons on the three surfaces.
    pub on_surface: Hsla,
    /// Secondary text on the three surfaces.
    pub on_surface_muted: Hsla,
    /// Fill of primary actions and selected controls.
    pub accent: Hsla,
    /// Text and icons on `accent`.
    pub on_accent: Hsla,
    /// Quiet fill for related controls.
    pub accent_surface: Hsla,
    /// Text and icons on `accent_surface`.
    pub on_accent_surface: Hsla,
    /// Error text on the neutral surfaces.
    pub error: Hsla,
}

impl From<&ColorRoles> for Palette {
    fn from(roles: &ColorRoles) -> Self {
        Palette {
            background: color(roles.background),
            surface: color(roles.surface),
            surface_raised: color(roles.surface_raised),
            outline: color(roles.outline),
            on_surface: color(roles.on_surface),
            on_surface_muted: color(roles.on_surface_muted),
            accent: color(roles.accent),
            on_accent: color(roles.on_accent),
            accent_surface: color(roles.accent_surface),
            on_accent_surface: color(roles.on_accent_surface),
            error: color(roles.error),
        }
    }
}

/// The active tokens and appearance, stored as a GPUI global.
///
/// Every component reads its colours, radii, sizes and springs from this
/// value while it renders. Change it with [`Theme::set`] or
/// [`Theme::set_appearance`], which also redraw every open window. Writing
/// the global directly, with `cx.set_global` or `cx.global_mut`, redraws
/// nothing: a window keeps the old look until something else invalidates it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// The design tokens components resolve their values from.
    pub tokens: Tokens,
    /// Which of the tokens' two sets of colour roles is in use.
    pub appearance: Appearance,
}

impl Global for Theme {}

impl Theme {
    /// The installed theme.
    ///
    /// # Panics
    ///
    /// Panics when no theme is installed. Components call this while they
    /// render, so [`init`] or [`Theme::set`] must run before the first
    /// window opens.
    pub fn get(cx: &App) -> &Theme {
        cx.global::<Theme>()
    }

    /// Installs `theme` and redraws every open window with it.
    ///
    /// This is how an application uses tokens of its own: build a `Theme`
    /// from them and set it, at startup in place of [`init`] or at any later
    /// time. Windows are redrawn only when `theme` differs from the
    /// installed one.
    ///
    /// Setting a theme also writes its scrollbar tokens into gpui-base's
    /// theme, which is where gpui-base's scrollbar reads its timings.
    pub fn set(theme: Theme, cx: &mut App) {
        if !cx.has_global::<Theme>() {
            crate::feedback::register(cx);
        }
        if cx.try_global::<Theme>() == Some(&theme) {
            return;
        }
        cx.set_global(theme);
        project_scrollbar(&theme, cx);
        cx.refresh_windows();
    }

    /// Switches every window to `appearance`, keeping the installed tokens.
    ///
    /// Windows are redrawn only when the appearance differs from the active
    /// one, so this can be called from an appearance observer without
    /// checking first: `Theme::set_appearance(window.appearance(), cx)`.
    ///
    /// # Panics
    ///
    /// Panics when no theme is installed.
    pub fn set_appearance(appearance: impl Into<Appearance>, cx: &mut App) {
        let theme = Theme { appearance: appearance.into(), ..*Theme::get(cx) };
        Theme::set(theme, cx);
    }

    /// The colour roles of the active appearance, as tokens.
    pub fn colors(&self) -> &ColorRoles {
        match self.appearance {
            Appearance::Light => &self.tokens.light,
            Appearance::Dark => &self.tokens.dark,
        }
    }

    /// The colour roles of the active appearance, as GPUI colours.
    pub fn palette(&self) -> Palette {
        Palette::from(self.colors())
    }

    /// Disabled labels and icons keep opaque ink. Selected controls invert
    /// the surface and its muted text, and quiet fills let the surface show
    /// through. Each pair therefore works on nested surfaces as well.
    pub(crate) fn control_palette(&self, disabled: bool) -> Palette {
        let palette = self.palette();
        if !disabled {
            return palette;
        }
        let opacity = self.tokens.states.disabled_opacity;
        Palette {
            accent: palette.on_surface_muted,
            on_accent: palette.surface,
            accent_surface: palette.accent_surface.opacity(opacity),
            on_accent_surface: palette.on_surface_muted,
            surface_raised: palette.surface_raised.opacity(opacity),
            on_surface: palette.on_surface_muted,
            ..palette
        }
    }

    /// The length of a spacing step.
    pub fn space(&self, space: Space) -> Pixels {
        let scale = &self.tokens.spacing;
        px(match space {
            Space::None => 0.0,
            Space::ExtraSmall => scale.extra_small,
            Space::Small => scale.small,
            Space::Medium => scale.medium,
            Space::Large => scale.large,
            Space::ExtraLarge => scale.extra_large,
            Space::ExtraExtraLarge => scale.extra_extra_large,
        })
    }

    /// The corner radius of a shape step.
    pub fn radius(&self, radius: Radius) -> Pixels {
        let scale = &self.tokens.shape;
        px(match radius {
            Radius::Small => scale.small,
            Radius::Medium => scale.medium,
            Radius::Large => scale.large,
            Radius::ExtraLarge => scale.extra_large,
        })
    }
}

/// Read access to the installed [`Theme`] from a GPUI context.
pub trait ActiveTheme {
    /// The installed theme. Panics like [`Theme::get`] when there is none.
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        Theme::get(self)
    }
}

/// Converts a 0xRRGGBB token into a GPUI colour.
pub fn color(token: u32) -> Hsla {
    let rgba: Rgba = rgb(token);
    rgba.into()
}

/// Interpolates from `from` to `to` in sRGB, channel by channel, alpha
/// included. `t` is clamped to `0..=1`, so a spring that passes its target
/// cannot push a colour out of range.
///
/// GPUI colours are HSL; interpolating hue and saturation between two greys
/// and a tinted colour would pass through unrelated hues, which sRGB
/// interpolation does not.
pub fn mix(from: Hsla, to: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let (a, b) = (Rgba::from(from), Rgba::from(to));
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    Rgba { r: lerp(a.r, b.r), g: lerp(a.g, b.g), b: lerp(a.b, b.b), a: lerp(a.a, b.a) }.into()
}

/// Builds the gpui-base scrollbar timing projected from `theme`.
pub(crate) fn scrollbar_motion(theme: &Theme) -> ScrollbarMotion {
    let s = theme.tokens.scrollbar;
    ScrollbarMotion::default()
        .with_idle(Duration::from_millis(s.idle_ms))
        .with_enter(Duration::from_millis(s.enter_ms))
        .with_exit(Duration::from_millis(s.exit_ms))
        .with_expand(Duration::from_millis(s.expand_ms))
        .with_entrance(ScrollbarEntrance::Fade)
        .with_thumb_hover_entrance(ScrollbarEntrance::Fade)
}

/// Builds the gpui-base scrollbar paint styles projected from `theme`.
pub(crate) fn scrollbar_styles(theme: &Theme) -> ScrollbarStyles {
    let s = theme.tokens.scrollbar;
    let ink = theme.palette().on_surface;
    let clear = transparent_black();
    // gpui-base clamps the thumb radius to half its painted thickness on every
    // frame, so passing at least the widest thickness keeps full pill rounding
    // across resting, hovered, dragged and animating widths.
    let full_radius = px(s.thumb_width.max(s.thumb_active_width));
    let inset = px(s.thumb_inset);
    let min_length = px(s.min_thumb_length);
    ScrollbarStyles::default()
        .track(|track| track.width(px(s.track_width)).bg(clear).border_color(clear))
        .track_hover(|track| track.bg(clear).border_color(clear))
        .track_active(|track| track.bg(clear).border_color(clear))
        .thumb(|thumb| {
            thumb
                .bg(ink.opacity(s.thumb_opacity))
                .width(px(s.thumb_width))
                .inset(inset)
                .radius(full_radius)
                .min_length(min_length)
        })
        .thumb_hover(|thumb| {
            thumb
                .bg(ink.opacity(s.thumb_hover_opacity))
                .width(px(s.thumb_active_width))
                .inset(inset)
                .radius(full_radius)
                .min_length(min_length)
        })
        .thumb_active(|thumb| {
            thumb
                .bg(ink.opacity(s.thumb_active_opacity))
                .width(px(s.thumb_active_width))
                .inset(inset)
                .radius(full_radius)
                .min_length(min_length)
        })
}

fn project_scrollbar(theme: &Theme, cx: &mut App) {
    gpui_base::Theme::global_mut(cx).scrollbar = ScrollbarTheme::new()
        .with_mode(ScrollbarMode::Hover)
        .with_motion(scrollbar_motion(theme))
        .with_styles(scrollbar_styles(theme));
}

/// Installs the default tokens with the given appearance.
///
/// Call it at startup, before a window opens: components read the theme
/// while they render. An application with tokens of its own calls
/// [`Theme::set`] instead.
///
/// The components also need `gpui_base::init` (or `gpui_kit::init`, which
/// calls it) to have run, in either order. Without it they still draw and
/// respond to the pointer, but Tab does not move focus, because gpui-base
/// binds the keys, and the system's reduced-motion preference is not read.
///
/// gpui-base reads that preference when it initialises. On macOS and Windows
/// a change made while the application runs is picked up only by calling
/// `gpui_base::apply_system_reduce_motion`; an application that stays open
/// for long calls it when it shows a window or popover.
pub fn init(appearance: impl Into<Appearance>, cx: &mut App) {
    Theme::set(Theme { tokens: Tokens::DEFAULT, appearance: appearance.into() }, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::hsla;

    fn close(a: Hsla, b: Hsla) -> bool {
        let (a, b) = (Rgba::from(a), Rgba::from(b));
        [(a.r, b.r), (a.g, b.g), (a.b, b.b), (a.a, b.a)]
            .iter()
            .all(|(a, b)| (a - b).abs() < 1.5 / 255.0)
    }

    #[test]
    fn appearance_follows_the_window() {
        assert_eq!(Appearance::from(WindowAppearance::Light), Appearance::Light);
        assert_eq!(Appearance::from(WindowAppearance::VibrantLight), Appearance::Light);
        assert_eq!(Appearance::from(WindowAppearance::Dark), Appearance::Dark);
        assert_eq!(Appearance::from(WindowAppearance::VibrantDark), Appearance::Dark);
    }

    #[test]
    fn colors_and_palette_follow_the_appearance() {
        let mut theme = Theme { tokens: Tokens::DEFAULT, appearance: Appearance::Light };
        assert_eq!(theme.colors(), &Tokens::DEFAULT.light);
        assert_eq!(theme.palette().surface, color(Tokens::DEFAULT.light.surface));
        theme.appearance = Appearance::Dark;
        assert_eq!(theme.colors(), &Tokens::DEFAULT.dark);
        assert_eq!(theme.palette().on_accent, color(Tokens::DEFAULT.dark.on_accent));
    }

    #[test]
    fn palette_keeps_accent_equal_to_foreground() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let palette = Theme { tokens: Tokens::DEFAULT, appearance }.palette();
            assert_eq!(palette.accent, palette.on_surface);
        }
    }

    #[test]
    fn disabled_controls_keep_their_labels_and_values_legible_on_each_surface() {
        fn luminance(color: Hsla) -> f32 {
            let linear = |v: f32| {
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            let rgb = Rgba::from(color);
            0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
        }
        let contrast = |a, b| {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for appearance in [Appearance::Light, Appearance::Dark] {
            let theme = Theme { tokens: Tokens::DEFAULT, appearance };
            let palette = theme.palette();
            let disabled = theme.control_palette(true);
            assert_eq!(theme.control_palette(false), palette);
            assert_ne!(disabled.accent, palette.accent);
            assert_ne!(disabled.on_surface, palette.on_surface);
            assert!(disabled.on_accent.is_opaque() && disabled.on_accent_surface.is_opaque());
            assert!(contrast(disabled.on_accent, disabled.accent) >= 4.5);
            for surface in [palette.background, palette.surface, palette.surface_raised] {
                let tonal = surface.blend(disabled.accent_surface);
                let off_track = surface.blend(disabled.surface_raised);
                assert!(contrast(disabled.on_accent_surface, tonal) >= 4.5);
                assert!(contrast(disabled.on_surface, surface) >= 4.5);
                assert!(contrast(disabled.on_surface_muted, off_track) >= 3.0);
                assert!(contrast(disabled.accent, surface) >= 3.0);
            }
        }
    }

    #[test]
    fn space_and_radius_resolve_from_the_scales() {
        let theme = Theme { tokens: Tokens::DEFAULT, appearance: Appearance::Light };
        assert_eq!(theme.space(Space::None), px(0.0));
        assert_eq!(theme.space(Space::Small), px(8.0));
        assert_eq!(theme.space(Space::ExtraExtraLarge), px(32.0));
        assert_eq!(theme.radius(Radius::Small), px(12.0));
        assert_eq!(theme.radius(Radius::ExtraLarge), px(36.0));
    }

    struct Counter(std::rc::Rc<std::cell::Cell<usize>>);

    impl gpui::Render for Counter {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            self.0.set(self.0.get() + 1);
            gpui::div()
        }
    }

    #[gpui::test]
    fn setting_a_theme_redraws_open_windows_only_when_it_differs(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| init(Appearance::Light, cx));
        let renders = std::rc::Rc::new(std::cell::Cell::new(0));
        let (_, cx) = cx.add_window_view({
            let renders = renders.clone();
            move |_, _| Counter(renders)
        });
        cx.run_until_parked();
        let drawn = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            renders.get()
        };
        let before = drawn(cx);

        cx.update(|_, cx| Theme::set_appearance(WindowAppearance::Dark, cx));
        let after_appearance = drawn(cx);
        assert!(after_appearance > before);
        assert_eq!(cx.update(|_, cx| Theme::get(cx).appearance), Appearance::Dark);

        let mut tokens = Tokens::DEFAULT;
        tokens.shape.small = 6.0;
        cx.update(|_, cx| Theme::set(Theme { tokens, appearance: Appearance::Dark }, cx));
        let after_tokens = drawn(cx);
        assert!(after_tokens > after_appearance);
        assert_eq!(cx.update(|_, cx| Theme::get(cx).radius(Radius::Small)), px(6.0));

        // The same theme again leaves the windows alone.
        cx.update(|_, cx| Theme::set(Theme { tokens, appearance: Appearance::Dark }, cx));
        cx.update(|_, cx| Theme::set_appearance(Appearance::Dark, cx));
        assert_eq!(drawn(cx), after_tokens);
    }

    #[test]
    fn color_reads_rgb_channels() {
        let c = Rgba::from(color(0xff8000));
        assert!((c.r - 1.0).abs() < 1e-3 && (c.g - 128.0 / 255.0).abs() < 1e-3 && c.b.abs() < 1e-3);
        assert_eq!(c.a, 1.0);
    }

    #[test]
    fn mix_interpolates_in_srgb_and_clamps() {
        let (black, white) = (color(0x000000), color(0xffffff));
        assert!(close(mix(black, white, 0.0), black));
        assert!(close(mix(black, white, 1.0), white));
        assert!(close(mix(black, white, 0.5), color(0x808080)));
        assert!(close(mix(black, white, -0.3), black));
        assert!(close(mix(black, white, 1.7), white));
        // A grey and a tinted colour meet halfway per channel, not via hue.
        assert!(close(mix(color(0x202020), color(0xad3026), 0.5), color(0x662823)));
        let clear = hsla(0.0, 0.0, 0.0, 0.0);
        assert!((mix(clear, black, 0.25).a - 0.25).abs() < 1e-3);
    }

    #[gpui::test]
    fn setting_a_theme_projects_scrollbar_defaults_to_base(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            init(Appearance::Light, cx);
            let base = gpui_base::Theme::global(cx);
            assert_eq!(base.scrollbar.mode(), ScrollbarMode::Hover);
            assert_eq!(
                base.scrollbar.motion().idle(),
                Duration::from_millis(Tokens::DEFAULT.scrollbar.idle_ms)
            );
            assert_eq!(
                base.scrollbar.motion().enter(),
                Duration::from_millis(Tokens::DEFAULT.scrollbar.enter_ms)
            );
            assert_eq!(
                base.scrollbar.motion().exit(),
                Duration::from_millis(Tokens::DEFAULT.scrollbar.exit_ms)
            );
            assert_eq!(
                base.scrollbar.motion().expand(),
                Duration::from_millis(Tokens::DEFAULT.scrollbar.expand_ms)
            );

            let mut custom = Tokens::DEFAULT;
            custom.scrollbar.idle_ms = 900;
            Theme::set(Theme { tokens: custom, appearance: Appearance::Dark }, cx);
            assert_eq!(
                gpui_base::Theme::global(cx).scrollbar.motion().idle(),
                Duration::from_millis(900)
            );
        });
    }
}
