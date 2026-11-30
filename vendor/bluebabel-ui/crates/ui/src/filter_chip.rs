//! An independently selectable filter.

use gpui::{App, ElementId, IntoElement, RenderOnce, SharedString, Window, div, prelude::*, px};
use gpui_base::Toggle;

use crate::{Space, Text, Theme, interaction};

type OnChange = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// A controlled filter. Multiple chips can be selected at the same time.
#[derive(IntoElement)]
pub struct FilterChip {
    id: ElementId,
    label: SharedString,
    selected: bool,
    disabled: bool,
    on_change: Option<OnChange>,
}

impl FilterChip {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            selected: false,
            disabled: false,
            on_change: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, listener: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(listener));
        self
    }
}

impl RenderOnce for FilterChip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let palette = theme.control_palette(self.disabled);
        let controls = theme.tokens.controls;
        let height = px(controls.compact.height);
        let focus = interaction::focus_handle(&self.id, window, cx);
        let selected = self.selected;
        let ink = if selected { palette.on_accent } else { palette.on_surface };
        let fill = if selected { palette.accent } else { palette.surface };
        interaction::debug_assert_named("FilterChip", &self.id, Some(&self.label));
        let face = div()
            .relative()
            .h(height)
            .min_w(px(controls.min_target))
            .flex()
            .items_center()
            .justify_center()
            .px(theme.space(Space::Medium))
            .rounded_full()
            .border_1()
            .border_color(if selected { fill } else { palette.on_surface_muted })
            .bg(fill)
            .when(!self.disabled, |face| face.hover(|s| s.bg(crate::mix(fill, ink, 0.08))))
            .child(Text::label(self.label.clone()).color(ink))
            .when(!self.disabled && interaction::focus_visible(&focus, window), |face| {
                face.child(interaction::focus_outline(None, height, cx))
            });
        Toggle::new(self.id)
            .track_focus(&focus)
            .pressed(selected)
            .disabled(self.disabled)
            .accessibility_label(self.label)
            .flex()
            .items_center()
            .min_h(px(controls.min_target))
            .when_some(self.on_change, |control, change| {
                control.on_change(move |value, _, window, cx| change(&value, window, cx))
            })
            .child(face)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Stage;
    use gpui::{Context, FocusHandle, TestAppContext};

    struct Filters {
        root: FocusHandle,
        selected: bool,
    }

    impl Render for Filters {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.root)
                .child(FilterChip::new("events", "Events").selected(self.selected).on_change(
                    cx.listener(|view, value, _, cx| {
                        view.selected = *value;
                        cx.notify();
                    }),
                ))
                .child(FilterChip::new("unavailable", "Audio").disabled(true))
        }
    }

    #[gpui::test]
    fn keyboard_toggles_the_filter_and_skips_disabled_chips(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |root| Filters { root, selected: false });
        assert_eq!(stage.tab_order(), vec![Some(String::from("Events"))]);
        stage.key("tab");
        stage.key("space");
        assert!(stage.read(|view| view.selected));
        stage.key("enter");
        assert!(!stage.read(|view| view.selected));
    }
}
