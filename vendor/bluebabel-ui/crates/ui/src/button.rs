//! The push button.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, Hsla, IntoElement, ParentElement as _,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, relative, transparent_black,
};

use crate::{
    interaction::{self, Interaction, InteractionExt as _},
    motion::{self, Speed},
    text::{Text, TextWeight},
    theme::{ControlSize, Theme},
};

/// How much emphasis a button has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ButtonVariant {
    /// The inverse of the surface: the primary action of a group. Use one
    /// per group, or none.
    Filled,
    /// A quiet fill: an ordinary action.
    #[default]
    Tonal,
    /// No container until it is hovered or pressed: a secondary action next
    /// to a filled or tonal one, or an action repeated in every row.
    ///
    /// The label keeps the padding of the invisible container, so it starts
    /// that far inside the button's edge and does not line up with text
    /// placed flush with that edge.
    Text,
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A push button.
///
/// ```ignore
/// Button::new("connect")
///     .label("Connect")
///     .variant(ButtonVariant::Filled)
///     .on_click(cx.listener(|this, _, _, cx| this.connect(cx)))
/// ```
///
/// # Behaviour
///
/// Focus, keyboard activation and the accessibility role come from
/// gpui-base's `Button`: the button is a tab stop, Enter and Space activate
/// it, and a click, either key or an assistive-technology action all reach
/// [`on_click`](Self::on_click). A disabled button ignores all of them,
/// leaves the tab order and is reported as disabled.
///
/// # Accessible name
///
/// The label is painted and has no accessibility node of its own, so the
/// button reports it as its name. A button with only an icon has no name
/// until [`accessibility_label`](Self::accessibility_label) gives it one.
///
/// # Panics
///
/// In a debug build, rendering a button that has neither a label nor an
/// accessibility label panics. Such a button is announced as "button" and
/// nothing else, which no test of its appearance reveals.
///
/// # Appearance
///
/// The container is fully rounded. Hover and press tint it with a layer of
/// its content colour. While the pointer holds it down, the container shrinks
/// and its corners tighten; the label and icon keep their size and position,
/// and the button's layout box does not change, so nothing around it moves.
/// Keyboard focus draws an outline outside the container without taking
/// space; see the [crate documentation](crate#focus-outline) for the room it
/// needs. Under reduced motion every change is immediate.
///
/// A button is as wide as its content, at least as wide as the minimum
/// pointer target, and does not shrink in a row. With
/// [`full_width`](Self::full_width) it fills its container instead, and a
/// label wider than the button ends with an ellipsis.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: Option<SharedString>,
    icon: Option<AnyElement>,
    variant: ButtonVariant,
    size: ControlSize,
    full_width: bool,
    disabled: bool,
    expanded: Option<bool>,
    accessibility_label: Option<SharedString>,
    accessibility_description: Option<SharedString>,
    focus_handle: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
}

impl Button {
    /// A tonal, regular-size button with no content.
    ///
    /// The id keys the button's focus and animation state. It must be unique
    /// among the elements rendered within the same parent id and stable
    /// between frames; a changed id resets focus and restarts motion.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Button {
            id: id.into(),
            label: None,
            icon: None,
            variant: ButtonVariant::default(),
            size: ControlSize::default(),
            full_width: false,
            disabled: false,
            expanded: None,
            accessibility_label: None,
            accessibility_description: None,
            focus_handle: None,
            on_click: None,
        }
    }

    /// Sets the visible label, which is also the accessible name.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets an element shown before the label, or alone.
    ///
    /// The element is centred in a square of the size's icon dimension and
    /// inherits the button's content colour as its text colour. It should
    /// not be interactive or carry an accessibility role: the button is one
    /// control.
    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }

    /// Sets the emphasis. The default is [`ButtonVariant::Tonal`].
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Sets the density. The default is [`ControlSize::Regular`].
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Makes the button fill the width of its container.
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Sets whether the button ignores input. A disabled button is dimmed,
    /// shows no hover, press or focus feedback and is skipped by Tab.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Reports whether the content this button opens is expanded.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// Sets the name reported to assistive technology, replacing the label.
    ///
    /// Required for a button without a label. For a labelled button, set it
    /// only when the visible label is not enough out of context, and keep
    /// the visible words in it so that voice control still matches.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Supplies additional context to assistive technology, such as the button’s tooltip.
    pub fn accessibility_description(mut self, description: impl Into<SharedString>) -> Self {
        self.accessibility_description = Some(description.into());
        self
    }

    /// Uses a caller-owned focus handle, so that the application can move
    /// focus to the button or ask whether it has focus. Without one the
    /// button keeps its own handle, keyed by its id.
    ///
    /// The focus outline shows while the keyboard was the last input.
    /// Focus moved through the handle after a click therefore shows no
    /// outline until a key is pressed.
    pub fn track_focus(mut self, focus_handle: &FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle.clone());
        self
    }

    /// Sets the handler for activation by pointer, Enter, Space or an
    /// assistive-technology action. It is not called while the button is
    /// disabled.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// The container and content colours of a variant at rest.
