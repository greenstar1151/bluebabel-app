//! Decorations for a window that the desktop leaves bare.
//!
//! A desktop normally draws a window's title bar, border and shadow. A Wayland
//! compositor may leave them to the app, as GNOME's does, and the window then has no
//! handle to move, resize or close it with the pointer. [`frame`] draws the missing
//! parts around the content of such a window, and adds nothing to a window the
//! desktop decorates.

use bluebabel_ui::{ActiveTheme as _, Radius, Tooltip, mix};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::icons::Icon;

/// The transparent margin around a framed window, where its shadow is painted.
const SHADOW_SIZE: Pixels = px(20.);
const BORDER_WIDTH: Pixels = px(1.);
/// How far outside the border a press still resizes the window.
const RESIZE_REACH_OUTSIDE: Pixels = px(8.);
/// How far inside the border a press resizes the window instead of reaching the content.
const RESIZE_REACH_INSIDE: Pixels = px(4.);
/// How far from a corner along an edge a press resizes in both directions.
const RESIZE_CORNER_REACH: Pixels = px(16.);
/// The height of the strip at the top of a framed window that moves it and holds its
/// buttons. The strip lies over the content, which starts below it.
const TITLE_BAR_HEIGHT: Pixels = px(36.);
const BUTTON_SIZE: Pixels = px(24.);
/// The space between the window buttons and the side of the title bar. It equals the
/// space above them, so a button sits evenly in the window's corner.
const BUTTON_MARGIN: Pixels = px(6.);

/// Whether the window draws its own title bar over the top of its content.
pub(crate) fn draws_title_bar(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// Redraws the view when something the frame depends on changes: whether the desktop
/// decorates the window, whether the window is the active one, and where the desktop
/// places window buttons.
pub(crate) fn observe<T: 'static>(window: &mut Window, cx: &mut Context<T>) {
    cx.observe_window_appearance(window, |_, _, cx| cx.notify())
        .detach();
    cx.observe_window_activation(window, |_, _, cx| cx.notify())
        .detach();
    cx.observe_button_layout_changed(window, |_, _, cx| cx.notify())
        .detach();
}

/// The window's background with `content` on it, inside a title bar, border, shadow
/// and resize handles when the desktop draws none of them.
pub(crate) fn frame(content: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
    let decorations = window.window_decorations();
    render_frame(content.into_any_element(), decorations, window, cx)
}

fn render_frame(
    content: AnyElement,
    decorations: Decorations,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = *cx.theme();
    let palette = theme.palette();
    // Both arms keep this id. An id is part of the path that keys the retained state
    // of every element below it, so a change of decorations keeps that state.
    let backdrop = div().id("window-frame").size_full();
    let Decorations::Client { tiling } = decorations else {
        return backdrop
            .bg(palette.background)
            .child(content)
            .into_any_element();
    };

    reserve_shadow_margin(window, tiling);
    let radii = corner_radii(theme.radius(Radius::Small), tiling);
    // Lets the compositor treat what lies outside the rounded corners as empty.
    window.set_client_corner_radii(radii);
    let margin = shadow_margin(tiling);
    let visible = visible_bounds(window.viewport_size(), tiling);
    let active = window.is_window_active();
    let title_bar = render_title_bar(active, window, cx);
    let resize_handles = window
        .is_resizable()
        .then(|| render_resize_handles(visible, tiling));

    backdrop
        .pt(margin.top)
        .pr(margin.right)
        .pb(margin.bottom)
        .pl(margin.left)
        .child(
            div()
                .size_full()
                .overflow_hidden()
                .bg(palette.background)
                .border_color(palette.outline.opacity(0.6))
                .rounded_tl(radii.top_left)
                .rounded_tr(radii.top_right)
                .rounded_bl(radii.bottom_left)
                .rounded_br(radii.bottom_right)
                .when(!tiling.top, |this| this.border_t(BORDER_WIDTH))
                .when(!tiling.right, |this| this.border_r(BORDER_WIDTH))
                .when(!tiling.bottom, |this| this.border_b(BORDER_WIDTH))
                .when(!tiling.left, |this| this.border_l(BORDER_WIDTH))
                .when(!tiling.is_tiled(), |this| this.shadow(shadow(active)))
                .child(content)
                .child(title_bar),
        )
        .children(resize_handles)
        .into_any_element()
}

