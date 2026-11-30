//! A labelled group of related commands.

use gpui::{
    AnyElement, App, Axis, ElementId, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, prelude::FluentBuilder as _,
};

use crate::{Radius, Space, Theme, interaction};

/// Groups controls and lets the arrow keys move focus along their axis.
#[derive(IntoElement)]
pub struct Toolbar {
    id: ElementId,
    label: SharedString,
    axis: Axis,
    children: Vec<AnyElement>,
}

impl Toolbar {
    /// Creates a horizontal toolbar. Its label describes the commands as a group.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), label: label.into(), axis: Axis::Horizontal, children: Vec::new() }
    }

    /// Changes the layout, arrow keys and accessibility orientation together.
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }
}

impl ParentElement for Toolbar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Toolbar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(cx);
        interaction::debug_assert_named("Toolbar", &self.id, Some(&self.label));
        gpui_base::Toolbar::new(self.id)
            .axis(self.axis)
            .aria_label(self.label)
            .flex()
            .when(self.axis == Axis::Vertical, |bar| bar.flex_col())
            .items_center()
            .gap(theme.space(Space::Small))
            .p(theme.space(Space::Small))
            .rounded(theme.radius(Radius::Large))
            .bg(theme.palette().surface_raised)
            .children(self.children)
    }
}
