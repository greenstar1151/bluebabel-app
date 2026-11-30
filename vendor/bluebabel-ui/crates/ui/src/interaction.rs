//! What interactive controls share: pointer state, the state layer, the
//! keyboard focus outline, the disabled treatment and the minimum target.
//!
//! A control built on a gpui-base behaviour element composes these in its
//! `render`:
//!
//! 1. [`focus_handle`] and [`Interaction::track`] give it retained state
//!    keyed by its element id.
//! 2. [`InteractionExt::observe_interaction`] reports hover and press into
//!    that state; the control reads it back with [`Interaction::current`]
//!    to drive its springs.
//! 3. [`state_layer`] tints the container during interaction, and
//!    [`focus_outline`] shows the keyboard focus position.
//! 4. [`debug_assert_named`] checks that it reports an accessible name.
//!
//! A control made of several focusable parts that touch, such as a connected
//! group, paints the outline of the focused part from their common parent;
//! see [`Anchor`].

use std::{cell::Cell, rc::Rc};

use gpui::{
    App, BorderStyle, Bounds, Canvas, Corners, ElementId, Entity, FocusHandle, Hsla, IntoElement,
    MouseButton, Pixels, Rgba, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    px, quad, size, transparent_black,
};

use crate::theme::Theme;

/// Pointer state of one control, retained between frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Interaction {
    /// The pointer is over the control.
    pub(crate) hovered: bool,
    /// The primary button went down on the control and is still held.
    pub(crate) pressed: bool,
}

impl Interaction {
    /// The retained interaction state of the control with this id. The view
    /// being rendered is notified whenever the state changes.
    pub(crate) fn track(id: &ElementId, window: &mut Window, cx: &mut App) -> Entity<Interaction> {
        window.use_keyed_state(channel(id, "interaction"), cx, |_, _| Interaction::default())
    }

    /// The pointer state a control draws: what `state` holds while the
    /// control is `interactive`, and rest otherwise.
    ///
    /// A control that is not interactive has no listeners, so the release of
    /// a press it was holding never reaches it. That press is forgotten
    /// here; kept, it would show again, with no button held, as soon as the
    /// control became interactive. Hover needs no such care: GPUI works it
    /// out again from the pointer position.
    pub(crate) fn current(state: &Entity<Interaction>, interactive: bool, cx: &mut App) -> Self {
        if !interactive && state.read(cx).pressed {
            // No notification: the render in progress already draws rest.
            state.update(cx, |interaction, _| interaction.pressed = false);
        }
        let drawn = if interactive { *state.read(cx) } else { Interaction::default() };
        #[cfg(test)]
        crate::testing::record_interaction(state.entity_id(), drawn);
        drawn
    }
}

/// Fails a debug build when a control is rendered without an accessible
/// name.
///
/// The text of a control is painted and carries no accessibility node, so a
/// control that reports no name is announced by its role alone. That is a
/// mistake in the calling code which nothing on screen reveals; a debug
/// build therefore stops at it, and a release build renders the control as
/// it is.
pub(crate) fn debug_assert_named(control: &str, id: &ElementId, name: Option<&SharedString>) {
    debug_assert!(
        name.is_some_and(|name| !name.trim().is_empty()),
        "{control} {id:?} has no accessible name: give it a label or an accessibility_label",
    );
}

/// A key for one piece of retained state or one animated value of the
/// control with this id.
pub(crate) fn channel(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), name.into())
}

