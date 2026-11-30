//! A keyboard-scrollable viewport for uniform-height rows.

use std::ops::Range;

use gpui::{
    App, ElementId, IntoElement, KeyDownEvent, Pixels, RenderOnce, Role, SharedString, UniformList,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

use crate::{Theme, interaction};

/// A named list that builds visible rows on demand using GPUI's uniform list.
/// All rows must have the same height. Give its parent a definite height, or
/// set [`height`](Self::height) on the list itself.
#[derive(IntoElement)]
pub struct VirtualList {
    id: ElementId,
    label: SharedString,
    items: UniformList,
    count: usize,
    scroll: Option<UniformListScrollHandle>,
    height: Option<Pixels>,
}

impl VirtualList {
    pub fn new<R: IntoElement>(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        count: usize,
        render: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
    ) -> Self {
        let id = id.into();
        let items = uniform_list(interaction::channel(&id, "rows"), count, render);
        Self { id, label: label.into(), items, count, scroll: None, height: None }
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    /// Shares the viewport's scroll position with the owning view.
    pub fn track_scroll(mut self, scroll: &UniformListScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }
}

impl RenderOnce for VirtualList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = interaction::focus_handle(&self.id, window, cx).tab_stop(true);
        let outlined = interaction::focus_visible(&focus, window);
        let scroll = self.scroll.unwrap_or_else(|| {
            window
                .use_keyed_state(interaction::channel(&self.id, "scroll"), cx, |_, _| {
                    UniformListScrollHandle::new()
                })
                .read(cx)
                .clone()
        });
        let items = self.items.track_scroll(&scroll).size_full();
        let theme = Theme::get(cx);
        interaction::debug_assert_named("VirtualList", &self.id, Some(&self.label));
        div()
            .id(self.id)
            .role(Role::List)
            .aria_label(self.label)
            .track_focus(&focus)
            .size_full()
            .when_some(self.height, |list, height| list.h(height))
            .border_1()
            .border_color(if outlined {
                theme.palette().on_surface
            } else {
                gpui::transparent_black()
            })
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                if !focus.is_focused(window) || e.keystroke.modifiers.modified() {
                    return;
                }
                let state = scroll.0.borrow();
                let base = &state.base_handle;
                let Some(size) = state.last_item_size else {
                    return;
                };
                let page = size.item.height;
                let row = size.contents.height / self.count.max(1) as f32;
                let mut offset = base.offset();
                let end = (page - size.contents.height).min(px(0.));
                offset.y = match e.keystroke.key.as_str() {
                    "up" => offset.y + row,
                    "down" => offset.y - row,
                    "pageup" => offset.y + page,
                    "pagedown" => offset.y - page,
                    "home" => px(0.),
                    "end" => end,
                    _ => return,
                }
                .clamp(end, px(0.));
                base.set_offset(offset);
                window.refresh();
                cx.stop_propagation();
            })
            .child(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Stage;
    use gpui::{Context, FocusHandle, TestAppContext};

    struct Rows {
        root: FocusHandle,
        scroll: UniformListScrollHandle,
    }

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.root).child(
                VirtualList::new("list", "Events", 200, |range, _, _| {
                    assert!(range.len() < 200);
                    range.map(|i| div().h(px(24.)).child(format!("Row {i}"))).collect()
                })
                .track_scroll(&self.scroll)
                .height(px(120.)),
            )
        }
    }

    #[gpui::test]
    fn keyboard_pages_to_the_end_and_back_without_rendering_every_row(cx: &mut TestAppContext) {
        let mut stage =
            Stage::open(cx, |root| Rows { root, scroll: UniformListScrollHandle::new() });
        let scroll = stage.read(|v| v.scroll.clone());
        let offset = || scroll.0.borrow().base_handle.offset().y;
        stage.key("tab");
        stage.key("pagedown");
        assert!(offset() < px(0.));
        stage.key("end");
        assert_eq!(offset(), -scroll.0.borrow().base_handle.max_offset().y);
        stage.key("home");
        assert_eq!(offset(), px(0.));
    }
}
