//! The battery readout.

use std::rc::Rc;

use bluebabel_ui_tokens::BatteryTokens;
use gpui::{
    App, BorderStyle, Bounds, Corners, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, PathBuilder, Pixels, RenderOnce, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, point,
    prelude::FluentBuilder as _, px, quad, size, transparent_black,
};
use gpui_base::TestSupportExt as _;

use crate::{
    motion::{self, Speed},
    text::Text,
    theme::{Palette, Space, Theme},
};

type Describe = Rc<dyn Fn(&BatteryReading) -> SharedString>;

/// How finely a device reports a battery level, which decides how the level
/// is written.
///
/// A readout must not suggest more precision than the device has: a headset
/// that reports four buckets does not know that it is at 75 percent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BatteryResolution {
    /// Whole percent. The level is written as given: `87%`.
    #[default]
    Percent,
    /// Steps of ten. The level is rounded to the nearest ten: `90%`. The
    /// rounded level is the reading in every respect: it is what the bar
    /// shows and what is compared with the low threshold, so with a
    /// threshold of 20 a level of 24 is low and one of 25 is not.
    Tens,
    /// A few buckets, such as low, medium and high, each passed in as a
    /// representative level. The level is written as approximate: `~75%`.
    Coarse,
}

/// The charge of one battery: a device, one earbud or a charging case.
///
/// ```ignore
/// Battery::new("left").label("Left").level(self.left.level).charging(self.left.charging)
/// ```
///
/// # Inputs
///
/// [`level`](Self::level) is a percentage from 0 to 100, or `None` while it
/// is not known. An unknown level is written as a dash over a dashed, empty
/// bar and never as zero, because an empty battery and a missing reading call
/// for different actions.
///
/// [`resolution`](Self::resolution) says how finely the device reports and
/// decides how the number is written; see [`BatteryResolution`].
///
/// [`charging`](Self::charging) adds a bolt after the number.
///
/// [`stale`](Self::stale) marks a level kept from an earlier connection. It
/// is drawn in the muted foreground with the bar's level as an outline
/// instead of a fill. A stale reading never shows the bolt, whatever its
/// level, since whether the battery is charging is not known any more.
///
/// A level at or below the low threshold of the tokens, on a battery that is
/// not charging, is low: the bar takes the error colour and an exclamation
/// mark follows the number, so the state does not depend on telling the
/// colours apart. The threshold applies to the level as it is written.
///
/// # Accessibility
///
/// Each readout exposes one non-focusable meter. Its name identifies the
/// battery ("Left battery") and its value describes the reading ("12 percent,
/// low"). The numeric range is 0 to 100. An unknown level has a description
/// and no numeric value.
///
/// Both are English by default. An interface in another language passes the
/// name with [`accessibility_label`](Self::accessibility_label) and the
/// words for the value with [`describe`](Self::describe), which receives
/// the [`BatteryReading`] the readout shows.
///
/// # Appearance and size
///
/// The component label, when there is one, is set above the number, and the
/// level bar below it. The number uses tabular numerals. When the level
/// changes the number changes at once and the bar follows without passing
/// the level; under reduced motion the bar changes at once too.
///
/// The bar is filled in proportion to the level, with two exceptions at
/// its start: a level of zero has no fill, and any level above zero fills
/// at least a dot as wide as the bar is tall, so that one percent can be
/// told from none. A bar is therefore not to scale below that dot's share
/// of its width, about a tenth at the smallest readout.
///
/// The readout is as wide as its content and at least the minimum readout
/// width of the tokens. With [`full_width`](Self::full_width) it fills its
/// container and the bar spans it. Use [`BatteryRow`] to set several
/// readouts side by side.
#[derive(IntoElement)]
pub struct Battery {
    id: ElementId,
    level: Option<u8>,
    charging: bool,
    stale: bool,
    resolution: BatteryResolution,
    label: Option<SharedString>,
    full_width: bool,
    accessibility_label: Option<SharedString>,
    describe: Option<Describe>,
    /// Keeps the height of a label line when there is no label, so that the
    /// readouts of a row line up.
    reserves_label: bool,
}

