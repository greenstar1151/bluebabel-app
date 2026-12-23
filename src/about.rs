//! The About window: the app's version and the licenses of the software it contains.

use std::io::{self, Write as _};
use std::rc::Rc;

use bluebabel_ui::{
    ActiveTheme as _, Button, ButtonVariant, ControlSize, Radius, ScrollArea, SearchEvent,
    SearchField, SearchState, Space, Surface, Text, TextWeight, Theme, Tooltip, VirtualList,
};
use gpui_kit::*;

#[cfg(bluetooth)]
use crate::CloseWindow;
use crate::icons::{APP_ICON, Icon};
use crate::licenses::Licenses;
use crate::single_window::SingleWindow;
use crate::{keyed_focus_handle, window_frame, window_options, window_top_inset};

const SOURCE_CODE: &str = "https://github.com/greenstar1151/bluebabel-app";
/// Where the window's key bindings apply.
const KEY_CONTEXT: &str = "About";
/// The widest a page's content gets. The lines of a license text fit in it.
const CONTENT_WIDTH: f32 = 600.;
/// The border that marks the row with the keyboard focus.
const ROW_BORDER: Pixels = px(2.);

gpui_kit::actions!(about, [Back]);

#[derive(Default)]
struct AboutWindow(SingleWindow);

impl Global for AboutWindow {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(AboutWindow::default());
    cx.bind_keys([KeyBinding::new("escape", Back, Some(KEY_CONTEXT))]);
}

/// Whether the window is neither open nor about to be.
pub(crate) fn is_closed(cx: &App) -> bool {
    let window = cx.global::<AboutWindow>().0;
    matches!(window, SingleWindow::Closed) || window.has_closed(&cx.windows())
}

/// Brings the window to the front, opening it if it is closed.
pub(crate) fn show(cx: &mut App) {
    if !is_closed(cx) {
        // A window that is still opening comes to the front once it is open.
        if let SingleWindow::Open(window) = cx.global::<AboutWindow>().0 {
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }
        return;
    }
    set_window(SingleWindow::Opening, cx);
    let options = window_options(
        "About BlueBabel",
        size(px(640.), px(560.)),
        size(px(420.), px(400.)),
        cx,
    );
    let opening = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| AboutView::new(window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| match opened {
            Ok((window, _)) => set_window(SingleWindow::Open(window), cx),
            Err(error) => {
                let _ = writeln!(io::stderr(), "cannot open the About window: {error:#}");
                #[cfg(target_os = "windows")]
                crate::failure::report_window(
                    crate::failure::ABOUT_FAILED,
                    format_args!("{error:#}"),
                );
                set_window(SingleWindow::Closed, cx);
            }
        });
    })
    .detach();
}

fn set_window(window: SingleWindow, cx: &mut App) {
    cx.global_mut::<AboutWindow>().0 = window;
    #[cfg(target_os = "macos")]
    crate::shell::update_dock(cx);
}

