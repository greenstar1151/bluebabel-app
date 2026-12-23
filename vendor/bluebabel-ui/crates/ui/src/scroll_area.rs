//! A vertically scrolling viewport with a trailing overlay scrollbar.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Display, ElementId, InteractiveElement as _, IntoElement,
    KeyDownEvent, Overflow, ParentElement, Pixels, Point, Refineable as _, RenderOnce, Role,
    ScrollHandle, SharedString, Size, StatefulInteractiveElement as _, StyleRefinement, Styled,
    Window, div, point, px, size,
};
use gpui_base::{Scrollbar, ScrollbarAxis, ScrollbarHandle, ScrollbarMode};

use crate::{
    interaction,
    theme::{self, Radius, Theme},
};

/// A viewport that scrolls its content vertically and shows the scroll
/// position with a slim overlay thumb along its trailing edge.
///
/// ```ignore
/// ScrollArea::new("settings-body")
///     .flex_1()
///     .min_h_0()
///     .px(cx.theme().space(Space::Large))
///     .pt(cx.theme().space(Space::Medium))
///     .pb(cx.theme().space(Space::ExtraLarge))
///     .child(content)
/// ```
///
/// # Sizing and padding
///
/// `ScrollArea` implements [`Styled`] and [`ParentElement`], so it is sized
/// and placed like a `div` — with a definite height, `max_h(...)`,
/// `size_full()`, or `flex_1().min_h_0()` inside a flex column.
///
/// Padding (`p`, `px`, `py`, `pt`, `pb`, `pl`, `pr`) and child layout styles
/// (`flex`, `flex_col`, `gap`, alignment and grid tracks) apply to the
/// scrolling viewport inside the region. Padding therefore scrolls with the
/// content just as it does on `div().overflow_y_scroll().px(..).pt(..).pb(..)`,
/// while the overlay thumb stays at the outer trailing edge and takes no room
/// in the layout.
///
/// # Track insets
///
/// [`scrollbar_inset_top`](Self::scrollbar_inset_top) and
/// [`scrollbar_inset_bottom`](Self::scrollbar_inset_bottom) keep the thumb and
/// its pointer strip out of a top or bottom strip of the region while content
/// still scrolls behind it. Use them beneath a translucent title bar, above a
/// floating bar, or to keep the thumb clear of the rounded corners of a
/// [`Surface`](crate::Surface) with [`Space::None`](crate::Space::None)
/// padding.
///
/// # Scroll state
///
/// Pass a [`ScrollHandle`] with [`track_scroll`](Self::track_scroll) to read
/// or drive the scroll position from the owning view. Without one, the scroll
/// area retains its own handle across frames keyed by its id.
///
/// # Appearance and motion
///
/// The thumb is absent when the content fits without overflowing. When content
/// overflows, the thumb appears while scrolling or when the pointer moves onto
/// the trailing scrollbar strip, widens and strengthens while hovered or
/// dragged, and fades out once idle. It is fully rounded in `on_surface` at
/// reduced opacity with no track fill at rest, and reads its geometry and
/// timings from [`Theme`]. Under reduced motion ([`App::reduce_motion`]),
/// visibility and width changes settle immediately.
///
/// # Pointer input
///
/// While the content overflows, the trailing strip of the region belongs to
/// the scrollbar: a press there grabs the thumb or jumps to that position and
/// does not reach the content beneath it. The strip is as wide as the
/// scrollbar tokens' `track_width` and stops at the track insets. Give content
/// whose controls reach the trailing edge a trailing padding of at least that
/// width.
///
/// # Accessibility
///
/// By default, neither the region nor gpui-base's scrollbar reports an
/// accessibility role or adds a tab stop, matching a plain scrolling `div`. Tab
/// traversal moves directly through the focusable controls inside the content
/// in layout order, and scrolls the control it reaches into view. It does not
/// scroll to a [`SearchField`](crate::SearchField), a
/// [`VirtualList`](crate::VirtualList) or a nested region that is a tab stop,
/// because gpui-base does not know where they are.
///
/// A control that scrolls into view stops clear of the track insets. One that
/// is already inside the region stays where it is, even behind an inset:
/// gpui-base compares it with the whole region and sees no need to scroll.
///
/// Content without focusable controls, such as a long text, can only be read
/// to its end with the keyboard when the region itself is a tab stop. See
/// [`keyboard_scroll`](Self::keyboard_scroll).
#[derive(IntoElement)]
pub struct ScrollArea {
    id: ElementId,
    scroll: Option<ScrollHandle>,
    inset_top: Pixels,
    inset_bottom: Pixels,
    label: Option<SharedString>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl ScrollArea {
    /// A vertically scrolling region keyed by `id`.
    ///
    /// The id scopes the retained scroll handle (when [`track_scroll`](Self::track_scroll)
    /// is not used) and the scrollbar's interaction state. It must be unique
    /// within its parent id scope and stable between frames.
    pub fn new(id: impl Into<ElementId>) -> Self {
        ScrollArea {
            id: id.into(),
            scroll: None,
            inset_top: px(0.),
            inset_bottom: px(0.),
            label: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    /// Shares the viewport's scroll position with the owning view.
    pub fn track_scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    /// Keeps the scrollbar track out of a top strip of `inset` pixels.
    /// Content still scrolls behind that strip.
    pub fn scrollbar_inset_top(mut self, inset: impl Into<Pixels>) -> Self {
        self.inset_top = inset.into().max(px(0.));
        self
    }

    /// Keeps the scrollbar track out of a bottom strip of `inset` pixels.
    /// Content still scrolls behind that strip.
    pub fn scrollbar_inset_bottom(mut self, inset: impl Into<Pixels>) -> Self {
        self.inset_bottom = inset.into().max(px(0.));
        self
    }

    /// Makes the region a tab stop, which assistive technology sees as a region
    /// named `label`. While it has focus, the arrow keys, Page Up, Page Down,
    /// Home and End scroll it.
    pub fn keyboard_scroll(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl Styled for ScrollArea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for ScrollArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// Adapts a [`ScrollHandle`] to a vertically inset scrollbar track.
///
/// Shrinking only `viewport_bounds` on gpui-base's `Scrollbar` would shorten
/// its effective viewport relative to `content_size`, producing false overflow
/// and preventing the thumb from reaching the end of the track. Scaling the
/// vertical scroll coordinates by `track_height / viewport_height` preserves
/// exact overflow detection, thumb proportion, and drag travel across the
/// inset track while keeping `Scrollbar`'s hitbox and clip mask out of the
/// inset strips.
#[derive(Clone)]
struct InsetScrollHandle {
    handle: ScrollHandle,
    top: Pixels,
    bottom: Pixels,
}

impl InsetScrollHandle {
    fn has_insets(&self) -> bool {
        self.top > px(0.) || self.bottom > px(0.)
    }

    fn track_height(&self, viewport_height: Pixels) -> Pixels {
        (viewport_height - self.top - self.bottom).max(px(0.))
    }

    fn scale(&self, viewport_height: Pixels) -> f64 {
        let track = self.track_height(viewport_height);
        if viewport_height <= px(0.) || track <= px(0.) {
            return 0.0;
        }
        f64::from(f32::from(track)) / f64::from(f32::from(viewport_height))
    }
}

impl ScrollbarHandle for InsetScrollHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        let bounds = self.handle.bounds();
        if !self.has_insets() {
            return bounds;
        }
        let top = self.top.min(bounds.size.height);
        let height = self.track_height(bounds.size.height);
        Bounds::new(point(bounds.origin.x, bounds.origin.y + top), size(bounds.size.width, height))
    }

    fn offset(&self) -> Point<Pixels> {
        let offset = self.handle.offset();
        if !self.has_insets() {
            return offset;
        }
        let scale = self.scale(self.handle.bounds().size.height);
        point(offset.x, px((f64::from(f32::from(offset.y)) * scale) as f32))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        if !self.has_insets() {
            self.handle.set_offset(offset);
            return;
        }
        let scale = self.scale(self.handle.bounds().size.height);
        if scale <= 0.0 {
            return;
        }
        let max_y = self.handle.max_offset().y.max(px(0.));
        let y = px((f64::from(f32::from(offset.y)) / scale) as f32).clamp(-max_y, px(0.));
        self.handle.set_offset(point(self.handle.offset().x, y));
    }

    fn content_size(&self) -> Size<Pixels> {
        let bounds = self.handle.bounds();
        let max_offset = self.handle.max_offset();
        if !self.has_insets() {
            return (max_offset + bounds.size.into()).into();
        }
        let track = self.track_height(bounds.size.height);
        let scale = self.scale(bounds.size.height);
        if scale <= 0.0 {
            return size(bounds.size.width, px(0.));
        }
        let max_y = max_offset.y.max(px(0.));
        let scaled_extent = px((f64::from(f32::from(max_y)) * scale) as f32);
        size(bounds.size.width + max_offset.x.max(px(0.)), track + scaled_extent)
    }
}

/// How far an arrow key scrolls.
const KEY_STEP: Pixels = px(40.);

/// Where `key` scrolls a region to that shows `visible` of its content clear of the
/// track insets, or nothing for a key that does not scroll.
fn key_offset(key: &str, scroll: &ScrollHandle, visible: Pixels) -> Option<Pixels> {
    let now = scroll.offset().y;
    let end = -scroll.max_offset().y.max(px(0.));
    // A page leaves the last lines in view, where reading goes on.
    let page = (visible - KEY_STEP).max(KEY_STEP);
    let y = match key {
        "up" => now + KEY_STEP,
        "down" => now - KEY_STEP,
        "pageup" => now + page,
        "pagedown" => now - page,
        "home" => px(0.),
        "end" => end,
        _ => return None,
    };
    Some(y.clamp(end, px(0.)))
}

/// Scrolls a control that Tab reaches clear of the track insets, with room for
/// its focus outline.
///
/// gpui-base aligns the control with the edge of the viewport. The way past
/// that edge is added here, because gpui-base ignores a viewport that is
/// smaller than what the content is clipped to.
struct RevealHandle {
    handle: ScrollHandle,
    top: Pixels,
    bottom: Pixels,
}

impl ScrollbarHandle for RevealHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.handle.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        self.handle.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let past = if offset.y > self.handle.offset().y { self.top } else { -self.bottom };
        let end = -self.handle.max_offset().y.max(px(0.));
        self.handle.set_offset(point(offset.x, (offset.y + past).clamp(end, px(0.))));
    }

    fn content_size(&self) -> Size<Pixels> {
        self.handle.content_size()
    }
}

/// Splits caller styles between the outer box and the scrolling viewport.
///
/// Outer placement, sizing, margin, border and surface appearance stay on the
/// outer wrapper; padding and child layout move onto the scrolling viewport so
/// padding scrolls with the content and the overlay scrollbar stays at the
/// outer trailing edge.
fn split_style(
    mut outer: StyleRefinement,
    has_children: bool,
) -> (StyleRefinement, StyleRefinement) {
    let mut inner = StyleRefinement::default();
    if outer.display != Some(Display::None) {
        inner.display = outer.display.take();
    }
    let padding = std::mem::take(&mut outer.padding);
    // GPUI's empty scrollable div adds padding onto its own bounds when it has
    // no children, which would report false overflow on an empty region.
    if has_children {
        inner.padding = padding;
    }
    inner.align_items = outer.align_items.take();
    inner.align_content = outer.align_content.take();
    inner.justify_content = outer.justify_content.take();
    inner.gap = std::mem::take(&mut outer.gap);
    inner.flex_direction = outer.flex_direction.take();
    inner.flex_wrap = outer.flex_wrap.take();
    inner.grid_cols = outer.grid_cols.take();
    inner.grid_rows = outer.grid_rows.take();
    inner.overflow.x = outer.overflow.x.take();
    outer.overflow.y = None;
    inner.scrollbar_width = outer.scrollbar_width.take();
    inner.allow_concurrent_scroll = outer.allow_concurrent_scroll.take();
    inner.restrict_scroll_to_axis = outer.restrict_scroll_to_axis.take();
    (outer, inner)
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let scroll = self.scroll.unwrap_or_else(|| {
            window
                .use_keyed_state(interaction::channel(&self.id, "scroll"), cx, |_, _| {
                    ScrollHandle::new()
                })
                .read(cx)
                .clone()
        });
        let (outer_style, inner_style) = split_style(self.style, !self.children.is_empty());

        let controls = &theme.tokens.controls;
        let outline = px(controls.focus_outline_offset + controls.focus_outline_width);
        let reveal = RevealHandle {
            handle: scroll.clone(),
            top: self.inset_top + outline,
            bottom: self.inset_bottom + outline,
        };
        let outer = div().id(self.id.clone()).relative().flex().flex_col();
        let mut outer =
            Scrollbar::bind_scroll_parent(outer, Rc::new(reveal), ScrollbarAxis::Vertical);
        outer.style().refine(&outer_style);
        let mut focus_border = None;
        if let Some(label) = self.label {
            interaction::debug_assert_named("ScrollArea", &self.id, Some(&label));
            let focus = interaction::focus_handle(&self.id, window, cx).tab_stop(true);
            focus_border = interaction::focus_visible(&focus, window).then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .rounded(theme.radius(Radius::Medium))
                    .border(px(controls.focus_outline_width))
                    .border_color(theme.palette().on_surface)
            });
            let scroll = scroll.clone();
            let insets = self.inset_top + self.inset_bottom;
            outer = outer.role(Role::Region).aria_label(label).track_focus(&focus).on_key_down(
                move |event: &KeyDownEvent, window, cx| {
                    let keystroke = &event.keystroke;
                    if !focus.is_focused(window) || keystroke.modifiers.modified() {
                        return;
                    }
                    let visible = scroll.bounds().size.height - insets;
                    if let Some(y) = key_offset(&keystroke.key, &scroll, visible) {
                        scroll.set_offset(point(scroll.offset().x, y));
                        window.refresh();
                        cx.stop_propagation();
                    }
                },
            );
        }

        let mut viewport = div()
            .id(interaction::channel(&self.id, "viewport"))
            .flex_auto()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&scroll);
        viewport.style().refine(&inner_style);
        viewport.style().overflow.y = Some(Overflow::Scroll);

        let scrollbar = Scrollbar::vertical(&InsetScrollHandle {
            handle: scroll,
            top: self.inset_top,
            bottom: self.inset_bottom,
        })
        .id(interaction::channel(&self.id, "scrollbar"))
        .mode(ScrollbarMode::Hover)
        .styles(|_| theme::scrollbar_styles(&theme));

        outer.child(viewport.children(self.children)).children(focus_border).child(scrollbar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Button,
        testing::{Probe, Stage, measured},
        theme::Theme,
    };
    use bluebabel_ui_tokens::Tokens;
    use gpui::{
        Context, FocusHandle, Hsla, Quad, Render, ScrollDelta, ScrollEvent, TestAppContext,
    };

    fn quad_bounds(quad: &Quad, scale: f32) -> Bounds<Pixels> {
        Bounds::new(
            point(
                px(quad.bounds.origin.x.as_f32() / scale),
                px(quad.bounds.origin.y.as_f32() / scale),
            ),
            size(
                px(quad.bounds.size.width.as_f32() / scale),
                px(quad.bounds.size.height.as_f32() / scale),
            ),
        )
    }

    fn quad_color(quad: &Quad) -> Option<Hsla> {
        quad.background.as_solid()
    }

    /// Returns the painted thumb quads (visible, rounded quads matching the
    /// scrollbar's `on_surface` ink) in logical pixels along with their
    /// colours. GPUI paints one rounded quad as several strips that share its
    /// bounds and show separate parts of it; they count once.
    fn thumb_quads<V: Render + 'static>(
        stage: &mut Stage<'_, V>,
    ) -> Vec<(Bounds<Pixels>, Hsla, Pixels)> {
        let strips: Vec<_> = stage.cx.update(|window, cx| {
            let scale = window.scale_factor();
            let ink = Theme::get(cx).palette().on_surface;
            window
                .painted_quads()
                .into_iter()
                .filter_map(|quad| {
                    let color = quad_color(&quad)?;
                    let same_rgb = (color.h - ink.h).abs() < 1e-3
                        && (color.s - ink.s).abs() < 1e-3
                        && (color.l - ink.l).abs() < 1e-3;
                    if same_rgb && color.a > 0.01 && quad.corner_radii.top_left.as_f32() > 0.0 {
                        let radius = px(quad.corner_radii.top_left.as_f32() / scale);
                        Some((
                            (quad_bounds(&quad, scale), color, radius),
                            quad.bounds.intersect(&quad.content_mask.bounds),
                        ))
                    } else {
                        None
                    }
                })
                .collect()
        });
        let mut thumbs: Vec<(_, Vec<Bounds<_>>)> = Vec::new();
        for (thumb, shown) in strips {
            match thumbs.last_mut() {
                Some((last, parts))
                    if *last == thumb && !parts.iter().any(|part| part.intersects(&shown)) =>
                {
                    parts.push(shown);
                }
                _ => thumbs.push((thumb, vec![shown])),
            }
        }
        thumbs.into_iter().map(|(thumb, _)| thumb).collect()
    }

    fn scroll_wheel<V: Render + 'static>(
        stage: &mut Stage<'_, V>,
        position: Point<Pixels>,
        delta_y: Pixels,
    ) {
        stage.cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), delta_y)),
            ..Default::default()
        });
        stage.draw();
    }

    /// Records the bounds of its `relative` parent regardless of sibling order.
    fn overlay_probe(into: &Probe) -> impl IntoElement + use<> {
        let into = into.clone();
        gpui::canvas(move |bounds, _, _| into.set(Some(bounds)), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full()
    }

    struct Region {
        focus: FocusHandle,
        scroll: ScrollHandle,
        viewport_height: Pixels,
        content_height: Pixels,
        inset_top: Pixels,
        inset_bottom: Pixels,
        padding: (Pixels, Pixels, Pixels),
        empty: bool,
        area_probe: Probe,
        content_probe: Probe,
    }

    impl Region {
        fn new(focus: FocusHandle, viewport_height: f32, content_height: f32) -> Self {
            Self {
                focus,
                scroll: ScrollHandle::new(),
                viewport_height: px(viewport_height),
                content_height: px(content_height),
                inset_top: px(0.),
                inset_bottom: px(0.),
                padding: (px(0.), px(0.), px(0.)),
                empty: false,
                area_probe: Probe::default(),
                content_probe: Probe::default(),
            }
        }
    }

    impl Render for Region {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (px_pad, pt_pad, pb_pad) = self.padding;
            let mut area = ScrollArea::new("region")
                .track_scroll(&self.scroll)
                .scrollbar_inset_top(self.inset_top)
                .scrollbar_inset_bottom(self.inset_bottom)
                .w(px(240.))
                .h(self.viewport_height)
                .px(px_pad)
                .pt(pt_pad)
                .pb(pb_pad);
            if !self.empty {
                area = area.child(
                    div()
                        .relative()
                        .w_full()
                        .h(self.content_height)
                        .child(overlay_probe(&self.content_probe)),
                );
            }
            div().track_focus(&self.focus).size_full().p(px(20.)).child(
                div()
                    .relative()
                    .w(px(240.))
                    .h(self.viewport_height)
                    .child(area)
                    .child(overlay_probe(&self.area_probe)),
            )
        }
    }

    #[gpui::test]
    fn thumb_is_absent_without_overflow_and_when_empty(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Region::new(focus, 200., 160.));
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));

        let area = measured(&stage.read(|r| r.area_probe.clone()));
        // Neither hovering the trailing edge nor attempting to scroll reveals a thumb.
        stage.move_to(point(area.right() - px(6.), area.center().y));
        assert!(thumb_quads(&mut stage).is_empty());

        scroll_wheel(&mut stage, area.center(), px(-80.));
        assert_eq!(stage.read(|r| r.scroll.offset().y), px(0.));
        assert!(thumb_quads(&mut stage).is_empty());

        // An empty padded scroll area also has no overflow and no thumb.
        stage.change(|r| {
            r.empty = true;
            r.padding = (px(16.), px(24.), px(24.));
        });
        stage.move_to(point(area.right() - px(6.), area.center().y));
        assert_eq!(stage.read(|r| r.scroll.max_offset().y), px(0.));
        assert!(thumb_quads(&mut stage).is_empty());
    }

    #[gpui::test]
    fn thumb_is_placed_at_trailing_edge_follows_offset_and_reports_to_shared_handle(
        cx: &mut TestAppContext,
    ) {
        let mut stage = Stage::open(cx, |focus| Region::new(focus, 200., 600.));
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        let tokens = Tokens::DEFAULT.scrollbar;
        let area = measured(&stage.read(|r| r.area_probe.clone()));

        // Hidden at rest before any scroll or edge hover.
        assert!(thumb_quads(&mut stage).is_empty());

        // Wheel scroll reveals the thumb and updates the shared ScrollHandle.
        scroll_wheel(&mut stage, area.center(), px(-100.));
        assert_eq!(stage.read(|r| r.scroll.offset().y), px(-100.));

        let thumbs = thumb_quads(&mut stage);
        assert_eq!(thumbs.len(), 1);
        let (thumb, color, radius) = thumbs[0];
        // Positioned at the trailing edge with the configured inset and width.
        assert!((thumb.right() - (area.right() - px(tokens.thumb_inset))).abs() < px(0.5));
        assert!((thumb.size.width - px(tokens.thumb_width)).abs() < px(0.5));
        assert!((radius - px(tokens.thumb_width / 2.0)).abs() < px(0.5));
        assert!((color.a - tokens.thumb_opacity).abs() < 0.02);

        // No track fill is painted at rest (nothing visible lies outside the thumb).
        let outside = stage.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad_color(quad).is_some_and(|c| c.a > 0.01))
                .map(|quad| quad_bounds(&quad, scale))
                .find(|bounds| bounds.intersect(&thumb) != *bounds)
        });
        assert_eq!(outside, None);

        // Scroll further down and verify the thumb moves down monotonically to the end.
        let top_at_100 = thumb.top();
        scroll_wheel(&mut stage, area.center(), px(-300.));
        assert_eq!(stage.read(|r| r.scroll.offset().y), px(-400.));
        let (bottom_thumb, _, _) = thumb_quads(&mut stage)[0];
        assert!(bottom_thumb.top() > top_at_100);
        assert!((bottom_thumb.bottom() - (area.bottom() - px(tokens.thumb_inset))).abs() < px(0.5));

        // Programmatic scroll via the shared handle moves the thumb back to the top.
        stage.read(|r| r.scroll.set_offset(point(px(0.), px(0.))));
        stage.draw();
        let (top_thumb, _, _) = thumb_quads(&mut stage)[0];
        assert!((top_thumb.top() - (area.top() + px(tokens.thumb_inset))).abs() < px(0.5));
    }

    #[gpui::test]
    fn thumb_expands_on_hover_and_drags_to_scroll(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Region::new(focus, 200., 600.));
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        let tokens = Tokens::DEFAULT.scrollbar;
        let area = measured(&stage.read(|r| r.area_probe.clone()));

        // Hovering the trailing edge near the top reveals and hovers the thumb.
        let thumb_point = point(area.right() - px(tokens.thumb_inset + 2.), area.top() + px(20.));
        stage.move_to(thumb_point);
        stage.draw();

        let (hovered, hovered_color, hovered_radius) = thumb_quads(&mut stage)[0];
        assert!((hovered.size.width - px(tokens.thumb_active_width)).abs() < px(0.5));
        assert!((hovered_radius - px(tokens.thumb_active_width / 2.0)).abs() < px(0.5));
        assert!((hovered_color.a - tokens.thumb_hover_opacity).abs() < 0.02);

        // Dragging the thumb down scrolls the viewport and strengthens the thumb.
        stage.press(hovered.center());
        stage.draw();
        let (_, active_color, _) = thumb_quads(&mut stage)[0];
        assert!((active_color.a - tokens.thumb_active_opacity).abs() < 0.02);

        let drag_end = point(hovered.center().x, area.bottom() - px(10.));
        stage.drag(drag_end);
        stage.release(drag_end);
        assert_eq!(stage.read(|r| r.scroll.offset().y), px(-400.));
    }

    #[gpui::test]
    fn thumb_respects_top_and_bottom_insets_without_false_overflow(cx: &mut TestAppContext) {
        // Content fits the viewport exactly: insets must not create false overflow.
        let mut stage = Stage::open(cx, |focus| {
            let mut region = Region::new(focus, 200., 200.);
            region.inset_top = px(44.);
            region.inset_bottom = px(20.);
            region
        });
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        let tokens = Tokens::DEFAULT.scrollbar;
        let area = measured(&stage.read(|r| r.area_probe.clone()));

        stage.move_to(point(area.right() - px(6.), area.center().y));
        assert!(thumb_quads(&mut stage).is_empty());

        // With overflow, the thumb stays strictly inside [top + 44, bottom - 20].
        stage.change(|r| r.content_height = px(600.));

        // Hovering inside the top inset strip does not reveal the scrollbar.
        stage.move_to(point(area.right() - px(6.), area.top() + px(16.)));
        assert!(thumb_quads(&mut stage).is_empty());

        // Scrolling reveals the thumb starting below the top inset.
        scroll_wheel(&mut stage, area.center(), px(-1.));
        stage.read(|r| r.scroll.set_offset(point(px(0.), px(0.))));
        stage.draw();
        let (top_thumb, _, _) = thumb_quads(&mut stage)[0];
        assert!(
            (top_thumb.top() - (area.top() + px(44.) + px(tokens.thumb_inset))).abs() < px(0.5),
            "top_thumb={top_thumb:?}, area={area:?}",
        );

        // At the bottom of scroll, the thumb stops above the bottom inset.
        stage.read(|r| r.scroll.set_offset(point(px(0.), px(-400.))));
        stage.draw();
        let (bottom_thumb, _, _) = thumb_quads(&mut stage)[0];
        assert!(
            (bottom_thumb.bottom() - (area.bottom() - px(20.) - px(tokens.thumb_inset))).abs()
                < px(0.5),
            "bottom_thumb={bottom_thumb:?}, area={area:?}",
        );

        // Dragging the thumb from the top to the bottom of the inset track
        // covers the full real scroll extent without drift or clamping shortfall.
        stage.read(|r| r.scroll.set_offset(point(px(0.), px(0.))));
        stage.draw();
        let (start_thumb, _, _) = thumb_quads(&mut stage)[0];
        stage.move_to(start_thumb.center());
        stage.press(start_thumb.center());
        stage.draw();
        let target = point(start_thumb.center().x, area.bottom() - px(20.));
        stage.drag(target);
        stage.release(target);
        assert_eq!(stage.read(|r| r.scroll.offset().y), px(-400.));
    }

    #[gpui::test]
    fn a_press_in_the_trailing_strip_goes_to_the_scrollbar_not_the_content(
        cx: &mut TestAppContext,
    ) {
        struct Rows {
            focus: FocusHandle,
            scroll: ScrollHandle,
            presses: std::rc::Rc<std::cell::Cell<usize>>,
            area_probe: Probe,
        }

        impl Render for Rows {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let presses = self.presses.clone();
                div().track_focus(&self.focus).size_full().p(px(20.)).child(
                    div()
                        .relative()
                        .w(px(240.))
                        .h(px(200.))
                        .child(
                            ScrollArea::new("rows").track_scroll(&self.scroll).size_full().child(
                                div()
                                    .id("row")
                                    .w_full()
                                    .h(px(600.))
                                    .on_mouse_down(gpui::MouseButton::Left, move |_, _, _| {
                                        presses.set(presses.get() + 1)
                                    }),
                            ),
                        )
                        .child(overlay_probe(&self.area_probe)),
                )
            }
        }

        let mut stage = Stage::open(cx, |focus| Rows {
            focus,
            scroll: ScrollHandle::new(),
            presses: Default::default(),
            area_probe: Probe::default(),
        });
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        let area = measured(&stage.read(|v| v.area_probe.clone()));

        // A press away from the trailing strip reaches the content.
        stage.click(area.center());
        assert_eq!(stage.read(|v| v.presses.get()), 1);
        assert_eq!(stage.read(|v| v.scroll.offset().y), px(0.));

        // A press in the strip, below the thumb, jumps along the track instead.
        let in_strip = point(area.right() - px(6.), area.bottom() - px(30.));
        stage.move_to(in_strip);
        stage.draw();
        stage.click(in_strip);
        assert_eq!(stage.read(|v| v.presses.get()), 1);
        assert!(stage.read(|v| v.scroll.offset().y) < px(0.));
    }

    #[gpui::test]
    fn padding_scrolls_with_content_and_keeps_scrollbar_at_outer_edge(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| {
            let mut region = Region::new(focus, 200., 300.);
            region.padding = (px(16.), px(20.), px(30.));
            region
        });
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        let tokens = Tokens::DEFAULT.scrollbar;
        let area = measured(&stage.read(|r| r.area_probe.clone()));
        let content_top = measured(&stage.read(|r| r.content_probe.clone()));

        // Horizontal padding insets the content; top padding pushes it down.
        assert_eq!(content_top.left(), area.left() + px(16.));
        assert_eq!(content_top.size.width, area.size.width - px(32.));
        assert_eq!(content_top.top(), area.top() + px(20.));

        // Scrollable extent includes both top and bottom padding: 300 + 20 + 30 - 200 = 150.
        assert_eq!(stage.read(|r| r.scroll.max_offset().y), px(150.));

        // Scrolling to the end scrolls top padding away and reveals bottom padding.
        scroll_wheel(&mut stage, area.center(), px(-150.));
        let content_bottom = measured(&stage.read(|r| r.content_probe.clone()));
        assert_eq!(content_bottom.top(), area.top() + px(20.) - px(150.));
        assert_eq!(content_bottom.bottom(), area.bottom() - px(30.));

        // The scrollbar stays at the outer trailing edge, not inset by horizontal padding.
        let (thumb, _, _) = thumb_quads(&mut stage)[0];
        assert!((thumb.right() - (area.right() - px(tokens.thumb_inset))).abs() < px(0.5));
    }

    #[gpui::test]
    fn retained_scroll_handle_persists_across_renders(cx: &mut TestAppContext) {
        struct Unmanaged {
            focus: FocusHandle,
            revision: usize,
            area_probe: Probe,
            content_probe: Probe,
        }

        impl Render for Unmanaged {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().track_focus(&self.focus).size_full().child(
                    div()
                        .relative()
                        .w(px(200.))
                        .h(px(120.))
                        .child(
                            ScrollArea::new("retained").size_full().child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(px(360.))
                                    .child(format!("rev {}", self.revision))
                                    .child(overlay_probe(&self.content_probe)),
                            ),
                        )
                        .child(overlay_probe(&self.area_probe)),
                )
            }
        }

        let mut stage = Stage::open(cx, |focus| Unmanaged {
            focus,
            revision: 0,
            area_probe: Probe::default(),
            content_probe: Probe::default(),
        });
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        let area = measured(&stage.read(|v| v.area_probe.clone()));
        let before = measured(&stage.read(|v| v.content_probe.clone())).top();

        scroll_wheel(&mut stage, area.center(), px(-90.));
        let scrolled = measured(&stage.read(|v| v.content_probe.clone())).top();
        assert_eq!(scrolled, before - px(90.));

        // Re-rendering the view keeps the retained scroll position.
        stage.change(|v| v.revision += 1);
        assert_eq!(measured(&stage.read(|v| v.content_probe.clone())).top(), scrolled);
    }

    #[gpui::test]
    fn sizing_supports_flex_max_height_and_shrink_wrap(cx: &mut TestAppContext) {
        struct Layouts {
            focus: FocusHandle,
            flex_probe: Probe,
            short_max_probe: Probe,
            tall_max_probe: Probe,
            auto_width_probe: Probe,
        }

        impl Render for Layouts {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .track_focus(&self.focus)
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div().flex().flex_col().w(px(220.)).h(px(100.)).child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .child(
                                    ScrollArea::new("flex")
                                        .flex_1()
                                        .min_h_0()
                                        .child(div().h(px(300.))),
                                )
                                .child(overlay_probe(&self.flex_probe)),
                        ),
                    )
                    .child(
                        div()
                            .relative()
                            .w(px(220.))
                            .child(
                                ScrollArea::new("short-max")
                                    .max_h(px(120.))
                                    .child(div().h(px(50.))),
                            )
                            .child(overlay_probe(&self.short_max_probe)),
                    )
                    .child(
                        div()
                            .relative()
                            .w(px(220.))
                            .child(
                                ScrollArea::new("tall-max")
                                    .max_h(px(120.))
                                    .child(div().h(px(300.))),
                            )
                            .child(overlay_probe(&self.tall_max_probe)),
                    )
                    .child(
                        div().flex().items_start().child(
                            div()
                                .relative()
                                .child(
                                    ScrollArea::new("auto-width")
                                        .max_h(px(100.))
                                        .child(div().w(px(140.)).h(px(60.))),
                                )
                                .child(overlay_probe(&self.auto_width_probe)),
                        ),
                    )
            }
        }

        let mut stage = Stage::open(cx, |focus| Layouts {
            focus,
            flex_probe: Probe::default(),
            short_max_probe: Probe::default(),
            tall_max_probe: Probe::default(),
            auto_width_probe: Probe::default(),
        });
        assert_eq!(measured(&stage.read(|v| v.flex_probe.clone())).size, size(px(220.), px(100.)));
        assert_eq!(
            measured(&stage.read(|v| v.short_max_probe.clone())).size,
            size(px(220.), px(50.))
        );
        assert_eq!(
            measured(&stage.read(|v| v.tall_max_probe.clone())).size,
            size(px(220.), px(120.))
        );
        assert_eq!(
            measured(&stage.read(|v| v.auto_width_probe.clone())).size,
            size(px(140.), px(60.))
        );
    }

    #[gpui::test]
    fn keyboard_traversal_visits_controls_inside_scroll_area_and_adds_no_role(
        cx: &mut TestAppContext,
    ) {
        struct Form {
            focus: FocusHandle,
        }

        impl Render for Form {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .track_focus(&self.focus)
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(Button::new("before").label("Before"))
                    .child(
                        ScrollArea::new("form-scroll")
                            .w(px(240.))
                            .h(px(80.))
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .p(px(8.))
                            .child(Button::new("inside-1").label("First"))
                            .child(div().h(px(120.)))
                            .child(Button::new("inside-2").label("Second")),
                    )
                    .child(Button::new("after").label("After"))
            }
        }

        let mut stage = Stage::open(cx, |focus| Form { focus });
        let names: Vec<_> = ["Before", "First", "Second", "After"]
            .into_iter()
            .map(|name| Some(name.to_owned()))
            .collect();
        assert_eq!(stage.tab_order(), names);

        // Only the four buttons expose roles; ScrollArea and its scrollbar add none.
        let roles: Vec<_> = stage
            .cx
            .update(|window, _| gpui_base::test_support::snapshots(window))
            .into_iter()
            .filter_map(|node| node.role())
            .collect();
        assert_eq!(roles, vec![gpui::Role::Button; 4]);
    }

    #[gpui::test]
    fn reduced_motion_snaps_visibility_without_animation_frames(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Region::new(focus, 200., 600.));
        let area = measured(&stage.read(|r| r.area_probe.clone()));

        // With motion enabled, scrolling starts an animated fade-in.
        scroll_wheel(&mut stage, area.center(), px(-60.));
        assert!(stage.next_frame() > 0);

        // Under reduced motion, visibility adopts full opacity at once and
        // requests no animation frames.
        let mut reduced = Stage::open(cx, |focus| Region::new(focus, 200., 600.));
        reduced.cx.update(|_, cx| cx.set_reduce_motion(true));
        let area = measured(&reduced.read(|r| r.area_probe.clone()));
        scroll_wheel(&mut reduced, area.center(), px(-60.));
        assert_eq!(reduced.next_frame(), 0);
        let (_, color, _) = thumb_quads(&mut reduced)[0];
        assert!((color.a - Tokens::DEFAULT.scrollbar.thumb_opacity).abs() < 0.02);
    }

    struct Form {
        focus: FocusHandle,
        scroll: ScrollHandle,
    }

    impl Render for Form {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let gap = || div().h(px(400.)).flex_none();
            div().track_focus(&self.focus).child(
                ScrollArea::new("form")
                    .track_scroll(&self.scroll)
                    .w(px(240.))
                    .h(px(200.))
                    .child(Button::new("first").label("First"))
                    .child(gap())
                    .child(Button::new("last").label("Last")),
            )
        }
    }

    #[gpui::test]
    fn tab_scrolls_the_control_it_reaches_into_view(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Form { focus, scroll: ScrollHandle::new() });
        let end = stage.read(|form| -form.scroll.max_offset().y);
        assert!(end < px(0.));

        stage.key("tab");
        assert_eq!(stage.semantics("first").focused(), Some(true));
        assert_eq!(stage.read(|form| form.scroll.offset().y), px(0.));
        stage.key("tab");
        assert_eq!(stage.semantics("last").focused(), Some(true));
        assert_eq!(stage.read(|form| form.scroll.offset().y), end);
        stage.key("shift-tab");
        assert_eq!(stage.read(|form| form.scroll.offset().y), px(0.));
    }

    struct Inset {
        focus: FocusHandle,
        scroll: ScrollHandle,
    }

    impl Render for Inset {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let gap = || div().h(px(400.)).flex_none();
            div().track_focus(&self.focus).child(
                ScrollArea::new("pane")
                    .track_scroll(&self.scroll)
                    .scrollbar_inset_top(px(40.))
                    .scrollbar_inset_bottom(px(20.))
                    .w(px(240.))
                    .h(px(200.))
                    .child(gap())
                    .child(Button::new("first").label("First"))
                    .child(gap())
                    .child(Button::new("last").label("Last"))
                    .child(gap()),
            )
        }
    }

    #[gpui::test]
    fn tab_brings_a_control_and_its_outline_clear_of_the_insets(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Inset { focus, scroll: ScrollHandle::new() });
        let outline = |stage: &mut Stage<'_, Inset>| {
            stage.draw();
            let outlines = stage.outlines();
            assert_eq!(outlines.len(), 1);
            (outlines[0].top(), outlines[0].bottom())
        };
        stage.key("tab");
        assert_eq!(stage.semantics("first").focused(), Some(true));
        assert_eq!(outline(&mut stage).1, px(180.));
        stage.key("tab");
        assert_eq!(stage.semantics("last").focused(), Some(true));
        assert_eq!(outline(&mut stage).1, px(180.));
        stage.key("shift-tab");
        assert_eq!(outline(&mut stage).0, px(40.));
    }

    struct Prose {
        focus: FocusHandle,
        scroll: ScrollHandle,
    }

    impl Render for Prose {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.focus)
                .child(
                    ScrollArea::new("prose")
                        .keyboard_scroll("License")
                        .track_scroll(&self.scroll)
                        .w(px(240.))
                        .h(px(200.))
                        .child(div().h(px(1000.)).flex_none()),
                )
                .child(Button::new("after").label("After"))
        }
    }

    #[gpui::test]
    fn the_keyboard_scrolls_a_region_that_is_a_tab_stop(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Prose { focus, scroll: ScrollHandle::new() });
        let offset = |stage: &mut Stage<'_, Prose>| stage.read(|prose| prose.scroll.offset().y);
        stage.key("down");
        assert_eq!(offset(&mut stage), px(0.), "the region has no focus yet");

        stage.key("tab");
        for (key, expected) in [
            ("down", -40.),
            ("pagedown", -200.),
            ("up", -160.),
            ("end", -800.),
            ("pagedown", -800.),
            ("pageup", -640.),
            ("home", 0.),
        ] {
            stage.key(key);
            assert_eq!(offset(&mut stage), px(expected), "after {key}");
        }
        let regions = stage.accessibility_nodes(Role::Region);
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0]["label"], "License");

        stage.key("tab");
        assert_eq!(stage.semantics("after").focused(), Some(true));
    }
}