/// The focus handle of the control with this id, created on first render and
/// kept for as long as the control keeps rendering.
pub(crate) fn focus_handle(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window.use_keyed_state(channel(id, "focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone()
}

/// Whether the control owning `handle` should show the focus outline: it has
/// focus and the keyboard was used last. Focus that follows a click shows no
/// outline, because the pointer already says where the user is.
///
/// GPUI does not say how focus arrived, only which kind of input came last.
/// Focus that the application moves after pointer input therefore shows no
/// outline until the next key press.
pub(crate) fn focus_visible(handle: &FocusHandle, window: &Window) -> bool {
    handle.is_focused(window) && window.last_input_was_keyboard()
}

/// The bounds of a control, recorded while it is laid out so that an element
/// painted later in the same frame can draw around it.
///
/// A control that sits among siblings which are painted after it cannot draw
/// its own focus outline: those siblings would cover it. It adds
/// [`Anchor::probe`] instead, and the parent of all the siblings adds the
/// outline as its last child with [`FocusOutline::around`]. The same pair
/// serves a control whose focused part is painted rather than laid out, such
/// as a slider handle: it reports the part with [`Anchor::record`].
#[derive(Clone, Default)]
pub(crate) struct Anchor(Rc<Cell<Option<Bounds<Pixels>>>>);

impl Anchor {
    /// Records `bounds` as the control's. A control that paints its parts
    /// itself calls this while it is laid out, with the part the outline
    /// belongs to.
    pub(crate) fn record(&self, bounds: Bounds<Pixels>) {
        self.0.set(Some(bounds));
    }

    /// An element that records the bounds of the `relative` element it is
    /// added to. It takes no space and paints nothing.
    pub(crate) fn probe(&self) -> impl IntoElement + use<> {
        let bounds = self.0.clone();
        canvas(move |control, _, _| bounds.set(Some(control)), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full()
    }
}

/// The keyboard focus outline of a control. See [`focus_outline`].
pub(crate) struct FocusOutline {
    width: Option<Pixels>,
    height: Pixels,
    corners: Option<Corners<Pixels>>,
    anchor: Option<Anchor>,
    thickness: Pixels,
    offset: Pixels,
    color: Hsla,
    halo: Option<Hsla>,
}

/// The keyboard focus outline for a control's container, to be added as the
/// last child of a `relative` control.
///
/// `height` is the container's height at rest. `width` is its width when it
/// is narrower than the control, as a round icon container inside a wider
/// pointer target is; `None` means the container spans the control. The
/// container is assumed to be centred in the control.
///
/// The outline is painted outside the container without taking part in
/// layout, so showing it moves nothing. It is fully rounded unless
/// [`FocusOutline::corners`] gives the container's own radii. It appears
/// without animation: a focus indicator that fades in is briefly missing when
/// it is needed.
pub(crate) fn focus_outline(width: Option<Pixels>, height: Pixels, cx: &App) -> FocusOutline {
    let theme = Theme::get(cx);
    let controls = &theme.tokens.controls;
    FocusOutline {
        width,
        height,
        corners: None,
        anchor: None,
        thickness: px(controls.focus_outline_width),
        offset: px(controls.focus_outline_offset),
        color: theme.palette().on_surface,
        halo: None,
    }
}

impl FocusOutline {
    /// Follows a container that is not fully rounded. The outline keeps the
    /// same centre of curvature as each corner, so the gap between container
    /// and outline has one width all the way round.
    pub(crate) fn corners(mut self, corners: Corners<Pixels>) -> Self {
        self.corners = Some(corners);
        self
    }

    /// Draws around the control that carries `anchor`'s probe instead of
    /// around the element the outline is added to. The outline must come
    /// after that control in paint order, in the same frame.
    pub(crate) fn around(mut self, anchor: &Anchor) -> Self {
        self.anchor = Some(anchor.clone());
        self
    }

    /// Lines the inside of the outline with `color`.
    ///
    /// An outline drawn over other controls can cross a fill of its own
    /// colour, where it would vanish: the outline of a segment crosses the
    /// selected segment beside it. The lining is the content colour of that
    /// fill, so the outline keeps an edge there, and it is close in tone to
    /// the surfaces, so it does not show elsewhere. It lies in the gap
    /// between container and outline and takes no extra room.
    pub(crate) fn halo(mut self, color: Hsla) -> Self {
        self.halo = Some(color);
        self
    }

    /// Where the outer edge of a ring `outset` away from the container is,
    /// and its radii, for a control that occupies `control`.
    fn ring(&self, control: Bounds<Pixels>, outset: Pixels) -> (Bounds<Pixels>, Corners<Pixels>) {
        let container = size(self.width.unwrap_or(control.size.width), self.height);
        let bounds = Bounds::centered_at(control.center(), container).dilate(outset);
        let corners = match &self.corners {
            Some(corners) => corners.map(|radius| *radius + outset),
            None => Corners::all(bounds.size.height / 2.),
        };
        (bounds, corners.clamp_radii_for_quad_size(bounds.size))
    }

    /// Where the outline is painted and with which radii, for a control that
    /// occupies `control`.
    fn geometry(&self, control: Bounds<Pixels>) -> (Bounds<Pixels>, Corners<Pixels>) {
        self.ring(control, self.offset + self.thickness)
    }

    /// Where the lining is painted: the band of the outline's own thickness
    /// directly inside it.
    fn halo_geometry(&self, control: Bounds<Pixels>) -> (Bounds<Pixels>, Corners<Pixels>) {
        self.ring(control, self.offset)
    }
}

impl IntoElement for FocusOutline {
    type Element = Canvas<()>;

    fn into_element(self) -> Self::Element {
        canvas(
            |_, _, _| (),
            move |own, _, window, _| {
                let control = match &self.anchor {
                    Some(anchor) => anchor.0.get(),
                    None => Some(own),
                };
                if let Some(control) = control {
                    if let Some(halo) = self.halo {
                        let (bounds, corners) = self.halo_geometry(control);
                        window.paint_quad(quad(
                            bounds,
                            corners,
                            transparent_black(),
                            self.thickness.min(self.offset),
                            halo,
                            BorderStyle::Solid,
                        ));
                    }
                    let (bounds, corners) = self.geometry(control);
                    #[cfg(test)]
                    crate::testing::record_outline(bounds);
                    window.paint_quad(quad(
                        bounds,
                        corners,
                        transparent_black(),
                        self.thickness,
                        self.color,
                        BorderStyle::Solid,
                    ));
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// The colour of `container` under a layer of `content` at `opacity`.
///
/// Hover and press are shown this way on every control: the layer is the
/// control's own content colour, so an inverse fill lightens, a quiet fill
/// darkens and a transparent container gains a faint tint, with one pair of
/// opacities for all three.
pub(crate) fn state_layer(container: Hsla, content: Hsla, opacity: f32) -> Hsla {
    let (base, layer) = (Rgba::from(container), Rgba::from(content));
    let layer_alpha = (layer.a * opacity).clamp(0.0, 1.0);
    let alpha = layer_alpha + base.a * (1.0 - layer_alpha);
    if alpha <= 0.0 {
        return container;
    }
    let over = |layer: f32, base_channel: f32| {
        (layer * layer_alpha + base_channel * base.a * (1.0 - layer_alpha)) / alpha
    };
    Rgba { r: over(layer.r, base.r), g: over(layer.g, base.g), b: over(layer.b, base.b), a: alpha }
        .into()
}

/// The state-layer opacity for a control whose hover and press progress are
/// `hover` and `press`, each in `0..=1`. Press builds on hover rather than
/// adding to it, so a pressed control has the same tint whether or not the
/// pointer is still over it.
pub(crate) fn state_layer_opacity(hover: f32, press: f32, cx: &App) -> f32 {
    let states = &Theme::get(cx).tokens.states;
    let hovered = states.hover_layer * hover;
    hovered + (states.pressed_layer - hovered) * press
}

/// Styling and listeners shared by the root element of every control.
pub(crate) trait InteractionExt: Sized {
    /// Gives the control at least the minimum pointer target in both axes.
    /// A control whose container is smaller centres it inside this area.
    fn min_target(self, cx: &App) -> Self;

    /// Dims the whole control when `disabled`.
    fn disabled_appearance(self, disabled: bool, cx: &App) -> Self;

    /// Reports hover and press into `state`. Leave it off a disabled control,
    /// which must not react to the pointer.
    fn observe_interaction(self, state: &Entity<Interaction>) -> Self;
}

impl<E: Styled + StatefulInteractiveElement> InteractionExt for E {
    fn min_target(self, cx: &App) -> Self {
        let target = px(Theme::get(cx).tokens.controls.min_target);
        self.min_w(target).min_h(target)
    }

    fn disabled_appearance(self, disabled: bool, cx: &App) -> Self {
        if disabled { self.opacity(Theme::get(cx).tokens.states.disabled_opacity) } else { self }
    }

    fn observe_interaction(self, state: &Entity<Interaction>) -> Self {
        let set = |state: &Entity<Interaction>, change: fn(&mut Interaction, bool)| {
            let state = state.clone();
            move |value: bool, cx: &mut App| {
                state.update(cx, |interaction, cx| {
                    let before = *interaction;
                    change(interaction, value);
                    if *interaction != before {
                        cx.notify();
                    }
                })
            }
        };
        let hover = set(state, |interaction, hovered| interaction.hovered = hovered);
        let press = set(state, |interaction, pressed| interaction.pressed = pressed);
        let (release, release_outside) = (press.clone(), press.clone());
        self.on_hover(move |hovered, _, cx| hover(*hovered, cx))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| press(true, cx))
            .on_mouse_up(MouseButton::Left, move |_, _, cx| release(false, cx))
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| release_outside(false, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Appearance, color};
    use bluebabel_ui_tokens::Tokens;
    use gpui::{TestAppContext, hsla, point};

    fn close(a: Hsla, b: Hsla) -> bool {
        let (a, b) = (Rgba::from(a), Rgba::from(b));
        [(a.r, b.r), (a.g, b.g), (a.b, b.b), (a.a, b.a)]
            .iter()
            .all(|(a, b)| (a - b).abs() < 1.5 / 255.0)
    }

    #[test]
    fn state_layer_tints_an_opaque_container_towards_its_content() {
        let (fill, on_fill) = (color(0x202020), color(0xffffff));
        assert!(close(state_layer(fill, on_fill, 0.0), fill));
        assert!(close(state_layer(fill, on_fill, 1.0), on_fill));
        // 0x20 + (0xff - 0x20) * 0.08 = 0x32
        assert!(close(state_layer(fill, on_fill, 0.08), color(0x323232)));
        assert_eq!(state_layer(fill, on_fill, 0.08).a, 1.0);
    }

    #[test]
    fn state_layer_on_a_transparent_container_is_the_content_at_that_opacity() {
        let clear = hsla(0.0, 0.0, 0.0, 0.0);
        let content = color(0x202020);
        let layered = Rgba::from(state_layer(clear, content, 0.08));
        assert!((layered.a - 0.08).abs() < 1e-3);
        assert!((layered.r - 0x20 as f32 / 255.0).abs() < 1.5 / 255.0);
        assert_eq!(state_layer(clear, content, 0.0), clear);
    }

    #[test]
    fn state_layer_never_leaves_the_range_between_container_and_content() {
        let (fill, on_fill) = (color(0x353535), color(0xeeeeee));
        assert!(close(state_layer(fill, on_fill, -0.5), fill));
        assert!(close(state_layer(fill, on_fill, 1.5), on_fill));
    }

    #[gpui::test]
    fn pressing_replaces_the_hover_tint_instead_of_adding_to_it(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::init(Appearance::Light, cx);
            let states = Tokens::DEFAULT.states;
            assert_eq!(state_layer_opacity(0.0, 0.0, cx), 0.0);
            assert_eq!(state_layer_opacity(1.0, 0.0, cx), states.hover_layer);
            assert_eq!(state_layer_opacity(1.0, 1.0, cx), states.pressed_layer);
            assert_eq!(state_layer_opacity(0.0, 1.0, cx), states.pressed_layer);
            let halfway = state_layer_opacity(1.0, 0.5, cx);
            assert!(states.hover_layer < halfway && halfway < states.pressed_layer);
        });
    }

    fn outline(width: Option<f32>, height: f32) -> FocusOutline {
        FocusOutline {
            width: width.map(px),
            height: px(height),
            corners: None,
            anchor: None,
            thickness: px(2.),
            offset: px(4.),
            color: color(0x202020),
            halo: None,
        }
    }

    #[test]
    fn the_lining_fills_the_band_directly_inside_the_outline() {
        let outline = outline(None, 44.).halo(color(0xffffff));
        let control = control(90., 44.);
        let (ring, ring_corners) = outline.geometry(control);
        let (lining, lining_corners) = outline.halo_geometry(control);
        // The lining's outer edge is the outline's inner edge, all round.
        assert_eq!(lining, ring.dilate(px(-2.)));
        assert_eq!(lining_corners.top_left, ring_corners.top_left - px(2.));
        // It stays outside the container.
        assert_eq!(lining.dilate(px(-2.)).size, size(px(94.), px(48.)));
    }

    #[gpui::test]
    fn a_control_that_is_not_interactive_draws_rest_and_forgets_its_press(cx: &mut TestAppContext) {
        use gpui::AppContext as _;
        cx.update(|cx| {
            let held = Interaction { hovered: true, pressed: true };
            let state = cx.new(|_| held);
            assert_eq!(Interaction::current(&state, true, cx), held);
            assert_eq!(*state.read(cx), held);

            assert_eq!(Interaction::current(&state, false, cx), Interaction::default());
            // Hover is GPUI's to correct; only the press is dropped.
            assert_eq!(*state.read(cx), Interaction { hovered: true, pressed: false });
            assert_eq!(
                Interaction::current(&state, true, cx),
                Interaction { hovered: true, pressed: false }
            );
        });
    }

    #[test]
    fn a_name_of_blank_text_is_no_name() {
        let id = ElementId::from("save");
        debug_assert_named("Button", &id, Some(&"Save".into()));
        for name in [None, Some(SharedString::from("")), Some(SharedString::from("  "))] {
            let failed = std::panic::catch_unwind(|| {
                debug_assert_named("Button", &ElementId::from("save"), name.as_ref())
            })
            .is_err();
            assert_eq!(failed, cfg!(debug_assertions), "{name:?}");
        }
    }

    fn control(width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(100.), px(50.)), size(px(width), px(height)))
    }

    #[test]
    fn focus_outline_surrounds_the_container_centred_in_the_control() {
        // A 32 px container in a 44 px target: the outline reaches the
        // target's top and bottom and passes its sides by offset and width.
        let (bounds, corners) = outline(None, 32.).geometry(control(120., 44.));
        assert_eq!(bounds, Bounds::new(point(px(94.), px(50.)), size(px(132.), px(44.))));
        assert_eq!(corners, Corners::all(px(22.)));

        // A round icon container narrower than the control keeps a round
        // outline around itself, not around the control.
        let (bounds, corners) = outline(Some(32.), 32.).geometry(control(120., 44.));
        assert_eq!(bounds.size, size(px(44.), px(44.)));
        assert_eq!(bounds.center(), control(120., 44.).center());
        assert_eq!(corners, Corners::all(px(22.)));
    }

    #[test]
    fn focus_outline_is_concentric_with_each_corner_it_follows() {
        let container = Corners {
            top_left: px(8.),
            bottom_left: px(8.),
            top_right: px(22.),
            bottom_right: px(22.),
        };
        let (bounds, corners) = outline(None, 44.).corners(container).geometry(control(90., 44.));
        assert_eq!(bounds.size, size(px(102.), px(56.)));
        // Each radius grows by the distance between container and outline.
        assert_eq!(corners.top_left, px(14.));
        assert_eq!(corners.bottom_left, px(14.));
        assert_eq!(corners.top_right, px(28.));
        assert_eq!(corners.bottom_right, px(28.));
    }

    #[test]
    fn channels_of_one_control_are_distinct_and_stable() {
        let id = ElementId::from("save");
        assert_eq!(channel(&id, "focus"), channel(&id, "focus"));
        assert_ne!(channel(&id, "focus"), channel(&id, "interaction"));
        assert_ne!(channel(&id, "focus"), channel(&ElementId::from("cancel"), "focus"));
    }
}