/// The button that opens the window, for the row of small buttons at the end of a view.
pub(crate) fn open_button(cx: &App) -> impl IntoElement + use<> {
    let color = cx.theme().palette().on_surface_muted;
    Tooltip::new(
        "about-tooltip",
        "About BlueBabel",
        Button::new("about")
            .icon(Icon::Info.render(16., color))
            .accessibility_label("About BlueBabel")
            .variant(ButtonVariant::Text)
            .size(ControlSize::Compact)
            .on_click(|_, _, cx| show(cx)),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    About,
    Components,
    Component(usize),
}

pub(crate) struct AboutView {
    focus: FocusHandle,
    page: Page,
    licenses: Rc<Licenses>,
    search: Entity<SearchState>,
    /// The positions of the components that match the search.
    matches: Rc<Vec<usize>>,
    list: UniformListScrollHandle,
}

impl AboutView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |_, window, cx| {
            Theme::set_appearance(window.appearance(), cx);
        })
        .detach();
        cx.on_focus_lost(window, |view, window, cx| view.focus.focus(window, cx))
            .detach();
        window_frame::observe(window, cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let search = cx.new(|cx| SearchState::new(window, cx));
        cx.subscribe(&search, |view, search, event, cx| {
            if let SearchEvent::Change = event {
                let query = search.read(cx).value();
                view.matches = Rc::new(view.licenses.matching(&query));
                view.list.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        })
        .detach();
        let licenses = Licenses::load();
        Self {
            focus,
            page: Page::About,
            matches: Rc::new(licenses.matching("")),
            licenses: Rc::new(licenses),
            search,
            list: UniformListScrollHandle::new(),
        }
    }

    fn open_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        // The control that opened the page is gone with the page it was on.
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.page {
            Page::About => {}
            Page::Components => self.open_page(Page::About, window, cx),
            Page::Component(_) => self.open_page(Page::Components, window, cx),
        }
    }

    fn render_about(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(theme.space(Space::Large))
            .px(theme.space(Space::ExtraLarge))
            .pt(window_top_inset(window, 40., Space::ExtraLarge, &theme))
            .pb(theme.space(Space::ExtraLarge))
            .child(img(APP_ICON).size(px(96.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(theme.space(Space::ExtraSmall))
                    .child(Text::heading("BlueBabel").id("app-name"))
                    .child(
                        Text::body(concat!(
                            "Version ",
                            env!("CARGO_PKG_VERSION"),
                            " · ",
                            env!("CARGO_PKG_LICENSE")
                        ))
                        .muted()
                        .id("app-version"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(theme.space(Space::Small))
                    .child(
                        Button::new("open-licenses")
                            .label("Open-source licenses")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_page(Page::Components, window, cx);
                            })),
                    )
                    .child(
                        Button::new("open-source-code")
                            .label("GitHub")
                            .accessibility_label("BlueBabel on GitHub")
                            .variant(ButtonVariant::Text)
                            .on_click(|_, _, cx| cx.open_url(SOURCE_CODE)),
                    ),
            )
            .into_any_element()
    }

    fn render_components(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let results = if self.matches.is_empty() {
            // Lines up with the text of a row, which starts after the list's own border.
            div()
                .px(px(1.) + ROW_BORDER + theme.space(Space::Small))
                .child(
                    Text::body("No matching components")
                        .muted()
                        .id("no-matches"),
                )
                .into_any_element()
        } else {
            self.render_component_list(cx)
        };
        let content = div()
            .mx_auto()
            .max_w(px(CONTENT_WIDTH))
            .size_full()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Medium))
            .child(self.render_page_heading("Open-source licenses".into(), cx))
            .child(SearchField::new(&self.search, "Search by name or license"))
            .child(div().relative().flex_1().min_h_0().child(results));
        div()
            .size_full()
            .px(theme.space(Space::ExtraLarge))
            .pt(window_top_inset(window, 40., Space::ExtraLarge, &theme))
            .child(content)
            .into_any_element()
    }

    fn render_component_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let view = cx.entity().downgrade();
        let licenses = self.licenses.clone();
        let matches = self.matches.clone();
        // The scrollbar takes every press on its strip, so the rows end before it. The list
        // goes on under it, so that the wheel scrolls there too.
        let strip = px(theme.tokens.scrollbar.track_width);
        let list = VirtualList::new(
            "components",
            "Open-source components",
            matches.len(),
            move |rows, window, cx| {
                rows.map(|row| {
                    let row =
                        render_component_row(&licenses, matches[row], view.clone(), window, cx);
                    div().w_full().pr(strip).child(row).into_any_element()
                })
                .collect()
            },
        )
        .track_scroll(&self.list);
        let scrollbar = gpui_base::Scrollbar::vertical(&self.list)
            .id("components-scrollbar")
            .mode(gpui_base::ScrollbarMode::Hover)
            .viewport_from_layout();
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right(-strip)
            .child(list)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(strip)
                    .child(scrollbar),
            )
            .into_any_element()
    }

    fn render_component(
        &self,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *cx.theme();
        let component = self.licenses.component(index);
        let heading = match &component.version {
            Some(version) => format!("{} {version}", component.name).into(),
            None => component.name.clone(),
        };
        let url = component.url.clone();
        let heading = div()
            .w_full()
            .max_w(px(CONTENT_WIDTH))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Medium))
            .child(self.render_page_heading(heading, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme.space(Space::Medium))
                    .child(
                        Text::body(component.license.clone())
                            .muted()
                            .wrap()
                            .id("component-license"),
                    )
                    .child(
                        Button::new("open-component-source")
                            .label("Source")
                            .accessibility_label(format!("Source code for {}", component.name))
                            .size(ControlSize::Compact)
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    ),
            );
        let texts = div()
            .max_w(px(CONTENT_WIDTH))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Medium))
            .children(
                self.licenses
                    .texts(component)
                    .enumerate()
                    .map(|(position, text)| {
                        Surface::new().child(
                            Text::label(text.clone())
                                .wrap()
                                .id(("license-text", position)),
                        )
                    }),
            );
        // Keeps the outline around the texts away from the window's rounded corners.
        let edge = theme.space(Space::Small);
        let padding = theme.space(Space::ExtraLarge) - edge;
        // Only the texts scroll, so that they do not pass under the window's buttons.
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Medium))
            .pt(window_top_inset(window, 40., Space::ExtraLarge, &theme))
            .child(div().px(theme.space(Space::ExtraLarge)).child(heading))
            .child(
                ScrollArea::new("component-scroll")
                    .keyboard_scroll("License text")
                    .flex_1()
                    .min_h_0()
                    .mx(edge)
                    .mb(edge)
                    .px(padding)
                    .pb(padding)
                    .scrollbar_inset_bottom(edge)
                    .child(texts),
            )
            .into_any_element()
    }

    fn render_page_heading(&self, title: SharedString, cx: &mut Context<Self>) -> Div {
        let theme = *cx.theme();
        div()
            .flex()
            .items_center()
            .gap(theme.space(Space::Small))
            .child(Tooltip::new(
                "back-tooltip",
                "Back (Esc)",
                Button::new("back")
                    .icon(Icon::ChevronLeft.render(16., theme.palette().on_surface))
                    .accessibility_label("Back")
                    .size(ControlSize::Compact)
                    .on_click(cx.listener(|view, _, window, cx| view.go_back(window, cx))),
            ))
            .child(Text::heading(title).truncate().id("page-heading"))
    }
}