impl Battery {
    /// A readout of an unknown level.
    ///
    /// The id keys the motion of the readout's bar. It must be unique among
    /// the elements rendered within the same parent id and stable between
    /// frames.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Battery {
            id: id.into(),
            level: None,
            charging: false,
            stale: false,
            resolution: BatteryResolution::default(),
            label: None,
            full_width: false,
            accessibility_label: None,
            describe: None,
            reserves_label: false,
        }
    }

    /// Sets the level in percent, or `None` for a level that is not known.
    /// A level above 100 is shown as 100.
    pub fn level(mut self, level: impl Into<Option<u8>>) -> Self {
        self.level = level.into();
        self
    }

    /// Sets whether the battery is charging.
    pub fn charging(mut self, charging: bool) -> Self {
        self.charging = charging;
        self
    }

    /// Sets whether the level was kept from an earlier connection instead of
    /// being reported by the device as it is connected.
    ///
    /// A stale reading is not shown as charging. For an unknown level that
    /// is all it does: there is no level to mark as kept.
    pub fn stale(mut self, stale: bool) -> Self {
        self.stale = stale;
        self
    }

    /// Sets how finely the device reports the level.
    pub fn resolution(mut self, resolution: BatteryResolution) -> Self {
        self.resolution = resolution;
        self
    }

    /// Names the component the battery belongs to, such as "Left", "Right"
    /// or "Case". Leave it out for a device with a single battery.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Makes the readout fill the width of its container.
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Sets the name reported to assistive technology, which says which
    /// battery this is. The default is the label followed by "battery", or
    /// "Battery" alone. The level and the state are not part of the name;
    /// they are reported as the value, see [`describe`](Self::describe).
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Sets how the reading is put into words for assistive technology.
    ///
    /// `describe` receives what the readout shows and returns the words for
    /// the level and the state, which are reported as the readout's value.
    /// The default writes English: "82 percent", "about 75 percent, low",
    /// "64 percent, charging", "12 percent, low, last known level", "level
    /// unknown". State every field of the reading that is set, so that
    /// nothing shown by a mark or a colour alone goes unsaid.
    ///
    /// ```ignore
    /// Battery::new("left").label("왼쪽").accessibility_label("왼쪽 배터리").describe(|reading| {
    ///     match reading.level {
    ///         Some(level) if reading.low => format!("{level}퍼센트, 부족"),
    ///         Some(level) => format!("{level}퍼센트"),
    ///         None => "알 수 없음".to_owned(),
    ///     }
    /// })
    /// ```
    pub fn describe<S: Into<SharedString>>(
        mut self,
        describe: impl Fn(&BatteryReading) -> S + 'static,
    ) -> Self {
        self.describe = Some(Rc::new(move |reading| describe(reading).into()));
        self
    }
}

/// Battery readouts side by side in columns of equal width, as for the left
/// earbud, the right earbud and the case.
///
/// ```ignore
/// BatteryRow::new()
///     .battery(Battery::new("left").label("Left").level(82))
///     .battery(Battery::new("right").label("Right").level(79))
///     .battery(Battery::new("case").label("Case").level(45).charging(true))
/// ```
///
/// The row fills the width of its container. Every readout fills its column,
/// so the numbers start at the same place in each column and the bars have
/// one length. When some readouts have a label and others do not, those
/// without keep the height of the label line, so that the numbers and the
/// bars stay on one line across the row.
#[derive(IntoElement, Default)]
pub struct BatteryRow {
    batteries: Vec<Battery>,
}

impl BatteryRow {
    /// A row without readouts.
    pub fn new() -> Self {
        BatteryRow::default()
    }

    /// Adds a readout after those already added.
    pub fn battery(mut self, battery: Battery) -> Self {
        self.batteries.push(battery);
        self
    }

    /// Adds several readouts in order.
    pub fn batteries(mut self, batteries: impl IntoIterator<Item = Battery>) -> Self {
        self.batteries.extend(batteries);
        self
    }
}

impl RenderOnce for BatteryRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let labelled = self.batteries.iter().any(|battery| battery.label.is_some());
        div()
            .grid()
            .grid_cols(self.batteries.len().max(1) as u16)
            .gap(Theme::get(cx).space(Space::Large))
            .w_full()
            .children(self.batteries.into_iter().map(|mut battery| {
                battery.full_width = true;
                battery.reserves_label = labelled;
                battery
            }))
    }
}

/// What a [`Battery`] shows, derived from its inputs.
///
/// This is the reading after the rules of the readout have been applied:
/// the level is the one that is written, and the flags are those that are
/// shown. [`Battery::describe`] receives it to put it into words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BatteryReading {
    /// The level in percent as it is written, at most 100 and rounded to
    /// the resolution, or `None` when it is not known.
    pub level: Option<u8>,
    /// Whether the level stands for a bucket and is written as approximate.
    pub approximate: bool,
    /// Whether the battery is shown as charging. Never set together with
    /// `stale`, nor with `low`.
    pub charging: bool,
    /// Whether the level is shown as low: it is at or below the low
    /// threshold of the tokens and the battery is not shown as charging.
    pub low: bool,
    /// Whether a known level is shown as kept from an earlier connection.
    pub stale: bool,
}