/// Tells the platform how much of the window is shadow margin. The platform counts the
/// margin as part of the window's size, so the first time the window also grows by it:
/// what the user sees keeps the size the window was opened with.
fn reserve_shadow_margin(window: &mut Window, tiling: Tiling) {
    let reserved = window.client_inset() == Some(SHADOW_SIZE);
    // The margin stays reserved while the window is tiled or maximized, although none
    // is drawn then: the platform leaves it out on tiled sides by itself.
    window.set_client_inset(SHADOW_SIZE);
    if !reserved {
        let margin = shadow_margin(tiling);
        let viewport = window.viewport_size();
        window.resize(size(
            viewport.width + margin.left + margin.right,
            viewport.height + margin.top + margin.bottom,
        ));
    }
}

/// The shadow margin on each side. A side tiled against a screen edge or another
/// window has none.
fn shadow_margin(tiling: Tiling) -> Edges<Pixels> {
    let side = |tiled: bool| if tiled { px(0.) } else { SHADOW_SIZE };
    Edges {
        top: side(tiling.top),
        right: side(tiling.right),
        bottom: side(tiling.bottom),
        left: side(tiling.left),
    }
}

/// The part of the window inside its shadow margin, in window coordinates.
fn visible_bounds(viewport: Size<Pixels>, tiling: Tiling) -> Bounds<Pixels> {
    let margin = shadow_margin(tiling);
    Bounds::from_corners(
        point(margin.left, margin.top),
        point(
            viewport.width - margin.right,
            viewport.height - margin.bottom,
        ),
    )
}

/// The radius of each corner: `radius`, or none where the corner meets a tiled side.
fn corner_radii(radius: Pixels, tiling: Tiling) -> Corners<Pixels> {
    let corner = |tiled: bool| if tiled { px(0.) } else { radius };
    Corners {
        top_left: corner(tiling.top || tiling.left),
        top_right: corner(tiling.top || tiling.right),
        bottom_right: corner(tiling.bottom || tiling.right),
        bottom_left: corner(tiling.bottom || tiling.left),
    }
}

