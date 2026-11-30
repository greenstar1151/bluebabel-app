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
