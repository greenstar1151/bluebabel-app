//! Text set in the theme's type roles, with tracking.
//!
//! GPUI has no letter-spacing, so [`Text`] shapes a line normally and then
//! moves each glyph by the tracking accumulated before it. Shaping, kerning
//! and Hangul composition stay as the platform produced them.
//!
//! Because the glyphs are painted by this element, the text cannot be
//! selected. It is reported to assistive technology only when it is given an
//! [`id`](Text::id), as a heading in the heading role and as a label
//! otherwise; text inside a control is named by the control instead.

mod layout;

use std::{rc::Rc, sync::Arc};

use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, Font, FontFeatures, FontStyle, FontWeight,
    GlobalElementId, Hsla, InspectorElementId, IntoElement, LayoutId, LineLayout, Pixels,
    ShapedLine, ShapedRun, SharedString, Style, TextAlign, TextRun, Window, accesskit, point, px,
    size,
};

use self::layout::{Clusters, Overflow, Paragraphs, Span};
use crate::theme::Theme;

/// A role of the type scale. Each role fixes a size, a line height and a
/// default weight; see [`TypeScale`](bluebabel_ui_tokens::TypeScale).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextRole {
    /// Page and window headings. With an [`id`](Text::id) the text is
    /// exposed to assistive technology as a heading, so that it can be
    /// reached by heading navigation.
    Heading,
    /// Section headings and prominent values.
    Title,
    /// Ordinary text and control labels.
    Body,
    /// Captions, guidance and units.
    Label,
}

/// A font weight the interface uses. The type family ships these three as
/// static faces; other weights would be synthesised or snapped to a neighbour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextWeight {
    /// 400.
    Regular,
    /// 500.
    Medium,
    /// 600.
    Semibold,
}

impl TextWeight {
    /// The weight on the CSS scale.
    pub fn value(self) -> u16 {
        match self {
            TextWeight::Regular => 400,
            TextWeight::Medium => 500,
            TextWeight::Semibold => 600,
        }
    }