/// The shadow under a floating window, lighter when the window is not the active one.
///
/// Nothing is painted outside the window's surface, so a shadow that has not faded out
/// within [`SHADOW_SIZE`] ends in a visible straight edge. A blur of half the margin
/// fades out in time; a wider one does not.
fn shadow(active: bool) -> Vec<BoxShadow> {
    let strength = if active { 1. } else { 0.6 };
    let layer = |blur: f32, drop: f32, alpha: f32| BoxShadow {
        color: hsla(0., 0., 0., alpha * strength),
        offset: point(px(0.), px(drop)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    };
    vec![layer(10., 2., 0.26), layer(4., 1., 0.2)]
}

/// Where a press resizes the window, and from which edge. A later area lies over an
/// earlier one, so the corners take precedence over the edges they sit on.
fn resize_areas(visible: Bounds<Pixels>, tiling: Tiling) -> Vec<(ResizeEdge, Bounds<Pixels>)> {
    let (outside, inside, corner) = (
        RESIZE_REACH_OUTSIDE,
        RESIZE_REACH_INSIDE,
        RESIZE_CORNER_REACH,
    );
    let area =
        |left, top, right, bottom| Bounds::from_corners(point(left, top), point(right, bottom));
    let (left, top, right, bottom) = (
        visible.left(),
        visible.top(),
        visible.right(),
        visible.bottom(),
    );
    // The band along each edge, reaching past both of its ends.
    let top_band = |from, to| area(from, top - outside, to, top + inside);
    let bottom_band = |from, to| area(from, bottom - inside, to, bottom + outside);
    let left_band = |from, to| area(left - outside, from, left + inside, to);
    let right_band = |from, to| area(right - inside, from, right + outside, to);
    let (far_left, far_right) = (left - outside, right + outside);
    let (far_top, far_bottom) = (top - outside, bottom + outside);

    let mut areas = Vec::new();
    if !tiling.top {
        areas.push((ResizeEdge::Top, top_band(far_left, far_right)));
    }
    if !tiling.bottom {
        areas.push((ResizeEdge::Bottom, bottom_band(far_left, far_right)));
    }
    if !tiling.left {
        areas.push((ResizeEdge::Left, left_band(far_top, far_bottom)));
    }
    if !tiling.right {
        areas.push((ResizeEdge::Right, right_band(far_top, far_bottom)));
    }
    if !tiling.top && !tiling.left {
        areas.push((ResizeEdge::TopLeft, top_band(far_left, left + corner)));
        areas.push((ResizeEdge::TopLeft, left_band(far_top, top + corner)));
    }
    if !tiling.top && !tiling.right {
        areas.push((ResizeEdge::TopRight, top_band(right - corner, far_right)));
        areas.push((ResizeEdge::TopRight, right_band(far_top, top + corner)));
    }
    if !tiling.bottom && !tiling.left {
        areas.push((ResizeEdge::BottomLeft, bottom_band(far_left, left + corner)));
        areas.push((
            ResizeEdge::BottomLeft,
            left_band(bottom - corner, far_bottom),
        ));
    }
    if !tiling.bottom && !tiling.right {
        areas.push((
            ResizeEdge::BottomRight,
            bottom_band(right - corner, far_right),
        ));
        areas.push((
            ResizeEdge::BottomRight,
            right_band(bottom - corner, far_bottom),
        ));
    }
    areas
}

/// The resize areas as elements over the whole window. Each shows the cursor of its
/// edge and keeps a press on it from reaching what lies beneath.
fn render_resize_handles(visible: Bounds<Pixels>, tiling: Tiling) -> impl IntoElement {
    let handles = resize_areas(visible, tiling)
        .into_iter()
        .map(|(edge, area)| {
            div()
                .absolute()
                .left(area.left())
                .top(area.top())
                .w(area.size.width)
                .h(area.size.height)
                .cursor(resize_cursor(edge))
                .occlude()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(edge);
                })
        });
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .children(handles)
}

fn resize_cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// Whether a press on the title bar is waiting to become a drag.
#[derive(Default)]
struct TitleBarPress {
    /// The primary button went down on the title bar and is held, and the pointer has
    /// not moved since. The first movement hands the window to the desktop to move.
    armed: bool,
}

/// The strip at the top of the window. Dragging it moves the window, a double click
/// maximizes or restores it, and the secondary button opens the desktop's window menu.
fn render_title_bar(active: bool, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    let press = window.use_keyed_state("window-title-bar", cx, |_, _| TitleBarPress::default());
    let controls = window.window_controls();
    let (leading, trailing) = buttons(cx.button_layout(), controls);
    let maximized = window.is_maximized();
    let group = |buttons: Vec<WindowButton>, cx: &App| {
        div().flex().items_center().gap(px(8.)).children(
            buttons
                .into_iter()
                .map(|button| render_button(button, maximized, active, cx)),
        )
    };

    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(TITLE_BAR_HEIGHT)
        .flex()
        .items_center()
        .justify_between()
        .px(BUTTON_MARGIN)
        // The content scrolls under the strip. A press on the strip belongs to the
        // window, while the wheel still scrolls the content.
        .block_mouse_except_scroll()
        .on_mouse_down(
            MouseButton::Left,
            window.listener_for(&press, move |press, event: &MouseDownEvent, window, _| {
                if event.click_count == 2 {
                    press.armed = false;
                    if controls.maximize {
                        window.zoom_window();
                    }
                } else {
                    press.armed = true;
                }
            }),
        )
        .on_mouse_down(MouseButton::Right, move |event, window, _| {
            if controls.window_menu {
                window.show_window_menu(event.position);
            }
        })
        .child(group(leading, cx))
        .child(group(trailing, cx))
        .child(follow_press(press))
}

