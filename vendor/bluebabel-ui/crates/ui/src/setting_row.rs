//! A labelled setting and its control.

use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div,
};

use crate::{ListItem, Space, Theme};

/// Places a control after its setting name and optional description. With
/// `stacked()` the control gets the full width beneath its label, for narrow
/// panels or a control containing several choices.
#[derive(IntoElement)]
pub struct SettingRow {
    row: ListItem,
    control: AnyElement,
    stacked: bool,
}

impl SettingRow {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        control: impl IntoElement,
    ) -> Self {
        Self { row: ListItem::new(id, label), control: control.into_any_element(), stacked: false }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.row = self.row.description(description);
        self
    }

    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.stacked {
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(Theme::get(cx).space(Space::ExtraSmall))
                .child(self.row.into_label())
                .child(self.control)
                .into_any_element()
        } else {
            self.row.trailing(self.control).into_any_element()
        }
    }
}
