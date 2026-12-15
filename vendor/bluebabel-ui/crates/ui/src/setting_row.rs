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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Button,
        testing::{Probe, Stage, measured, probe},
    };
    use gpui::{Context, FocusHandle, InteractiveElement as _, Render, Role, TestAppContext, px};

    struct Settings {
        focus: FocusHandle,
        control: Probe,
        stacked: bool,
    }

    impl Render for Settings {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let control = div()
                .relative()
                .child(Button::new("change").label("Change"))
                .child(probe(&self.control));
            let row = SettingRow::new("input", "Input device", control)
                .description("Used for voice calls");
            div().track_focus(&self.focus).w(px(240.)).child(if self.stacked {
                row.stacked()
            } else {
                row
            })
        }
    }

    #[gpui::test]
    fn stacking_places_the_same_setting_and_control_on_separate_lines(cx: &mut TestAppContext) {
        let control = Probe::default();
        let mut stage =
            Stage::open(cx, |focus| Settings { focus, control: control.clone(), stacked: false });
        let side = measured(&control);
        let text =
            [(Role::Label, "Input device".into()), (Role::Label, "Used for voice calls".into())];
        assert_eq!(stage.text_nodes(), text);

        stage.change(|view| view.stacked = true);
        let below = measured(&control);
        assert!(below.top() > side.top());
        assert!(below.left() < side.left());
        assert_eq!(below.size.width, px(240.));
        assert_eq!(stage.text_nodes(), text);

        stage.key("tab");
        let button = stage.semantics("change");
        assert_eq!(button.label(), Some("Change"));
        assert_eq!(button.focused(), Some(true));
    }
}
