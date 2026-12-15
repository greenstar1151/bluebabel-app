//! A row with optional leading, supporting and trailing content.

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::{Space, Text, TextWeight, Theme};

/// Row content for a list, option or other interactive container. The parent
/// supplies interaction and selection semantics so trailing controls can have
/// their own keyboard and accessibility behavior.
#[derive(IntoElement)]
pub struct ListItem {
    id: ElementId,
    label: SharedString,
    description: Option<SharedString>,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
}

impl ListItem {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: None,
            leading: None,
            trailing: None,
        }
    }

    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }

    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_any_element());
        self
    }

    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }

    pub(crate) fn into_label(self) -> impl IntoElement {
        div().id(self.id).min_w_0().child(label_block(self.label, self.description))
    }
}

fn label_block(label: SharedString, description: Option<SharedString>) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(Text::body(label).weight(TextWeight::Medium).wrap().id("label"))
        .when_some(description, |col, text| {
            col.child(Text::label(text).muted().wrap().id("description"))
        })
}

impl RenderOnce for ListItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(cx);
        let slot = |element| div().flex().flex_none().items_center().child(element);
        div()
            .id(self.id)
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .min_h(px(theme.tokens.controls.min_target))
            .gap(theme.space(Space::Small))
            .py(theme.space(Space::ExtraSmall))
            .when_some(self.leading, |row, leading| row.child(slot(leading)))
            .child(label_block(self.label, self.description))
            .when_some(self.trailing, |row, trailing| row.child(slot(trailing)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Button,
        testing::{Probe, Stage, measured, probe},
    };
    use gpui::{Context, FocusHandle, Render, Role, TestAppContext};

    struct Row {
        focus: FocusHandle,
        leading: Probe,
        opened: usize,
    }

    impl Render for Row {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.focus).w(px(172.)).child(
                ListItem::new("headphones", "Studio headphones")
                    .description("Connected to the recording workstation")
                    .leading(div().relative().size(px(24.)).child(probe(&self.leading)))
                    .trailing(Button::new("details").label("Details").on_click(cx.listener(
                        |view, _, _, cx| {
                            view.opened += 1;
                            cx.notify();
                        },
                    ))),
            )
        }
    }

    #[gpui::test]
    fn long_text_leaves_room_for_the_leading_and_interactive_trailing_slots(
        cx: &mut TestAppContext,
    ) {
        let leading = Probe::default();
        let mut stage = Stage::open(cx, |focus| Row { focus, leading: leading.clone(), opened: 0 });

        assert_eq!(
            stage.text_nodes(),
            [
                (Role::Label, "Studio headphones".into()),
                (Role::Label, "Connected to the recording workstation".into()),
            ]
        );

        let leading = measured(&leading);
        let details = stage.semantics("details");
        let trailing = details.bounds();
        assert_eq!(leading.size.width, px(24.));
        assert!(leading.right() < trailing.left());
        assert_eq!(trailing.right(), leading.left() + px(172.));
        assert_eq!(leading.center().y, trailing.center().y);
        assert_eq!(details.role(), Some(Role::Button));
        assert_eq!(details.label(), Some("Details"));

        stage.key("tab");
        assert_eq!(stage.semantics("details").focused(), Some(true));
        stage.key("enter");
        stage.click(trailing.center());
        assert_eq!(stage.read(|view| view.opened), 2);
    }
}