    /// The nearest supported weight to a CSS-scale value from the tokens.
    pub fn nearest(weight: u16) -> Self {
        match weight {
            0..=449 => TextWeight::Regular,
            450..=549 => TextWeight::Medium,
            _ => TextWeight::Semibold,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum TextColor {
    Inherited,
    Muted,
    Custom(Hsla),
}

/// A string set in one type role.
///
/// ```ignore
/// Text::heading("Headset 01")
/// Text::body("Noise cancelling").muted()
/// Text::title("87").tabular()
/// Text::label(description).wrap()
/// ```
///
/// # Colour
///
/// The text takes the text colour of the element it is placed in, like GPUI
/// text does. [`Surface`](crate::Surface) and the controls set that colour to
/// the role that is readable on them, so text placed inside them needs no
/// colour of its own. Text placed directly in a window needs an ancestor with
/// `text_color`, or [`color`](Text::color).
///
/// # Overflow
///
/// By default the text is one line at its natural width and never shrinks:
/// in a box that is too narrow it runs past the edge. Choose
/// [`truncate`](Text::truncate) for labels that must stay on one line inside
/// a bounded box, and [`wrap`](Text::wrap) for prose.
///
/// # Tracking
///
/// Tracking is chosen per string by
/// [`TypeScale::tracking`](bluebabel_ui_tokens::TypeScale::tracking) and
/// applied between characters, so a line's box ends at its last glyph and
/// centres evenly. Glyph positions are shifted left to right; right-to-left
/// text is not supported.
pub struct Text {
    content: SharedString,
    role: TextRole,
    weight: Option<TextWeight>,
    color: TextColor,
    tabular: bool,
    overflow: Overflow,
    id: Option<ElementId>,
}

impl Text {
    /// Text in the given role.
    pub fn new(role: TextRole, content: impl Into<SharedString>) -> Self {
        Text {
            content: content.into(),
            role,
            weight: None,
            color: TextColor::Inherited,
            tabular: false,
            overflow: Overflow::Visible,
            id: None,
        }
    }

    /// Text in the [`TextRole::Heading`] role.
    pub fn heading(content: impl Into<SharedString>) -> Self {
        Text::new(TextRole::Heading, content)
    }

    /// Text in the [`TextRole::Title`] role.
    pub fn title(content: impl Into<SharedString>) -> Self {
        Text::new(TextRole::Title, content)
    }

    /// Text in the [`TextRole::Body`] role.
    pub fn body(content: impl Into<SharedString>) -> Self {
        Text::new(TextRole::Body, content)
    }

    /// Text in the [`TextRole::Label`] role.
    pub fn label(content: impl Into<SharedString>) -> Self {
        Text::new(TextRole::Label, content)
    }

    /// Overrides the role's weight.
    pub fn weight(mut self, weight: TextWeight) -> Self {
        self.weight = Some(weight);
        self
    }

    /// Uses the muted foreground of the neutral surfaces. Meant for secondary
    /// text on a surface; on an accent fill the inherited colour is the only
    /// readable one.
    pub fn muted(mut self) -> Self {
        self.color = TextColor::Muted;
        self
    }

    /// Uses `color` instead of the inherited text colour.
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = TextColor::Custom(color.into());
        self
    }

    /// Sets digits on a common advance, so a changing number does not shift
    /// the text after it and numbers in a column line up. Use it for
    /// measurements, percentages and times.
    pub fn tabular(mut self) -> Self {
        self.tabular = true;
        self
    }

    /// Keeps the text on one line and ends it with an ellipsis when its box
    /// is narrower than the text.
    ///
    /// The element still asks for its whole width, so a container sized by
    /// its content shows the full string. It is truncated where its box is
    /// given a definite narrower width, for example in a row or column whose
    /// own width is fixed; there it shrinks before its siblings overflow.
    /// The full string is still what an [`id`](Text::id) reports to
    /// assistive technology.
    pub fn truncate(mut self) -> Self {
        self.overflow = Overflow::Truncate;
        self
    }

    /// Wraps the text to the width of its box.
    ///
    /// Lines break at spaces, which keeps Korean words whole. A word wider
    /// than the box breaks between characters. A newline in the content
    /// starts a new line; in the other overflow modes it is set as a space.
    pub fn wrap(mut self) -> Self {
        self.overflow = Overflow::Wrap;
        self
    }

    /// Exposes the text to assistive technology under this id: as a
    /// first-level heading in the [`TextRole::Heading`] role, and as a label
    /// in every other role. A title is a label too, because that role also
    /// sets prominent values, which are not headings.
    ///
    /// Leave text inside a control without an id: the control carries the
    /// accessible name, and an id here would announce the string twice. The
    /// id must be unique among the element's siblings.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
}

impl IntoElement for Text {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// The shaped lines of a [`Text`] and the geometry derived from them.
///
/// Public only because it is the layout state of `Text`'s `Element`
/// implementation; it has no use outside this crate.
#[doc(hidden)]
pub struct ShapedText {
    lines: Vec<ShapedLine>,
    ellipsis: Option<ShapedLine>,
    paragraphs: Paragraphs,
    line_height: Pixels,
}

/// The heading level reported for text in the heading role. The type scale
/// has one heading role, for the heading of a page or window.
const HEADING_LEVEL: usize = 1;

impl Element for Text {
    type RequestLayoutState = Rc<ShapedText>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<accesskit::Role> {
        self.id.as_ref().map(|_| match self.role {
            TextRole::Heading => accesskit::Role::Heading,
            TextRole::Title | TextRole::Body | TextRole::Label => accesskit::Role::Label,
        })
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        // A label's text is its value; a heading is named by its text.
        if self.role == TextRole::Heading {
            node.set_label(self.content.to_string());
            node.set_level(HEADING_LEVEL);
        } else {
            node.set_value(self.content.to_string());
        }
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let shaped = Rc::new(self.shape(window, cx));
        let mut style = Style::default();
        if self.overflow != Overflow::Visible {
            // A flex item's automatic minimum is its content width, which
            // would stop the box from ever being narrower than the text.
            style.min_size.width = px(0.).into();
        }
        let layout_id = window.request_measured_layout(style, {
            let shaped = shaped.clone();
            move |known, available, _, _| {
                let width = known.width.map(f32::from).map(Some).unwrap_or(match available.width {
                    AvailableSpace::Definite(width) => Some(f32::from(width)),
                    AvailableSpace::MaxContent => None,
                    AvailableSpace::MinContent => Some(shaped.paragraphs.min_content_width()),
                });
                let spans = shaped.paragraphs.layout(width);
                let widest = spans.iter().map(|span| span.width).fold(0.0, f32::max);
                size(px(widest), shaped.line_height * spans.len() as f32)
            }
        });
        (layout_id, shaped)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _shaped: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        shaped: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        #[cfg(test)]
        if let Some(role) = self.a11y_role() {
            crate::testing::record_text_node(role, self.content.to_string());
        }
        let device_pixel = 1.0 / window.scale_factor();
        for (row, span) in shaped.spans_in(bounds.size, device_pixel).iter().enumerate() {
            let origin = point(bounds.origin.x, bounds.origin.y + shaped.line_height * row as f32);
            shaped.paint_span(span, origin, window, cx);
        }
    }
}

impl Text {
    fn shape(&self, window: &mut Window, cx: &mut App) -> ShapedText {
        let theme = *Theme::get(cx);
        let typography = theme.tokens.typography;
        let style = match self.role {
            TextRole::Heading => typography.heading,
            TextRole::Title => typography.title,
            TextRole::Body => typography.body,
            TextRole::Label => typography.label,
        };
        let weight = self.weight.unwrap_or(TextWeight::nearest(style.weight));
        let font = Font {
            family: SharedString::new_static(typography.family),
            features: if self.tabular {
                FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
            } else {
                FontFeatures::default()
            },
            fallbacks: None,
            weight: FontWeight(f32::from(weight.value())),
            style: FontStyle::Normal,
        };
        let color = match self.color {
            TextColor::Inherited => window.text_style().color,
            TextColor::Muted => theme.palette().on_surface_muted,
            TextColor::Custom(color) => color,
        };
        let shape_line = |window: &mut Window, text: SharedString| {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(text, px(style.size), &[run], None)
        };

        let sources: Vec<SharedString> = if self.overflow == Overflow::Wrap {
            self.content.split('\n').map(|line| SharedString::from(line.to_string())).collect()
        } else if self.content.contains('\n') {
            vec![self.content.replace('\n', " ").into()]
        } else {
            vec![self.content.clone()]
        };
        let lines: Vec<ShapedLine> =
            sources.into_iter().map(|text| shape_line(window, text)).collect();
        let ellipsis =
            (self.overflow == Overflow::Truncate).then(|| shape_line(window, "…".into()));

        ShapedText {
            paragraphs: Paragraphs {
                clusters: lines.iter().map(clusters_of).collect(),
                tracking: typography.tracking(&self.content, style.size),
                ellipsis_width: ellipsis.as_ref().map_or(0.0, |line| f32::from(line.width)),
                overflow: self.overflow,
            },
            lines,
            ellipsis,
            line_height: window.pixel_snap(px(style.line_height)),
        }
    }
}

impl ShapedText {
    /// The lines to paint in a box of `size`.
    ///
    /// Layout snaps the edges of a box to device pixels, so a box can be up
    /// to one device pixel narrower or wider than the width its text was
    /// measured at. One line stays whole within that allowance instead of
    /// being cut short. Wrapped text must also keep the row count the box
    /// was sized for: wrapped again at a slightly different width it could
    /// break one row more or fewer, leaving an empty last row or running
    /// past the box. The box's width is therefore tried with the allowance
    /// added, as it is, and with the allowance removed, and the first
    /// wrapping that has the rows the box has room for is painted.
    fn spans_in(&self, size: gpui::Size<Pixels>, device_pixel: f32) -> Vec<Span> {
        let width = f32::from(size.width);
        let generous = self.paragraphs.layout(Some(width + device_pixel));
        if self.paragraphs.overflow != Overflow::Wrap {
            return generous;
        }
        let rows = (f32::from(size.height) / f32::from(self.line_height)).round() as usize;
        if generous.len() == rows {
            return generous;
        }
        [width, width - device_pixel]
            .into_iter()
            .map(|width| self.paragraphs.layout(Some(width)))
            .find(|spans| spans.len() == rows)
            .unwrap_or(generous)
    }

    fn paint_span(
        &self,
        span: &Span,
        origin: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let line = &self.lines[span.paragraph];
        let clusters = &self.paragraphs.clusters[span.paragraph];
        let tracking = self.paragraphs.tracking;
        if !span.range.is_empty() {
            // Painting fails only when a glyph cannot be rasterised; the rest
            // of the frame is still worth drawing.
            tracked(line, clusters, span, tracking)
                .paint(origin, self.line_height, TextAlign::Left, None, window, cx)
                .ok();
        }
        if let (true, Some(ellipsis)) = (span.truncated, &self.ellipsis) {
            let x = span.width - f32::from(ellipsis.width);
            ellipsis
                .paint(
                    point(origin.x + px(x), origin.y),
                    self.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .ok();
        }
    }
}

/// Where each cluster of a shaped line starts. Glyphs that share a text index
/// belong to one cluster, so a base character and its marks move together.
fn clusters_of(line: &ShapedLine) -> Clusters {
    let layout: &LineLayout = line;
    let marks = layout
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter())
        .map(|glyph| (glyph.index, f32::from(glyph.position.x)));
    Clusters::new(marks, &line.text, f32::from(layout.width))
}

/// The part of `line` covered by `span`, with its glyphs moved to start at
/// zero and spread by `tracking`.
fn tracked(line: &ShapedLine, clusters: &Clusters, span: &Span, tracking: f32) -> ShapedLine {
    let layout: &LineLayout = line;
    let start = clusters.start(span.range.start);
    let runs = layout
        .runs
        .iter()
        .filter_map(|run| {
            let glyphs: Vec<_> = run
                .glyphs
                .iter()
                .filter_map(|glyph| {
                    let rank =
                        clusters.rank(glyph.index).filter(|rank| span.range.contains(rank))?;
                    let offset = tracking * (rank - span.range.start) as f32 - start;
                    let mut glyph = glyph.clone();
                    glyph.position.x += px(offset);
                    Some(glyph)
                })
                .collect();
            (!glyphs.is_empty()).then_some(ShapedRun { font_id: run.font_id, glyphs })
        })
        .collect();
    let mut tracked = line.clone();
    *tracked = Arc::new(LineLayout {
        font_size: layout.font_size,
        width: px(clusters.span_width(span.range.clone(), tracking)),
        ascent: layout.ascent,
        descent: layout.descent,
        runs,
        len: layout.len,
    });
    tracked
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Size;
    use gpui::{Context, Render, TestAppContext, div, prelude::*};

    #[test]
    fn weights_map_to_the_three_static_faces() {
        assert_eq!(TextWeight::Regular.value(), 400);
        assert_eq!(TextWeight::Medium.value(), 500);
        assert_eq!(TextWeight::Semibold.value(), 600);
        for weight in [TextWeight::Regular, TextWeight::Medium, TextWeight::Semibold] {
            assert_eq!(TextWeight::nearest(weight.value()), weight);
        }
        assert_eq!(TextWeight::nearest(300), TextWeight::Regular);
        assert_eq!(TextWeight::nearest(700), TextWeight::Semibold);
    }

    /// The size `text` takes in a box `width` wide, or at its natural width
    /// for `None`.
    fn measure(text: &Text, width: Option<f32>, window: &mut Window, cx: &mut App) -> Size<Pixels> {
        let shaped = text.shape(window, cx);
        let spans = shaped.paragraphs.layout(width);
        let widest = spans.iter().map(|span| span.width).fold(0.0, f32::max);
        size(px(widest), shaped.line_height * spans.len() as f32)
    }

    struct Sheet;

    impl Render for Sheet {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(200.))
                .child(Text::body("Noise cancelling").id("mode"))
                .child(Text::label("Unnamed"))
                .child(Text::body("A sentence long enough to need more than one line here").wrap())
                .child(Text::body("A label that cannot fit on this one line").truncate())
        }
    }

    #[gpui::test]
    fn only_text_with_an_id_is_exposed_and_headings_are_headings(cx: &mut TestAppContext) {
        struct Page;
        impl Render for Page {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(200.))
                    .child(Text::heading("Button group").id("heading"))
                    .child(Text::title("87%").id("level"))
                    .child(Text::body("Noise cancelling").id("mode"))
                    .child(Text::label("Unnamed"))
                    .child(
                        Text::body("A label that cannot fit on this one line").truncate().id("cut"),
                    )
            }
        }
        let mut stage = crate::testing::Stage::open(cx, |_| Page);
        // Painting covers every overflow mode; what is exposed is the whole
        // string, also where the painted one is cut short.
        assert_eq!(
            stage.text_nodes(),
            [
                (accesskit::Role::Heading, "Button group".to_owned()),
                (accesskit::Role::Label, "87%".to_owned()),
                (accesskit::Role::Label, "Noise cancelling".to_owned()),
                (accesskit::Role::Label, "A label that cannot fit on this one line".to_owned()),
            ]
        );