fn render_component_row(
    licenses: &Licenses,
    index: usize,
    view: WeakEntity<AboutView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = *cx.theme();
    let palette = theme.palette();
    let component = licenses.component(index);
    let id = ElementId::from(("component", index));
    let focus = keyed_focus_handle(&id, window, cx);
    let focus_visible = focus.is_focused(window) && window.last_input_was_keyboard();
    let version = component.version.clone().unwrap_or_default();
    gpui_base::Button::new(id)
        .track_focus(&focus)
        .accessibility_label(format!(
            "{} {version}, {}",
            component.name, component.license
        ))
        .w_full()
        .h(px(theme.tokens.controls.min_target))
        .px(theme.space(Space::Small))
        .rounded(theme.radius(Radius::Small))
        .border(ROW_BORDER)
        .border_color(if focus_visible {
            palette.accent
        } else {
            transparent_black()
        })
        .flex()
        .items_center()
        .gap(theme.space(Space::Small))
        .cursor_pointer()
        .hover(|style| style.bg(palette.surface_raised))
        .on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| {
                view.open_page(Page::Component(index), window, cx);
            });
        })
        .child(Text::body(component.name.clone()).weight(TextWeight::Medium))
        .child(Text::label(version).muted())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_end()
                .child(Text::label(component.license.clone()).muted().truncate()),
        )
        .child(Icon::ChevronRight.render(14., palette.on_surface_muted))
        .into_any_element()
}

impl Render for AboutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.page {
            Page::About => self.render_about(window, cx),
            Page::Components => self.render_components(window, cx),
            Page::Component(index) => self.render_component(index, window, cx),
        };
        let root = div()
            .id("about-window")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .text_color(cx.theme().palette().on_surface)
            .on_action(cx.listener(|view, _: &Back, window, cx| view.go_back(window, cx)));
        #[cfg(bluetooth)]
        let root = root.on_action(|_: &CloseWindow, window, _| window.remove_window());
        window_frame::frame(root.child(page), window, cx)
    }
}