impl BatteryReading {
    /// The reading for a battery at `level`, where levels up to `low_level`
    /// count as low.
    ///
    /// A battery that is charging is not shown as low: the condition is
    /// already being dealt with. A stale reading is not shown as charging,
    /// because that state is not known any more, but it keeps being low.
    /// A level that is not known cannot be marked as kept from earlier.
    fn new(
        level: Option<u8>,
        resolution: BatteryResolution,
        charging: bool,
        stale: bool,
        low_level: u8,
    ) -> Self {
        let level = level.map(|level| written_level(level, resolution));
        let charging = charging && !stale;
        BatteryReading {
            level,
            approximate: level.is_some() && resolution == BatteryResolution::Coarse,
            charging,
            low: !charging && level.is_some_and(|level| level <= low_level),
            stale: stale && level.is_some(),
        }
    }

    /// The number as it is set in the readout.
    fn text(&self) -> String {
        match self.level {
            None => "–".into(),
            Some(level) if self.approximate => format!("~{level}%"),
            Some(level) => format!("{level}%"),
        }
    }

    /// How much of the bar is filled, from 0 to 1.
    fn fraction(&self) -> f32 {
        self.level.map_or(0.0, |level| f32::from(level) / 100.0)
    }

    fn meter(&self, id: ElementId, name: SharedString, words: SharedString) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Meter)
            .aria_label(name)
            .aria_value(words)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(100.0)
            .when_some(self.level, |meter, level| meter.aria_numeric_value(f64::from(level)))
    }

    /// The level and the state in English words.
    fn description(&self) -> String {
        let mut words = match self.level {
            None => "level unknown".to_owned(),
            Some(level) if self.approximate => format!("about {level} percent"),
            Some(level) => format!("{level} percent"),
        };
        for (applies, word) in
            [(self.low, ", low"), (self.charging, ", charging"), (self.stale, ", last known level")]
        {
            if applies {
                words.push_str(word);
            }
        }
        words
    }

    /// The mark set after the number.
    fn mark(&self) -> Option<Mark> {
        if self.charging {
            Some(Mark::Charging)
        } else if self.low {
            Some(Mark::Low)
        } else {
            None
        }
    }
}

/// The level as it is written at `resolution`, at most 100.
fn written_level(level: u8, resolution: BatteryResolution) -> u8 {
    let level = level.min(100);
    match resolution {
        BatteryResolution::Percent | BatteryResolution::Coarse => level,
        BatteryResolution::Tens => (level + 5) / 10 * 10,
    }
}

/// The width of the filled part of a bar `width` wide at `fraction`.
///
/// A level above zero keeps at least the width of a dot, so that one percent
/// can be told from none.
fn fill_width(tokens: &BatteryTokens, width: f32, fraction: f32) -> f32 {
    if fraction <= 0.0 || width <= 0.0 {
        return 0.0;
    }
    (width * fraction.min(1.0)).max(tokens.bar_height).min(width)
}

/// A mark that states a condition without relying on colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    /// A bolt.
    Charging,
    /// An exclamation mark.
    Low,
}

/// The outline of the bolt in a unit square, clockwise from its top.
const BOLT: [(f32, f32); 6] =
    [(0.60, 0.0), (0.16, 0.57), (0.46, 0.57), (0.38, 1.0), (0.84, 0.41), (0.54, 0.41)];

impl Mark {
    fn paint(self, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
        let at = |x: f32, y: f32| {
            point(bounds.left() + bounds.size.width * x, bounds.top() + bounds.size.height * y)
        };
        match self {
            Mark::Charging => {
                let mut bolt = PathBuilder::fill();
                let outline: Vec<_> = BOLT.iter().map(|(x, y)| at(*x, *y)).collect();
                bolt.add_polygon(&outline, true);
                // A path that cannot be built has no area to paint.
                if let Ok(bolt) = bolt.build() {
                    window.paint_path(bolt, color);
                }
            }
            Mark::Low => {
                let stroke = bounds.size.width / 7.;
                let bar = Bounds::from_corners(at(0.5, 0.08), at(0.5, 0.64));
                let dot = Bounds::centered_at(at(0.5, 0.86), size(stroke * 2., stroke * 2.));
                let bar = Bounds::new(
                    point(bar.left() - stroke, bar.top()),
                    size(stroke * 2., bar.size.height),
                );
                for part in [bar, dot] {
                    window.paint_quad(fill(part, color).corner_radii(stroke));
                }
            }
        }
    }
}

