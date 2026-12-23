//! A single-line search field with native editing, selection and IME support.

use gpui::{prelude::*, *};
use gpui_base::input::{Input, InputAccessibility, InputEditorStyle};
pub use gpui_base::input::{InputEvent as SearchEvent, InputState as SearchState};

use crate::{Radius, Space, Theme, interaction};

/// An editable query. Retain a [`SearchState`] in the owning view and subscribe
/// to [`SearchEvent::Change`] to filter results when its value changes.
#[derive(IntoElement)]
pub struct SearchField {
    input: Entity<SearchState>,
    label: SharedString,
}

impl SearchField {
    /// Uses the label for the accessible name and the empty field's prompt.
    pub fn new(input: &Entity<SearchState>, label: impl Into<SharedString>) -> Self {
        Self { input: input.clone(), label: label.into() }
    }
}

impl RenderOnce for SearchField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let height = px(theme.tokens.controls.min_target);
        let radius = theme.radius(Radius::Small);
        let focus = self.input.focus_handle(cx);
        let focused = interaction::focus_visible(&focus, window);
        let palette = theme.control_palette(self.input.read(cx).presentation().is_disabled());
        self.input.update(cx, |state, cx| {
            if state.presentation().placeholder() != &self.label {
                state.set_placeholder(self.label.clone(), window, cx);
            }
            state.set_accessibility(
                InputAccessibility::new(Some(Role::SearchInput))
                    .with_label(Some(self.label.clone()))
                    .with_placeholder(Some(self.label)),
            );
            state.set_editor_style(InputEditorStyle {
                foreground: palette.on_surface,
                muted_foreground: palette.on_surface_muted,
                background: palette.surface_raised,
                selection: palette.on_surface.opacity(0.22),
                caret: palette.on_surface,
                border: palette.outline,
                ..Default::default()
            });
        });
        let enabled = !self.input.read(cx).presentation().is_disabled();
        let typography = &theme.tokens.typography;
        div()
            .font_family(typography.family)
            .text_size(px(typography.body.size))
            .line_height(px(typography.body.line_height))
            .relative()
            .w_full()
            .min_w_0()
            .h(height)
            .flex()
            .items_center()
            .px(theme.space(Space::Medium))
            .rounded(radius)
            .bg(palette.surface_raised)
            .border_1()
            .border_color(palette.outline)
            .when(enabled, |field| {
                field
                    .cursor_text()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| focus.focus(window, cx))
            })
            .child(div().flex_1().min_w_0().child(Input::new(&self.input)))
            .when(enabled && focused, |field| {
                field.child(
                    interaction::focus_outline(None, height, cx).corners(Corners::all(radius)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use crate::{SearchField, SearchState, testing::Stage};
    use gpui::{
        AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
        ParentElement, Render, TestAppContext, Window, div,
    };

    struct SearchView {
        root: FocusHandle,
        input: Option<Entity<SearchState>>,
    }

    impl Render for SearchView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let input = self.input.get_or_insert_with(|| cx.new(|cx| SearchState::new(window, cx)));
            div().track_focus(&self.root).child(SearchField::new(input, "Search events"))
        }
    }

    #[gpui::test]
    fn query_and_focus_survive_a_redraw(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |root| SearchView { root, input: None });
        let input = stage.read(|view| view.input.clone().unwrap());
        stage.key("tab");
        stage.cx.update(|window, cx| {
            assert!(input.focus_handle(cx).is_focused(window));
            input.update(cx, |state, cx| state.set_value("Headphones", window, cx));
        });
        stage.change(|_| {});
        stage.cx.update(|window, cx| {
            assert_eq!(input.read(cx).value().as_ref(), "Headphones");
            assert!(input.focus_handle(cx).is_focused(window));
        });
    }
}