        let node = |text: Text| {
            let mut node = accesskit::Node::new(text.a11y_role().expect("the text has an id"));
            text.write_a11y_info(&mut node);
            node
        };
        let heading = node(Text::heading("Button group").id("heading"));
        assert_eq!(heading.label(), Some("Button group"));
        assert_eq!(heading.level(), Some(1));
        let label = node(Text::body("Noise cancelling").id("mode"));
        assert_eq!((label.value(), label.label()), (Some("Noise cancelling"), None));
        assert_eq!(Text::heading("Button group").a11y_role(), None);
    }

    #[gpui::test]
    fn wrapped_text_paints_the_rows_its_box_was_sized_for(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(crate::Appearance::Light, cx));
        let (_, cx) = cx.add_window_view(|_, _| Sheet);
        cx.update(|window, cx| {
            let device_pixel = 0.5;
            for content in [
                "Pause when a headphone is removed",
                "노이즈 캔슬링 켜짐 상태 유지",
                "Noise cancelling",
                "One\nTwo words",
            ] {
                let shaped = Text::body(content).wrap().shape(window, cx);
                for quarter in 160..1200 {
                    let measured_at = quarter as f32 / 4.0;
                    let rows = shaped.paragraphs.layout(Some(measured_at)).len();
                    let height = shaped.line_height * rows as f32;
                    // The box is as wide as the measurement, or a device
                    // pixel off on either side after its edges are snapped.
                    for width in
                        [measured_at - device_pixel, measured_at, measured_at + device_pixel]
                    {
                        let painted = shaped.spans_in(size(px(width), height), device_pixel);
                        assert_eq!(painted.len(), rows, "{content:?} at {measured_at} in {width}");
                    }
                }
            }
        });
    }

    #[gpui::test]
    fn one_line_stays_whole_in_a_box_snapped_a_device_pixel_narrower(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(crate::Appearance::Light, cx));
        let (_, cx) = cx.add_window_view(|_, _| Sheet);
        cx.update(|window, cx| {
            let shaped = Text::body("Noise cancelling").truncate().shape(window, cx);
            let natural = shaped.paragraphs.layout(None)[0].width;
            let narrower = size(px(natural - 0.4), shaped.line_height);
            assert!(!shaped.spans_in(narrower, 0.5)[0].truncated);
            let narrow = size(px(natural - 4.0), shaped.line_height);
            assert!(shaped.spans_in(narrow, 0.5)[0].truncated);
        });
    }

    #[gpui::test]
    fn roles_set_the_line_height_and_tracking_narrows_the_line(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(crate::Appearance::Light, cx));
        let (_, cx) = cx.add_window_view(|_, _| Sheet);
        cx.update(|window, cx| {
            let typography = Theme::get(cx).tokens.typography;
            for (text, style) in [
                (Text::heading("Heading"), typography.heading),
                (Text::title("Title"), typography.title),
                (Text::body("Body"), typography.body),
                (Text::label("Label"), typography.label),
            ] {
                let measured = measure(&text, None, window, cx);
                assert_eq!(measured.height, window.pixel_snap(px(style.line_height)));
            }

            // Seven characters have six gaps between them.
            let untracked = f32::from(
                window
                    .text_system()
                    .shape_line(
                        "Battery".into(),
                        px(typography.body.size),
                        &[TextRun {
                            len: 7,
                            font: Font {
                                family: typography.family.into(),
                                features: FontFeatures::default(),
                                fallbacks: None,
                                weight: FontWeight(400.),
                                style: FontStyle::Normal,
                            },
                            color: gpui::black(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    )
                    .width,
            );
            let tracked = f32::from(measure(&Text::body("Battery"), None, window, cx).width);
            assert!((untracked - tracked - 6.0 * 0.4).abs() < 1e-3);
        });
    }

    #[gpui::test]
    fn overflow_modes_respond_to_a_narrow_box(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(crate::Appearance::Light, cx));
        let (_, cx) = cx.add_window_view(|_, _| Sheet);
        cx.update(|window, cx| {
            let content = "Left earbud battery level";
            let natural = measure(&Text::body(content), None, window, cx);
            let narrow = f32::from(natural.width) / 2.0;

            let visible = measure(&Text::body(content), Some(narrow), window, cx);
            assert_eq!(visible, natural);

            let truncated = measure(&Text::body(content).truncate(), Some(narrow), window, cx);
            assert!(f32::from(truncated.width) <= narrow);
            assert_eq!(truncated.height, natural.height);

            let wrapped = measure(&Text::body(content).wrap(), Some(narrow), window, cx);
            assert!(f32::from(wrapped.width) <= narrow);
            assert!(wrapped.height >= natural.height * 2.0);

            let multiline = measure(&Text::body("One\nTwo").wrap(), None, window, cx);
            assert_eq!(multiline.height, natural.height * 2.0);
            let single = measure(&Text::body("One\nTwo"), None, window, cx);
            assert_eq!(single.height, natural.height);
        });
    }
}