/// The English name of the readout whose component is `label`.
fn default_name(label: Option<&str>) -> String {
    match label {
        Some(label) => format!("{label} battery"),
        None => "Battery".to_owned(),
    }
}

/// How the bar draws the level.
#[derive(Clone, Copy, Debug, PartialEq)]
enum BarStyle {
    /// A level that is not known: a dashed outline and no fill.
    Unknown { outline: Hsla },
    /// A reported level: a solid fill.
    Reported { track: Hsla, level: Hsla },
    /// A level kept from earlier: an outline in place of the fill.
    Stale { track: Hsla, outline: Hsla },
}

/// The colour of the number and of the readout's text: muted for a level
/// kept from earlier.
fn ink(reading: &BatteryReading, palette: &Palette) -> Hsla {
    if reading.stale { palette.on_surface_muted } else { palette.on_surface }
}

/// The colour of the level and of the mark: the error colour for a low
/// level that is current, the ink otherwise.
fn emphasis(reading: &BatteryReading, palette: &Palette) -> Hsla {
    if reading.low && !reading.stale { palette.error } else { ink(reading, palette) }
}

/// How the bar of `reading` is drawn. An unknown level is never drawn like
/// an empty one: it has no track to be empty in.
fn bar_style(reading: &BatteryReading, palette: &Palette, track_tint: f32) -> BarStyle {
    let track = palette.on_surface.opacity(track_tint);
    let emphasis = emphasis(reading, palette);
    match reading {
        BatteryReading { level: None, .. } => {
            BarStyle::Unknown { outline: palette.on_surface_muted }
        }
        BatteryReading { stale: true, .. } => BarStyle::Stale { track, outline: emphasis },
        _ => BarStyle::Reported { track, level: emphasis },
    }
}

fn paint_bar(
    bounds: Bounds<Pixels>,
    tokens: &BatteryTokens,
    fraction: f32,
    style: BarStyle,
    window: &mut Window,
) {
    let radius = Corners::all(bounds.size.height / 2.);
    let outline_width = px(tokens.outline_width);
    let filled = Bounds::new(
        bounds.origin,
        size(px(fill_width(tokens, f32::from(bounds.size.width), fraction)), bounds.size.height),
    );
    let has_level = filled.size.width > px(0.);
    match style {
        BarStyle::Unknown { outline } => window.paint_quad(quad(
            bounds,
            radius,
            transparent_black(),
            outline_width,
            outline,
            BorderStyle::Dashed,
        )),
        BarStyle::Reported { track, level } => {
            window.paint_quad(fill(bounds, track).corner_radii(radius));
            if has_level {
                window.paint_quad(fill(filled, level).corner_radii(radius));
            }
        }
        BarStyle::Stale { track, outline } => {
            window.paint_quad(fill(bounds, track).corner_radii(radius));
            if has_level {
                window.paint_quad(quad(
                    filled,
                    radius,
                    transparent_black(),
                    outline_width,
                    outline,
                    BorderStyle::Solid,
                ));
            }
        }
    }
}

impl RenderOnce for Battery {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let palette = theme.palette();
        let tokens = theme.tokens.battery;

        let reading = BatteryReading::new(
            self.level,
            self.resolution,
            self.charging,
            self.stale,
            tokens.low_level,
        );
        let name =
            self.accessibility_label.unwrap_or_else(|| default_name(self.label.as_deref()).into());
        let words = match &self.describe {
            Some(describe) => describe(&reading),
            None => reading.description().into(),
        };

        // The number is exact at once; only the bar travels, on a spring
        // that cannot pass the level it is heading for.
        let fraction = motion::animate_fraction(
            (self.id.clone(), "level"),
            reading.fraction(),
            motion::effects(Speed::Default, cx),
            window,
            cx,
        );

        let ink = ink(&reading, &palette);
        let emphasis = emphasis(&reading, &palette);
        let style = bar_style(&reading, &palette, theme.tokens.controls.track_tint);