#[cfg(test)]
mod tests {
    use gpui_base::test_support::find;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Bounds, ElementId, KeyUpEvent, Keystroke, Modifiers,
        Pixels, PlatformInput, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
        WindowOptions, point, px,
    };

    use super::{AboutView, Licenses, SingleWindow};

    fn open(cx: &mut TestAppContext) -> AnyWindowHandle {
        let opening = cx.update(|cx| {
            gpui_kit::init(cx);
            bluebabel_ui::init(cx.window_appearance(), cx);
            super::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AboutView::new(window, cx))
            })
        });
        let (window, _) = cx.foreground_executor().block_test(opening).unwrap();
        cx.update_window(window, |_, window, _| window.activate_window())
            .unwrap();
        draw(window, cx);
        window
    }

    fn draw(window: AnyWindowHandle, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
    }

    /// Presses and releases each of `keys`. A button acts when its key is released.
    fn press(window: AnyWindowHandle, keys: &'static str, cx: &mut TestAppContext) {
        for key in keys.split(' ') {
            let keystroke = Keystroke::parse(key).unwrap();
            cx.simulate_keystrokes(window, key);
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
            })
            .unwrap();
            draw(window, cx);
        }
    }

    fn shows(window: AnyWindowHandle, id: impl Into<ElementId>, cx: &mut TestAppContext) -> bool {
        let id = id.into();
        cx.update_window(window, |_, window, _| find(window, &[], &id).is_some())
            .unwrap()
    }

    #[gpui_kit::test]
    fn a_search_leads_to_the_license_of_a_component_and_escape_leads_back(cx: &mut TestAppContext) {
        let first = ("component", 0_usize);
        let lucide = ("component", Licenses::load().matching("lucide")[0]);
        let window = open(cx);
        press(window, "tab enter", cx);
        assert!(!shows(window, "open-licenses", cx));
        assert!(shows(window, first, cx));

        // The back button comes first and the search field second.
        press(window, "tab tab", cx);
        cx.simulate_input(window, "lucide");
        draw(window, cx);
        assert!(!shows(window, first, cx));
        assert!(shows(window, lucide, cx));

        // The list scrolls with the keyboard, so it takes the focus before its rows.
        press(window, "tab tab enter", cx);
        assert!(shows(window, "open-component-source", cx));
        press(window, "escape", cx);
        assert!(!shows(window, "open-component-source", cx));
        assert!(shows(window, lucide, cx));
        press(window, "escape", cx);
        assert!(shows(window, "open-licenses", cx));
    }

    /// Opens the list and returns the window and the bounds of the first row.
    fn open_list(cx: &mut TestAppContext) -> (AnyWindowHandle, Bounds<Pixels>) {
        let window = open(cx);
        press(window, "tab enter", cx);
        let row = cx
            .update_window(window, |_, window, _| {
                find(window, &[], &("component", 0_usize).into())
                    .unwrap()
                    .bounds()
            })
            .unwrap();
        (window, row)
    }

    #[gpui_kit::test]
    fn the_wheel_scrolls_the_list_over_the_scrollbar_too(cx: &mut TestAppContext) {
        let (window, row) = open_list(cx);
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.simulate_event(ScrollEvent {
            position: point(row.right() + px(4.), row.center().y),
            delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
            ..Default::default()
        });
        draw(window, cx);
        assert!(!shows(window, ("component", 0_usize), cx));
    }

    #[gpui_kit::test]
    fn a_press_at_the_end_of_a_row_opens_the_component(cx: &mut TestAppContext) {
        let (window, row) = open_list(cx);
        let end = point(row.right() - px(4.), row.center().y);
        let mut visual = VisualTestContext::from_window(window, cx);
        // The scrollbar shows once the pointer is over it.
        visual.simulate_mouse_move(end, None, Modifiers::default());
        visual.simulate_click(end, Modifiers::default());
        draw(window, cx);
        assert!(shows(window, "open-component-source", cx));
    }

    #[gpui_kit::test]
    fn showing_the_window_again_does_not_open_a_second_one(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            bluebabel_ui::init(cx.window_appearance(), cx);
            super::init(cx);
            super::show(cx);
            super::show(cx);
        });
        cx.run_until_parked();
        cx.update(super::show);
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 1);

        let window = cx.windows()[0];
        cx.update_window(window, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(super::is_closed(cx));
            super::show(cx);
            assert!(matches!(
                cx.global::<super::AboutWindow>().0,
                SingleWindow::Opening
            ));
        });
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 1);
    }
}
