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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, testing::Stage};
    use gpui::{Context, FocusHandle, InteractiveElement as _, Render, Role, TestAppContext, div};

    struct Commands {
        focus: FocusHandle,
        axis: Axis,
    }

    impl Render for Commands {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let toolbar = Toolbar::new("history", "Edit history");
            let toolbar =
                if self.axis == Axis::Vertical { toolbar.axis(self.axis) } else { toolbar };
            div()
                .track_focus(&self.focus)
                .flex()
                .items_start()
                .child(
                    toolbar
                        .child(Button::new("undo").label("Undo"))
                        .child(Button::new("repeat").label("Repeat").disabled(true))
                        .child(Button::new("redo").label("Redo")),
                )
                .child(Button::new("close").label("Close"))
        }
    }

    #[gpui::test]
    fn horizontal_arrow_keys_skip_disabled_controls_and_wrap_within_the_toolbar(
        cx: &mut TestAppContext,
    ) {
        let mut stage = Stage::open(cx, |focus| Commands { focus, axis: Axis::Horizontal });
        let toolbar = stage.semantics("history");
        assert_eq!((toolbar.role(), toolbar.label()), (Some(Role::Toolbar), Some("Edit history")));

        let undo = stage.semantics("undo").bounds();
        let redo = stage.semantics("redo").bounds();
        assert_eq!(undo.center().y, redo.center().y);
        assert!(undo.right() < redo.left());

        stage.key("tab");
        assert_eq!(stage.semantics("undo").focused(), Some(true));
        stage.key("right");
        assert_eq!(stage.semantics("redo").focused(), Some(true));
        stage.key("right");
        assert_eq!(stage.semantics("undo").focused(), Some(true));
        stage.key("left");
        assert_eq!(stage.semantics("redo").focused(), Some(true));
        stage.key("tab");
        assert_eq!(stage.semantics("close").focused(), Some(true));
    }

    #[gpui::test]
    fn a_vertical_toolbar_stacks_controls_and_uses_up_and_down(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Commands { focus, axis: Axis::Vertical });
        let undo = stage.semantics("undo").bounds();
        let redo = stage.semantics("redo").bounds();
        assert_eq!(undo.center().x, redo.center().x);
        assert!(undo.bottom() < redo.top());

        stage.key("tab");
        stage.key("right");
        assert_eq!(stage.semantics("undo").focused(), Some(true));
        stage.key("down");
        assert_eq!(stage.semantics("redo").focused(), Some(true));
        stage.key("up");
        assert_eq!(stage.semantics("undo").focused(), Some(true));
    }
}
