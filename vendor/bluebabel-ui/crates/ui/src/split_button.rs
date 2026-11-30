//! A primary command paired with a menu of related commands.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, IntoElement, ParentElement as _, RenderOnce, SharedString,
    Styled as _, Window, div, px,
};

use crate::{
    Theme, interaction,
    menu::{ActionPart, ClickHandler, Menu, MenuItem, action_button},
};

/// Two adjacent buttons with separate accessible names and activation targets.
/// Activating the leading button runs the primary command immediately.
#[derive(IntoElement)]
pub struct SplitButton {
    id: ElementId,
    label: SharedString,
    menu: Menu,
    disabled: bool,
    on_click: Option<ClickHandler>,
}

impl SplitButton {
    /// Names the primary action and the adjacent menu trigger.
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        menu_label: impl Into<SharedString>,
    ) -> Self {
        let id = id.into();
        let menu = Menu::new(interaction::channel(&id, "options"), menu_label).trailing();
        Self { id, label: label.into(), menu, disabled: false, on_click: None }
    }

    /// Adds an action to the dropdown, preserving insertion order.
    pub fn item(mut self, item: MenuItem) -> Self {
        self.menu = self.menu.item(item);
        self
    }

    /// Sets whether both halves ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets the primary action for pointer, keyboard and accessibility activation.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for SplitButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        interaction::debug_assert_named("SplitButton", &self.id, Some(&self.label));
        let focus = interaction::focus_handle(&self.id, window, cx);
        let gap = Theme::get(cx).tokens.segments.gap;
        let primary = action_button(
            self.id,
            self.label,
            &focus,
            self.disabled,
            ActionPart::Leading,
            window,
            cx,
        )
        .on_click(move |event, window, cx| {
            if let Some(handler) = &self.on_click {
                handler(event, window, cx);
            }
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(gap))
            .child(primary)
            .child(self.menu.disabled(self.disabled))
    }
}