fn variant_colors(variant: ButtonVariant, palette: &crate::Palette) -> (Hsla, Hsla) {
    match variant {
        ButtonVariant::Filled => (palette.accent, palette.on_accent),
        ButtonVariant::Tonal => (palette.accent_surface, palette.on_accent_surface),
        ButtonVariant::Text => (transparent_black(), palette.on_surface),
    }
}

/// The corner radius of a container `height` tall at `press` progress in
/// `0..=1`: fully rounded at rest, the small shape step when held. A
/// container shorter than twice the small step stays fully rounded.
fn container_radius(height: f32, small: f32, press: f32) -> f32 {
    let full = height / 2.0;
    motion::lerp(full, small.min(full), press.clamp(0.0, 1.0))
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let controls = theme.tokens.controls;
        let metrics = match self.size {
            ControlSize::Regular => controls.regular,
            ControlSize::Compact => controls.compact,
        };
        let disabled = self.disabled;
        let (container, content) = variant_colors(self.variant, &theme.control_palette(disabled));
        let id = self.id;

        let focus_handle =
            self.focus_handle.unwrap_or_else(|| interaction::focus_handle(&id, window, cx));
        let state = Interaction::track(&id, window, cx);
        let Interaction { hovered, pressed } = Interaction::current(&state, !disabled, cx);

        // Scale may pass its target, which only makes the release livelier.
        // Radius and colour have hard bounds and are sampled clamped.
        let channel = |name: &'static str| (id.clone(), name);
        let scale_progress = motion::animate(
            channel("scale"),
            pressed,
            motion::spatial(Speed::Fast, cx),
            window,
            cx,
        );
        let shape_progress = motion::animate_fraction(
            channel("shape"),
            pressed,
            motion::shape(Speed::Fast, cx),
            window,
            cx,
        );
        let effects = motion::effects(Speed::Fast, cx);
        let hover_progress =
            motion::animate_fraction(channel("hover"), hovered, effects, window, cx);
        let press_progress =
            motion::animate_fraction(channel("press"), pressed, effects, window, cx);

        let scale = motion::lerp(1.0, theme.tokens.states.pressed_scale, scale_progress);
        let height = metrics.height * scale;
        let layer = if disabled {
            0.0
        } else {
            interaction::state_layer_opacity(hover_progress, press_progress, cx)
        };
        let backdrop = div()
            .h(px(height))
            .rounded(px(container_radius(height, theme.tokens.shape.small, shape_progress)))
            .bg(interaction::state_layer(container, content, layer))
            .map(|backdrop| match self.label {
                // An icon alone sits in a circle, not in a pill as wide as
                // the pointer target.
                None => backdrop.w(px(height)),
                Some(_) => backdrop.w(relative(scale)),
            });

        let icon_only = self.label.is_none();
        let weight = TextWeight::nearest(controls.label_weight);
        let name = self.accessibility_label.or_else(|| self.label.clone());
        interaction::debug_assert_named("Button", &id, name.as_ref());
        let focus_visible = !disabled && interaction::focus_visible(&focus_handle, window);
        let on_click = self.on_click;

        gpui_base::Button::new(id)
            .track_focus(&focus_handle)
            .disabled(disabled)
            .when_some(self.expanded, |button, expanded| button.aria_expanded(expanded))
            .when_some(name, |button, name| button.accessibility_label(name))
            .when_some(self.accessibility_description, |button, value| {
                button.aria_description(value)
            })
            .when_some(on_click, |button, on_click| {
                button.on_click(move |event, window, cx| on_click(event, window, cx))
            })
            .relative()
            .min_target(cx)
            .map(|button| if self.full_width { button.w_full() } else { button.flex_none() })
            .px(px(if self.label.is_some() { metrics.padding } else { 0.0 }))
            .text_color(content)
            .when(!disabled, |button| button.cursor_pointer().observe_interaction(&state))
            // The container is out of flow and centred, so resizing it for
            // press feedback cannot change the button's own box.
            .child(
                div().absolute().inset_0().flex().items_center().justify_center().child(backdrop),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w_0()
                    .gap(px(metrics.gap))
                    .when_some(self.icon, |row, icon| {
                        row.child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .size(px(metrics.icon))
                                .child(icon),
                        )
                    })
                    .when_some(self.label, |row, label| {
                        row.child(Text::body(label).weight(weight).truncate())
                    }),
            )
            .when(focus_visible, |button| {
                let height = px(metrics.height);
                button.child(interaction::focus_outline(icon_only.then_some(height), height, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        testing::{Probe, Stage, measured, probe},
        theme::Appearance,
    };
    use bluebabel_ui_tokens::Tokens;
    use gpui::{Context, InteractiveElement as _, Render, TestAppContext, point};

    #[test]
    fn container_tightens_from_full_rounding_to_the_small_step() {
        assert_eq!(container_radius(44.0, 12.0, 0.0), 22.0);
        assert_eq!(container_radius(44.0, 12.0, 1.0), 12.0);
        assert_eq!(container_radius(44.0, 12.0, 0.5), 17.0);
        // Progress outside 0..=1 cannot push the radius past either shape.
        assert_eq!(container_radius(44.0, 12.0, -0.2), 22.0);
        assert_eq!(container_radius(44.0, 12.0, 1.2), 12.0);
        // A container too short for the small step stays a pill.
        assert_eq!(container_radius(20.0, 12.0, 1.0), 10.0);
    }

    #[test]
    fn variants_pair_each_container_with_its_readable_content() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let theme = Theme { tokens: Tokens::DEFAULT, appearance };
            let palette = theme.palette();
            assert_eq!(
                variant_colors(ButtonVariant::Filled, &palette),
                (palette.accent, palette.on_accent)
            );
            assert_eq!(
                variant_colors(ButtonVariant::Tonal, &palette),
                (palette.accent_surface, palette.on_accent_surface)
            );
            let (container, content) = variant_colors(ButtonVariant::Text, &palette);
            assert_eq!(container.a, 0.0);
            assert_eq!(content, palette.on_surface);
        }
    }

    struct Harness {
        focus: FocusHandle,
        disabled: bool,
        size: ControlSize,
        clicks: usize,
        keyboard_clicks: usize,
        button: Probe,
        neighbour: Probe,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.focus).flex().items_start().child(
                div()
                    .flex()
                    .child(
                        div().relative().child(probe(&self.button)).child(
                            Button::new("save")
                                .label("Save")
                                .size(self.size)
                                .disabled(self.disabled)
                                .on_click(cx.listener(|harness, event, _, _| {
                                    harness.clicks += 1;
                                    if matches!(event, ClickEvent::Keyboard(_)) {
                                        harness.keyboard_clicks += 1;
                                    }
                                })),
                        ),
                    )
                    .child(div().relative().size(px(20.)).child(probe(&self.neighbour))),
            )
        }
    }

    fn open(cx: &mut TestAppContext, size: ControlSize, disabled: bool) -> Stage<'_, Harness> {
        Stage::open(cx, |focus| Harness {
            focus,
            disabled,
            size,
            clicks: 0,
            keyboard_clicks: 0,
            button: Probe::default(),
            neighbour: Probe::default(),
        })
    }

    #[gpui::test]
    fn pointer_click_activates_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, ControlSize::Regular, false);
        let button = stage.read(|harness| measured(&harness.button));
        stage.click(button.center());
        assert_eq!(stage.read(|harness| (harness.clicks, harness.keyboard_clicks)), (1, 0));
    }

    #[gpui::test]
    fn tab_reaches_the_button_and_enter_and_space_activate_it(cx: &mut TestAppContext) {
        let mut stage = open(cx, ControlSize::Regular, false);
        stage.key("tab");
        assert!(!stage.window_has_focus());
        stage.key("enter");
        stage.key("space");
        assert_eq!(stage.read(|harness| (harness.clicks, harness.keyboard_clicks)), (2, 2));
    }

    #[gpui::test]
    fn disabled_button_ignores_pointer_and_keyboard(cx: &mut TestAppContext) {
        let mut stage = open(cx, ControlSize::Regular, true);
        let button = stage.read(|harness| measured(&harness.button));
        stage.click(button.center());
        stage.key("tab");
        assert!(stage.window_has_focus());
        stage.key("enter");
        stage.key("space");
        assert_eq!(stage.read(|harness| harness.clicks), 0);
    }

    #[gpui::test]
    fn every_size_keeps_the_minimum_target(cx: &mut TestAppContext) {
        let target = px(Tokens::DEFAULT.controls.min_target);
        for size in [ControlSize::Regular, ControlSize::Compact] {
            let mut stage = open(cx, size, false);
            let bounds = stage.read(|harness| measured(&harness.button));
            assert_eq!(bounds.size.height, target, "{size:?}");
            assert!(bounds.size.width >= target, "{size:?}");
        }
    }

    #[gpui::test]
    fn compact_button_responds_across_its_whole_target(cx: &mut TestAppContext) {
        let mut stage = open(cx, ControlSize::Compact, false);
        let bounds = stage.read(|harness| measured(&harness.button));
        // Two pixels inside the target's top edge is above the 32 px container.
        stage.click(point(bounds.center().x, bounds.top() + px(2.)));
        assert_eq!(stage.read(|harness| harness.clicks), 1);
    }

    #[gpui::test]
    fn holding_the_button_does_not_move_its_box_or_its_neighbour(cx: &mut TestAppContext) {
        let mut stage = open(cx, ControlSize::Regular, false);
        let boxes = |harness: &Harness| (measured(&harness.button), measured(&harness.neighbour));
        let (button, neighbour) = stage.read(boxes);
        assert_eq!(neighbour.left(), button.right());

        stage.press(button.center());
        // Sample the press springs mid-flight and after they settle.
        for _ in 0..40 {
            stage.step();
            assert_eq!(stage.read(boxes), (button, neighbour));
        }

        stage.release(button.center());
        assert_eq!(stage.read(|harness| harness.clicks), 1);
        assert_eq!(stage.read(boxes), (button, neighbour));
    }

    #[gpui::test]
    fn springs_at_rest_request_no_frames(cx: &mut TestAppContext) {
        let mut stage = open(cx, ControlSize::Regular, false);
        let button = stage.read(|harness| measured(&harness.button));
        stage.press(button.center());
        stage.draw();
        assert!(stage.next_frame() > 0);

        // Once the press has settled, drawing schedules nothing further.
        stage.settle();
        stage.draw();
        assert_eq!(stage.next_frame(), 0);
    }

    #[gpui::test]
    fn disabling_a_held_button_does_not_leave_it_pressed(cx: &mut TestAppContext) {
        let mut stage = open(cx, ControlSize::Regular, false);
        let button = stage.read(|harness| measured(&harness.button));
        stage.press(button.center());
        stage.settle();
        // The release arrives while the button has no listeners.
        stage.change(|harness| harness.disabled = true);
        stage.release(button.center());
        stage.settle();
        assert_eq!(stage.read(|harness| harness.clicks), 0);

        stage.change(|harness| harness.disabled = false);
        // With the pointer away and at rest, a release elsewhere has
        // nothing to let go of. A button still held would spring back here.
        let elsewhere = point(button.center().x, button.bottom() + px(200.));
        stage.move_to(elsewhere);
        stage.settle();
        stage.click(elsewhere);
        assert_eq!(stage.next_frame(), 0);
    }

    /// Buttons of every kind side by side, each with an id of its own.
    struct Row {
        focus: FocusHandle,
        save: FocusHandle,
    }

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.focus)
                .flex()
                .items_start()
                .gap(px(40.))
                .p(px(40.))
                .child(Button::new("save").label("Save").track_focus(&self.save))
                .child(Button::new("korean").label("연결하기").accessibility_label("기기 연결하기"))
                .child(
                    Button::new("add")
                        .icon(div().size(px(12.)))
                        .size(ControlSize::Compact)
                        .accessibility_label("Add device"),
                )
                .child(Button::new("off").label("Forget").disabled(true))
        }
    }

    fn row(cx: &mut TestAppContext) -> Stage<'_, Row> {
        let save = cx.update(|cx| cx.focus_handle());
        Stage::open(cx, |focus| Row { focus, save })
    }

    #[gpui::test]
    fn buttons_report_role_name_and_state(cx: &mut TestAppContext) {
        let mut stage = row(cx);
        let save = stage.semantics("save");
        assert_eq!(save.role(), Some(gpui::Role::Button));
        // The painted label is the name.
        assert_eq!(save.label(), Some("Save"));
        assert_ne!(save.disabled(), Some(true));
        // An explicit name replaces the label; an icon alone has no other.
        assert_eq!(stage.semantics("korean").label(), Some("기기 연결하기"));
        assert_eq!(stage.semantics("add").label(), Some("Add device"));
        let off = stage.semantics("off");
        assert_eq!((off.label(), off.disabled()), (Some("Forget"), Some(true)));

        stage.key("tab");
        assert_eq!(stage.semantics("save").focused(), Some(true));
        assert_ne!(stage.semantics("korean").focused(), Some(true));
    }

    #[gpui::test]
    fn the_outline_surrounds_the_container_and_shows_only_for_the_keyboard(
        cx: &mut TestAppContext,
    ) {
        let controls = Tokens::DEFAULT.controls;
        let outset = px(controls.focus_outline_offset + controls.focus_outline_width);
        let mut stage = row(cx);
        assert_eq!(stage.outlines(), []);

        stage.key("tab");
        let save = stage.semantics("save").bounds();
        // A regular container fills the button, so the outline lies that far
        // outside the button's own box.
        assert_eq!(stage.outlines(), [save.dilate(outset)]);

        stage.key("tab");
        stage.key("tab");
        // The compact icon container is a circle centred in its target.
        let add = stage.semantics("add").bounds();
        let side = px(controls.compact.height);
        let container = gpui::Bounds::centered_at(add.center(), gpui::size(side, side));
        assert_eq!(stage.outlines(), [container.dilate(outset)]);
        assert!(add.size.height >= container.dilate(outset).size.height);

        // Focus that follows a click shows no outline, nor does focus the
        // application moves after one, until a key is pressed.
        let korean = stage.semantics("korean").bounds();
        stage.click(korean.center());
        assert_eq!(stage.outlines(), []);
        let handle = stage.read(|row| row.save.clone());
        stage.cx.update(|window, cx| handle.focus(window, cx));
        assert_eq!(stage.outlines(), []);
        assert_eq!(stage.semantics("save").focused(), Some(true));
        stage.key("shift");
        assert_eq!(stage.outlines(), [save.dilate(outset)]);
    }

    #[gpui::test]
    fn reduced_motion_settles_the_press_at_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, ControlSize::Regular, false);
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        let button = stage.read(|harness| measured(&harness.button));
        stage.press(button.center());
        stage.draw();
        assert_eq!(stage.next_frame(), 0);
    }
}