/// Follows a press on the title bar to its end, wherever in the window the pointer is
/// by then. The first movement or the release can already be outside the strip, where
/// the strip's own listeners hear nothing.
fn follow_press(press: Entity<TitleBarPress>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let released = press.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || !press.read(cx).armed {
                    return;
                }
                press.update(cx, |press, _| press.armed = false);
                // A movement with the button up means its release went unseen, as one
                // outside the window does. The desktop takes the pointer for the move
                // and reports no release of its own.
                if event.pressed_button == Some(MouseButton::Left) {
                    window.start_window_move();
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    released.update(cx, |press, _| press.armed = false);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// The window buttons before and after the title bar's free space, in order.
///
/// `layout` is the desktop's setting, and without one the buttons take the order
/// common on Linux desktops. A button for something the desktop cannot do is left out.
fn buttons(
    layout: Option<WindowButtonLayout>,
    controls: WindowControls,
) -> (Vec<WindowButton>, Vec<WindowButton>) {
    let supported = |button: &WindowButton| match button {
        WindowButton::Minimize => controls.minimize,
        WindowButton::Maximize => controls.maximize,
        WindowButton::Close => true,
    };
    let side = |buttons: &[Option<WindowButton>]| -> Vec<WindowButton> {
        buttons
            .iter()
            .flatten()
            .copied()
            .filter(supported)
            .collect()
    };
    match layout {
        Some(layout) => (side(&layout.left), side(&layout.right)),
        None => (
            Vec::new(),
            side(&[
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
                Some(WindowButton::Close),
            ]),
        ),
    }
}

fn render_button(
    button: WindowButton,
    maximized: bool,
    active: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let palette = cx.theme().palette();
    let (icon, label) = match button {
        WindowButton::Minimize => (Icon::WindowMinimize, "Minimize"),
        WindowButton::Maximize if maximized => (Icon::WindowRestore, "Restore"),
        WindowButton::Maximize => (Icon::WindowMaximize, "Maximize"),
        WindowButton::Close => (Icon::WindowClose, "Close"),
    };
    let ink = if active {
        palette.on_surface
    } else {
        palette.on_surface_muted
    };
    // An opaque fill: the content scrolls under the buttons.
    let fill = |strength: f32| mix(palette.background, palette.on_surface, strength);
    let id = ElementId::from(button.id());
    let control = div()
        .id(id.clone())
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(BUTTON_SIZE)
        .rounded_full()
        .bg(fill(0.08))
        .hover(|style| style.bg(fill(0.14)))
        .active(|style| style.bg(fill(0.2)))
        .child(icon.render(16., ink))
        // A press on a button is not the start of a drag of the title bar.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, _| match button {
            WindowButton::Minimize => window.minimize_window(),
            WindowButton::Maximize => window.zoom_window(),
            WindowButton::Close => window.remove_window(),
        });
    Tooltip::new((id, "tooltip"), label, control)
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        Bounds, Corners, Pixels, ResizeEdge, Tiling, WindowButton, WindowButtonLayout,
        WindowControls, point, px, size,
    };

    use super::{buttons, corner_radii, resize_areas, visible_bounds};

    const FLOATING: Tiling = Tiling {
        top: false,
        left: false,
        right: false,
        bottom: false,
    };

    fn visible() -> Bounds<Pixels> {
        visible_bounds(size(px(540.), px(440.)), FLOATING)
    }

    /// The edge a press at this point resizes from, as the handles resolve it.
    fn edge_at(x: f32, y: f32, tiling: Tiling) -> Option<ResizeEdge> {
        let visible = visible_bounds(size(px(540.), px(440.)), tiling);
        resize_areas(visible, tiling)
            .into_iter()
            .rev()
            .find(|(_, area)| area.contains(&point(px(x), px(y))))
            .map(|(edge, _)| edge)
    }

    #[test]
    fn a_floating_window_keeps_a_shadow_margin_on_every_side() {
        assert_eq!(
            visible(),
            Bounds::from_corners(point(px(20.), px(20.)), point(px(520.), px(420.)))
        );
    }

    #[test]
    fn a_tiled_side_has_no_shadow_margin_and_square_corners() {
        let tiling = Tiling {
            left: true,
            ..FLOATING
        };
        assert_eq!(
            visible_bounds(size(px(540.), px(440.)), tiling),
            Bounds::from_corners(point(px(0.), px(20.)), point(px(520.), px(420.)))
        );
        assert_eq!(
            corner_radii(px(12.), tiling),
            Corners {
                top_left: px(0.),
                top_right: px(12.),
                bottom_right: px(12.),
                bottom_left: px(0.),
            }
        );
        assert_eq!(corner_radii(px(12.), Tiling::tiled()), Corners::default());
    }

    #[test]
    fn a_press_near_the_border_resizes_from_that_edge() {
        // Just outside and just inside the border, away from the corners.
        assert_eq!(edge_at(270., 14., FLOATING), Some(ResizeEdge::Top));
        assert_eq!(edge_at(270., 22., FLOATING), Some(ResizeEdge::Top));
        assert_eq!(edge_at(270., 418., FLOATING), Some(ResizeEdge::Bottom));
        assert_eq!(edge_at(14., 220., FLOATING), Some(ResizeEdge::Left));
        assert_eq!(edge_at(524., 220., FLOATING), Some(ResizeEdge::Right));
    }

    #[test]
    fn a_press_near_a_corner_resizes_in_both_directions() {
        assert_eq!(edge_at(21., 21., FLOATING), Some(ResizeEdge::TopLeft));
        // Along either edge, within reach of the corner.
        assert_eq!(edge_at(34., 21., FLOATING), Some(ResizeEdge::TopLeft));
        assert_eq!(edge_at(21., 34., FLOATING), Some(ResizeEdge::TopLeft));
        assert_eq!(edge_at(518., 34., FLOATING), Some(ResizeEdge::TopRight));
        assert_eq!(edge_at(34., 418., FLOATING), Some(ResizeEdge::BottomLeft));
        assert_eq!(edge_at(506., 418., FLOATING), Some(ResizeEdge::BottomRight));
    }

    #[test]
    fn the_content_and_the_far_shadow_do_not_resize() {
        assert_eq!(edge_at(270., 220., FLOATING), None);
        // Inside the corner's reach along both edges, but past the border band.
        assert_eq!(edge_at(30., 30., FLOATING), None);
        assert_eq!(edge_at(270., 6., FLOATING), None);
    }

    #[test]
    fn a_tiled_side_does_not_resize() {
        let tiling = Tiling {
            left: true,
            ..FLOATING
        };
        assert_eq!(edge_at(1., 220., tiling), None);
        // The corner on a tiled side resizes from the free edge only.
        assert_eq!(edge_at(1., 21., tiling), Some(ResizeEdge::Top));
        assert_eq!(edge_at(270., 300., Tiling::tiled()), None);
        assert!(resize_areas(visible(), Tiling::tiled()).is_empty());
    }

    fn all_controls() -> WindowControls {
        WindowControls {
            fullscreen: true,
            maximize: true,
            minimize: true,
            window_menu: true,
        }
    }

    #[test]
    fn buttons_follow_the_desktop_layout() {
        let layout = WindowButtonLayout {
            left: [Some(WindowButton::Close), None, None],
            right: [
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
                None,
            ],
        };
        assert_eq!(
            buttons(Some(layout), all_controls()),
            (
                vec![WindowButton::Close],
                vec![WindowButton::Minimize, WindowButton::Maximize]
            )
        );
    }

    #[test]
    fn buttons_without_a_desktop_layout_sit_at_the_end() {
        assert_eq!(
            buttons(None, all_controls()),
            (
                Vec::new(),
                vec![
                    WindowButton::Minimize,
                    WindowButton::Maximize,
                    WindowButton::Close
                ]
            )
        );
    }

    #[test]
    fn a_button_the_desktop_cannot_honor_is_left_out() {
        let controls = WindowControls {
            maximize: false,
            minimize: false,
            ..all_controls()
        };
        assert_eq!(
            buttons(None, controls),
            (Vec::new(), vec![WindowButton::Close])
        );
    }
}