        let label_line = px(theme.tokens.typography.label.line_height);
        let mark = reading.mark().map(|mark| {
            canvas(|_, _, _| (), move |bounds, _, window, _| mark.paint(bounds, emphasis, window))
                .flex_none()
                .size(px(tokens.mark_size))
        });
        let bar = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| paint_bar(bounds, &tokens, fraction, style, window),
        )
        .w_full()
        .h(px(tokens.bar_height));

        reading
            .meter(self.id, name, words)
            .test_support()
            .flex()
            .flex_col()
            .min_w(px(tokens.min_width))
            .map(|readout| if self.full_width { readout.w_full() } else { readout.flex_none() })
            .text_color(ink)
            .map(|readout| match self.label {
                Some(label) => readout.child(Text::label(label).muted().truncate()),
                None if self.reserves_label => readout.child(div().h(label_line)),
                None => readout,
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space(Space::ExtraSmall))
                    .child(Text::title(reading.text()).tabular())
                    .children(mark),
            )
            .child(div().pt(theme.space(Space::ExtraSmall)).child(bar))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Stage;
    use bluebabel_ui_tokens::Tokens;
    use gpui::{Context, FocusHandle, Render, TestAppContext};

    const TOKENS: BatteryTokens = Tokens::DEFAULT.battery;
    const LOW: u8 = TOKENS.low_level;

    fn reading(level: impl Into<Option<u8>>, resolution: BatteryResolution) -> BatteryReading {
        BatteryReading::new(level.into(), resolution, false, false, LOW)
    }

    #[test]
    fn the_resolution_decides_how_the_level_is_written() {
        use BatteryResolution::{Coarse, Percent, Tens};
        assert_eq!(reading(87, Percent).text(), "87%");
        assert_eq!(reading(87, Tens).text(), "90%");
        assert_eq!(reading(75, Coarse).text(), "~75%");
        assert_eq!(reading(100, Percent).text(), "100%");
        assert_eq!(reading(0, Percent).text(), "0%");
        assert_eq!(reading(100, Coarse).text(), "~100%");
    }

    #[test]
    fn tens_round_to_the_nearest_ten() {
        let tens = |level| written_level(level, BatteryResolution::Tens);
        assert_eq!([tens(0), tens(4), tens(5), tens(14), tens(15)], [0, 0, 10, 10, 20]);
        assert_eq!([tens(84), tens(85), tens(94), tens(95), tens(100)], [80, 90, 90, 100, 100]);
    }

    #[test]
    fn a_level_above_the_range_is_written_as_full() {
        for resolution in
            [BatteryResolution::Percent, BatteryResolution::Tens, BatteryResolution::Coarse]
        {
            assert_eq!(written_level(101, resolution), 100);
            assert_eq!(written_level(255, resolution), 100);
        }
        assert_eq!(reading(255, BatteryResolution::Percent).fraction(), 1.0);
    }

    #[test]
    fn an_unknown_level_is_a_placeholder_and_never_a_zero() {
        for resolution in
            [BatteryResolution::Percent, BatteryResolution::Tens, BatteryResolution::Coarse]
        {
            let unknown = reading(None, resolution);
            assert_eq!(unknown.text(), "–");
            assert!(!unknown.text().contains('0') && !unknown.text().contains('%'));
            assert_eq!(unknown.fraction(), 0.0);
            assert!(!unknown.low && !unknown.approximate);
            assert_eq!(unknown.mark(), None);
        }
        // An empty battery is a different reading from an unknown one.
        let empty = reading(0, BatteryResolution::Percent);
        assert_ne!(empty, reading(None, BatteryResolution::Percent));
        assert!(empty.low);
    }

    #[test]
    fn low_starts_at_the_threshold() {
        let percent = BatteryResolution::Percent;
        assert!(reading(0, percent).low);
        assert!(reading(LOW - 1, percent).low);
        assert!(reading(LOW, percent).low);
        assert!(!reading(LOW + 1, percent).low);
        assert!(!reading(100, percent).low);
        // What is written decides: 24 in tens is written as 20.
        assert!(reading(24, BatteryResolution::Tens).low);
        assert!(!reading(25, BatteryResolution::Tens).low);
        assert_eq!(reading(LOW, percent).mark(), Some(Mark::Low));
        assert_eq!(reading(LOW + 1, percent).mark(), None);
    }

    #[test]
    fn charging_replaces_the_low_warning() {
        let charging = BatteryReading::new(Some(5), BatteryResolution::Percent, true, false, LOW);
        assert!(charging.charging && !charging.low);
        assert_eq!(charging.mark(), Some(Mark::Charging));
    }

    #[test]
    fn a_stale_level_is_not_charging_but_stays_low() {
        let stale = BatteryReading::new(Some(5), BatteryResolution::Percent, true, true, LOW);
        assert!(stale.stale && !stale.charging && stale.low);
        assert_eq!(stale.mark(), Some(Mark::Low));
        let stale = BatteryReading::new(Some(64), BatteryResolution::Percent, true, true, LOW);
        assert_eq!(stale.mark(), None);
        // A level that is not known cannot be marked as kept, but what was
        // known about charging is just as old.
        let unknown = BatteryReading::new(None, BatteryResolution::Percent, true, true, LOW);
        assert!(!unknown.stale && !unknown.charging);
        assert_eq!(unknown.mark(), None);
        assert_eq!(unknown.description(), "level unknown");
    }

    #[test]
    fn an_unknown_level_is_never_drawn_like_an_empty_one() {
        use crate::theme::Appearance;
        let tint = Tokens::DEFAULT.controls.track_tint;
        for appearance in [Appearance::Light, Appearance::Dark] {
            let palette = Theme { tokens: Tokens::DEFAULT, appearance }.palette();
            let percent = BatteryResolution::Percent;
            let style = |reading: BatteryReading| bar_style(&reading, &palette, tint);
            let track = palette.on_surface.opacity(tint);

            assert_eq!(
                style(reading(None, percent)),
                BarStyle::Unknown { outline: palette.on_surface_muted }
            );
            // An empty battery has a track, in the low colour.
            assert_eq!(
                style(reading(0, percent)),
                BarStyle::Reported { track, level: palette.error }
            );
            assert_eq!(
                style(reading(82, percent)),
                BarStyle::Reported { track, level: palette.on_surface }
            );
            // Charging takes the warning away; a kept level is an outline in
            // the muted foreground, low or not.
            let state = |level, charging, stale| {
                style(BatteryReading::new(Some(level), percent, charging, stale, LOW))
            };
            assert_eq!(
                state(5, true, false),
                BarStyle::Reported { track, level: palette.on_surface }
            );
            for level in [5, 64] {
                assert_eq!(
                    state(level, false, true),
                    BarStyle::Stale { track, outline: palette.on_surface_muted }
                );
            }
            // Unknown wins over stale: there is no level to outline.
            assert_eq!(
                style(BatteryReading::new(None, percent, false, true, LOW)),
                BarStyle::Unknown { outline: palette.on_surface_muted }
            );
        }
    }

    #[test]
    fn the_description_states_level_and_state() {
        let percent = BatteryResolution::Percent;
        let describe = |level: Option<u8>, charging, stale| {
            BatteryReading::new(level, percent, charging, stale, LOW).description()
        };
        assert_eq!(describe(Some(82), false, false), "82 percent");
        assert_eq!(describe(Some(45), true, false), "45 percent, charging");
        assert_eq!(describe(Some(12), false, false), "12 percent, low");
        assert_eq!(describe(Some(64), true, true), "64 percent, last known level");
        assert_eq!(describe(Some(12), false, true), "12 percent, low, last known level");
        assert_eq!(describe(None, false, false), "level unknown");
        assert_eq!(describe(None, true, false), "level unknown, charging");
        assert_eq!(reading(75, BatteryResolution::Coarse).description(), "about 75 percent");
        // What is written is what is said: 24 in tens is 20, which is low.
        assert_eq!(reading(87, BatteryResolution::Tens).description(), "90 percent");
        assert_eq!(reading(24, BatteryResolution::Tens).description(), "20 percent, low");
    }

    #[test]
    fn the_name_says_which_battery_it_is() {
        assert_eq!(default_name(Some("Left")), "Left battery");
        assert_eq!(default_name(None), "Battery");
    }

    #[test]
    fn the_bar_fills_in_proportion_and_keeps_one_percent_visible() {
        assert_eq!(fill_width(&TOKENS, 200.0, 0.0), 0.0);
        assert_eq!(fill_width(&TOKENS, 200.0, 0.5), 100.0);
        assert_eq!(fill_width(&TOKENS, 200.0, 1.0), 200.0);
        assert_eq!(fill_width(&TOKENS, 200.0, 0.01), TOKENS.bar_height);
        // Out of range, and a bar with no width.
        assert_eq!(fill_width(&TOKENS, 200.0, 1.4), 200.0);
        assert_eq!(fill_width(&TOKENS, 200.0, -0.2), 0.0);
        assert_eq!(fill_width(&TOKENS, 0.0, 0.5), 0.0);
        assert_eq!(fill_width(&TOKENS, 4.0, 0.5), 4.0);
    }

    struct Harness {
        focus: FocusHandle,
        level: Option<u8>,
        charging: bool,
        stale: bool,
        labels: [Option<&'static str>; 3],
        /// Whether the single readout is named and described in Korean.
        korean: bool,
        resolution: BatteryResolution,
    }

    fn korean(reading: &BatteryReading) -> String {
        let mut words = match reading.level {
            None => "알 수 없음".to_owned(),
            Some(level) if reading.approximate => format!("약 {level}퍼센트"),
            Some(level) => format!("{level}퍼센트"),
        };
        for (applies, word) in
            [(reading.low, ", 부족"), (reading.charging, ", 충전 중"), (reading.stale, ", 이전 값")]
        {
            if applies {
                words.push_str(word);
            }
        }
        words
    }

    const ROW: f32 = 320.0;

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let battery = |id: &'static str, label: Option<&'static str>| {
                Battery::new(id)
                    .level(self.level)
                    .charging(self.charging)
                    .stale(self.stale)
                    .resolution(self.resolution)
                    .when_some(label, |battery, label| battery.label(label))
            };
            let [left, right, case] = self.labels;
            div()
                .track_focus(&self.focus)
                .flex()
                .flex_col()
                .items_start()
                .child(
                    div().w(px(ROW)).child(
                        BatteryRow::new()
                            .battery(battery("left", left))
                            .batteries([battery("right", right), battery("case", case)]),
                    ),
                )
                .child(battery("single", None).when(self.korean, |battery| {
                    battery.accessibility_label("배터리").describe(korean)
                }))
                .child(div().w(px(ROW)).child(battery("wide", None).full_width()))
        }
    }

    fn open(cx: &mut TestAppContext, set_up: impl FnOnce(&mut Harness)) -> Stage<'_, Harness> {
        Stage::open(cx, |focus| {
            let mut harness = Harness {
                focus,
                level: Some(82),
                charging: false,
                stale: false,
                labels: [Some("Left"), Some("Right"), Some("Case")],
                korean: false,
                resolution: BatteryResolution::Percent,
            };
            set_up(&mut harness);
            harness
        })
    }

    fn boxes(stage: &mut Stage<'_, Harness>) -> Vec<Bounds<Pixels>> {
        ["left", "right", "case", "single", "wide"].map(|id| stage.semantics(id).bounds()).to_vec()
    }

    /// The name and the value a readout reports.
    fn spoken(stage: &mut Stage<'_, Harness>, id: &'static str) -> (String, String) {
        let readout = stage.semantics(id);
        assert_eq!(readout.role(), Some(Role::Meter));
        (
            readout.label().unwrap_or_default().to_owned(),
            readout.value().unwrap_or_default().to_owned(),
        )
    }

    fn pair(name: &str, value: &str) -> (String, String) {
        (name.to_owned(), value.to_owned())
    }

    #[test]
    fn the_meter_exposes_its_displayed_level_and_numeric_range() {
        use gpui::{Element as _, accesskit::Node};

        for (level, stale, expected) in [
            (None, false, None),
            (Some(0), false, Some(0.0)),
            (Some(24), false, Some(20.0)),
            (Some(87), true, Some(90.0)),
            (Some(255), false, Some(100.0)),
        ] {
            let reading = BatteryReading::new(level, BatteryResolution::Tens, false, stale, LOW);
            let meter =
                reading.meter("left".into(), "Left battery".into(), reading.description().into());
            let mut node = Node::new(meter.a11y_role().unwrap());
            meter.write_a11y_info(&mut node);
            assert_eq!(node.role(), Role::Meter);
            assert_eq!(node.min_numeric_value(), Some(0.0));
            assert_eq!(node.max_numeric_value(), Some(100.0));
            assert_eq!(node.numeric_value(), expected);
        }
    }

    #[gpui::test]
    fn the_readout_reports_its_name_and_states_the_level_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.charging = true);
        assert_eq!(spoken(&mut stage, "left"), pair("Left battery", "82 percent, charging"));
        assert_eq!(spoken(&mut stage, "single"), pair("Battery", "82 percent, charging"));
        // The level is in the value alone, so it is not read twice.
        assert!(!spoken(&mut stage, "left").0.contains("82"));
        assert!(stage.text_nodes().is_empty());

        stage.change(|harness| {
            harness.level = Some(12);
            harness.charging = false;
        });
        assert_eq!(spoken(&mut stage, "right"), pair("Right battery", "12 percent, low"));
        stage.change(|harness| harness.stale = true);
        assert_eq!(
            spoken(&mut stage, "right"),
            pair("Right battery", "12 percent, low, last known level")
        );
        stage.change(|harness| {
            harness.level = None;
            harness.charging = true;
        });
        // Stale takes charging away from an unknown level too.
        assert_eq!(spoken(&mut stage, "case"), pair("Case battery", "level unknown"));
        // A display takes no focus.
        stage.key("tab");
        assert!(stage.window_has_focus());
    }

    #[gpui::test]
    fn the_caller_can_name_and_describe_the_reading_in_its_own_words(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.korean = true;
            harness.level = Some(24);
            harness.resolution = BatteryResolution::Tens;
        });
        // The words are built from the reading as it is shown: 24 in tens
        // is written as 20, which is low.
        assert_eq!(spoken(&mut stage, "single"), pair("배터리", "20퍼센트, 부족"));
        assert_eq!(spoken(&mut stage, "wide"), pair("Battery", "20 percent, low"));

        stage.change(|harness| harness.charging = true);
        assert_eq!(spoken(&mut stage, "single"), pair("배터리", "20퍼센트, 충전 중"));
        stage.change(|harness| harness.stale = true);
        assert_eq!(spoken(&mut stage, "single"), pair("배터리", "20퍼센트, 부족, 이전 값"));
        stage.change(|harness| harness.level = None);
        assert_eq!(spoken(&mut stage, "single"), pair("배터리", "알 수 없음"));
    }

    #[gpui::test]
    fn a_row_gives_its_readouts_equal_columns_on_one_line(cx: &mut TestAppContext) {
        let gap = Tokens::DEFAULT.spacing.large;
        let mut stage = open(cx, |_| {});
        let boxes = boxes(&mut stage);
        let (left, right, case) = (boxes[0], boxes[1], boxes[2]);
        assert_eq!(left.size, right.size);
        assert_eq!(right.size, case.size);
        assert_eq!(left.size.width, px((ROW - 2.0 * gap) / 3.0));
        assert_eq!((left.top(), left.top()), (right.top(), case.top()));
        assert_eq!(right.left() - left.right(), px(gap));
        assert_eq!(case.right() - left.left(), px(ROW));
    }

    #[gpui::test]
    fn a_readout_without_a_label_keeps_the_line_of_its_row(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.labels = [Some("Left"), None, Some("Case")]);
        let labelled = boxes(&mut stage);
        assert_eq!(labelled[0].size, labelled[1].size);
        // With no label anywhere in the row, no line is kept for one.
        stage.change(|harness| harness.labels = [None, None, None]);
        let bare = boxes(&mut stage);
        assert_eq!(bare[0].size, bare[1].size);
        assert!(bare[0].size.height < labelled[0].size.height);
        assert_eq!(bare[0].size.height, bare[3].size.height);
    }

    #[gpui::test]
    fn a_readout_hugs_the_minimum_width_or_fills_its_container(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let boxes = boxes(&mut stage);
        assert_eq!(boxes[3].size.width, px(TOKENS.min_width));
        assert_eq!(boxes[4].size.width, px(ROW));
        assert_eq!(boxes[3].size.height, boxes[4].size.height);
    }

    #[gpui::test]
    fn no_state_changes_the_size_of_a_readout(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let before = boxes(&mut stage);
        for (level, charging, stale) in [
            (Some(5), false, false),
            (Some(5), true, false),
            (Some(100), true, false),
            (Some(64), false, true),
            (None, false, false),
            (Some(0), false, false),
        ] {
            stage.change(|harness| {
                (harness.level, harness.charging, harness.stale) = (level, charging, stale);
            });
            stage.settle();
            assert_eq!(boxes(&mut stage), before, "{level:?} {charging} {stale}");
        }
    }

    #[gpui::test]
    fn the_bar_follows_a_new_level_and_comes_to_rest(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        stage.draw();
        assert_eq!(stage.next_frame(), 0);
        stage.change(|harness| harness.level = Some(20));
        assert!(stage.next_frame() > 0);
        stage.settle();
        stage.draw();
        assert_eq!(stage.next_frame(), 0);
        // A change of state without a change of level moves nothing.
        stage.change(|harness| harness.charging = true);
        assert_eq!(stage.next_frame(), 0);
    }

    #[gpui::test]
    fn reduced_motion_shows_a_new_level_at_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        stage.change(|harness| harness.level = None);
        assert_eq!(stage.next_frame(), 0);
        stage.change(|harness| harness.level = Some(100));
        assert_eq!(stage.next_frame(), 0);
    }
}
