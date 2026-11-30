//! The island container.

use gpui::{
    AnyElement, App, IntoElement, ParentElement, Refineable as _, RenderOnce, StyleRefinement,
    Styled, Window, div, px,
};

use crate::theme::{Radius, Space, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurfaceKind {
    Island,
    Raised,
    Floating,
}

/// A neutral container that separates its content from what is around it by
/// tone and rounding. Surfaces never cast a shadow.
///
/// There is one constructor per role:
///
/// | Constructor | Role | Fill | Radius | Padding |
/// |---|---|---|---|---|
/// | [`Surface::new`] | an island on the window background | `surface` | large | extra large |
/// | [`Surface::raised`] | a group of related content inside an island | `surface_raised` | medium | medium |
/// | [`Surface::floating`] | a popover, menu or dock over other content | `surface` with an `outline` boundary | large | large |
///
/// A raised surface is meant to sit inside an island; directly on the window
/// background the two tones are too close to read as a container.
///
/// The surface sets the text colour of its content to `on_surface`, so
/// [`Text`](crate::Text) inside it needs no colour.
///
/// ```ignore
/// Surface::new()
///     .flex()
///     .flex_col()
///     .gap(cx.theme().space(Space::Medium))
///     .child(Text::title("Battery"))
///     .child(Surface::raised().child(Text::body("Left 87 %")))
/// ```
///
/// `Surface` implements [`Styled`] so that layout can be set on it directly.
/// Styles set that way are applied last; use them for layout and size, and
/// leave fill, radius and padding to the constructor, [`radius`](Self::radius)
/// and [`padding`](Self::padding) so that surfaces stay consistent.
#[derive(IntoElement)]
pub struct Surface {
    kind: SurfaceKind,
    radius: Option<Radius>,
    padding: Option<Space>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl Surface {
    fn with_kind(kind: SurfaceKind) -> Self {
        Surface {
            kind,
            radius: None,
            padding: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    /// An island resting on the window background.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Surface::with_kind(SurfaceKind::Island)
    }

    /// A group of related content inside an island.
    pub fn raised() -> Self {
        Surface::with_kind(SurfaceKind::Raised)
    }

    /// A surface that floats over other content, such as a popover.
    ///
    /// It has a hairline boundary in the `outline` role, as thick as the
    /// tokens say, because the content beneath a floating surface can have
    /// the same tone as the surface. The boundary is inside the surface's
    /// box and its padding is measured from
    /// the box edge, so a floating surface lays out like the other two.
    pub fn floating() -> Self {
        Surface::with_kind(SurfaceKind::Floating)
    }

    /// Overrides the corner radius of the role with a step of the shape
    /// scale. Pick the step by the surface's scope, not its size on screen.
    pub fn radius(mut self, radius: Radius) -> Self {
        self.radius = Some(radius);
        self
    }

    /// Overrides the padding of the role. [`Space::None`] lets content such
    /// as a list reach the edge; the content is then responsible for staying
    /// clear of the rounded corners.
    pub fn padding(mut self, padding: Space) -> Self {
        self.padding = Some(padding);
        self
    }
}

impl Styled for Surface {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Surface {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Surface {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let palette = theme.palette();
        let (fill, radius, padding) = match self.kind {
            SurfaceKind::Island => (palette.surface, Radius::Large, Space::ExtraLarge),
            SurfaceKind::Raised => (palette.surface_raised, Radius::Medium, Space::Medium),
            SurfaceKind::Floating => (palette.surface, Radius::Large, Space::Large),
        };
        let boundary = if self.kind == SurfaceKind::Floating {
            theme.tokens.surfaces.floating_outline_width
        } else {
            0.0
        };
        let padding = theme.space(self.padding.unwrap_or(padding));

        let mut surface = div()
            .bg(fill)
            .text_color(palette.on_surface)
            .rounded(theme.radius(self.radius.unwrap_or(radius)))
            // GPUI lays padding out inside the border; subtracting the
            // boundary keeps content at the same inset in every role.
            .p((padding - px(boundary)).max(px(0.)));
        if boundary > 0.0 {
            surface = surface.border(px(boundary)).border_color(palette.outline);
        }
        surface.style().refine(&self.style);
        surface.children(self.children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        testing::{self, Probe, measured},
        theme::Appearance,
    };
    use gpui::{Context, Render, TestAppContext, point};

    /// A piece of content that records where it was laid out.
    fn probe(into: &Probe) -> impl IntoElement {
        div().relative().size(px(10.)).child(testing::probe(into))
    }

    struct Sheet {
        island: Probe,
        raised: Probe,
        floating: Probe,
        flush: Probe,
    }

    impl Render for Sheet {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let at =
                |top: f32, surface: Surface| div().absolute().left_0().top(px(top)).child(surface);
            div()
                .size_full()
                .child(at(0., Surface::new().child(probe(&self.island))))
                .child(at(100., Surface::raised().child(probe(&self.raised))))
                .child(at(200., Surface::floating().child(probe(&self.floating))))
                .child(at(300., Surface::floating().padding(Space::None).child(probe(&self.flush))))
        }
    }

    #[gpui::test]
    fn content_sits_at_the_padding_of_each_role(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Appearance::Light, cx));
        let probes: [Probe; 4] = Default::default();
        let (_, cx) = cx.add_window_view({
            let [island, raised, floating, flush] = probes.clone();
            move |_, _| Sheet { island, raised, floating, flush }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let origin = |probe: &Probe| measured(probe).origin;
        let [island, raised, floating, flush] = &probes;
        assert_eq!(origin(island), point(px(24.), px(24.)));
        assert_eq!(origin(raised), point(px(12.), px(112.)));
        // The boundary is part of the inset, not added to it.
        assert_eq!(origin(floating), point(px(16.), px(216.)));
        // Without padding, only the boundary separates content from the edge.
        assert_eq!(origin(flush), point(px(1.), px(301.)));
    }
}