#[cfg(all(bluetooth, test))]
mod render_tests {
    use gpui_kit::{
        AppContext as _, Bounds, Context, Decorations, InteractiveElement as _, IntoElement,
        Modifiers, MouseButton, Render, Styled as _, TestAppContext, Tiling, VisualTestContext,
        Window, WindowBounds, WindowOptions, div, point, px, size,
    };

    use super::{
        BORDER_WIDTH, BUTTON_MARGIN, BUTTON_SIZE, SHADOW_SIZE, TITLE_BAR_HEIGHT, render_frame,
    };

    /// A window the desktop left bare, whatever the test platform reports.
    struct Bare;

    impl Render for Bare {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let decorations = Decorations::Client {
                tiling: Tiling::default(),
            };
            let content = div().id("content").size_full().into_any_element();
            render_frame(content, decorations, window, cx)
        }
    }

    #[gpui_kit::test]
    fn the_close_button_of_a_bare_window_closes_it(cx: &mut TestAppContext) {
        let (handle, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            bluebabel_ui::init(cx.window_appearance(), cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Bare)).unwrap()
        });
        cx.run_until_parked();
        let viewport = cx
            .update_window(handle, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.viewport_size()
            })
            .unwrap();

        // Without a desktop setting the close button is the last one, at the end of the
        // title bar inside the border.
        let close = point(
            viewport.width - SHADOW_SIZE - BORDER_WIDTH - BUTTON_MARGIN - BUTTON_SIZE / 2.,
            SHADOW_SIZE + BORDER_WIDTH + TITLE_BAR_HEIGHT / 2.,
        );
        let mut visual = VisualTestContext::from_window(handle, cx);
        visual.simulate_click(close, Modifiers::default());
        visual.run_until_parked();
        assert!(cx.windows().is_empty());
    }

    #[gpui_kit::test]
    fn a_press_released_outside_the_title_bar_does_not_move_the_window_later(
        cx: &mut TestAppContext,
    ) {
        let (handle, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            bluebabel_ui::init(cx.window_appearance(), cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Bare)).unwrap()
        });
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();

        let on_title_bar = point(px(100.), SHADOW_SIZE + BORDER_WIDTH + TITLE_BAR_HEIGHT / 2.);
        let on_content = point(px(100.), SHADOW_SIZE + TITLE_BAR_HEIGHT + px(60.));
        let mut visual = VisualTestContext::from_window(handle, cx);
        visual.simulate_mouse_down(on_title_bar, MouseButton::Left, Modifiers::default());
        visual.simulate_mouse_up(on_content, MouseButton::Left, Modifiers::default());
        // The test platform cannot move a window and panics when asked to, so reaching
        // the end shows that the pointer crossing the title bar asked for no move.
        visual.simulate_mouse_move(on_title_bar, None, Modifiers::default());
        visual.run_until_parked();
        assert_eq!(cx.windows().len(), 1);
    }

    #[gpui_kit::test]
    fn a_bare_window_grows_once_by_its_shadow_margin(cx: &mut TestAppContext) {
        let opened = size(px(500.), px(400.));
        let (handle, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            bluebabel_ui::init(cx.window_appearance(), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    opened,
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Bare)).unwrap()
        });
        cx.run_until_parked();
        let draw = |cx: &mut TestAppContext| {
            cx.update_window(handle, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.window_bounds().get_bounds().size
            })
            .unwrap()
        };
        let grown = size(
            opened.width + SHADOW_SIZE * 2.,
            opened.height + SHADOW_SIZE * 2.,
        );
        assert_eq!(draw(cx), grown);
        assert_eq!(draw(cx), grown);
    }
}
