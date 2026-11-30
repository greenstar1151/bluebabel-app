//! The switch.

use std::rc::Rc;

use bluebabel_ui_tokens::SwitchTokens;
use gpui::{
    App, ElementId, FocusHandle, IntoElement, ParentElement as _, RenderOnce, SharedString,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use crate::{
    interaction::{self, Interaction, InteractionExt as _},
    motion::{self, Speed},
    text::Text,
    theme::{Space, Theme, mix},
};

type ChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// A setting that is either on or off and takes effect at once.
///
/// ```ignore
/// Switch::new("auto-pause")
///     .label("Pause when a headphone is removed")
///     .checked(self.auto_pause)
///     .full_width()
///     .on_change(cx.listener(|this, on, _, cx| this.set_auto_pause(*on, cx)))
/// ```
///
/// # Value
///
/// The switch is controlled. It draws [`checked`](Self::checked) and never
/// changes it: activating the switch calls [`on_change`](Self::on_change)
/// with the opposite value, and the thumb moves when the caller passes that
/// value back on the next render.
///
/// # Behaviour
///
/// Focus, keyboard activation and the accessibility role come from
/// gpui-base's `Switch`. Label and track are one control: a click on either,
/// Enter, Space or an assistive-technology action all request the change,
/// and the control is one tab stop. A disabled switch ignores all of them,
/// leaves the tab order and is reported as disabled.
///
/// # Accessible name
///
/// The label is painted and has no accessibility node of its own, so the
/// switch reports it as its name. A switch without a label has no name until
/// [`accessibility_label`](Self::accessibility_label) gives it one.
///
/// # Panics
///
/// In a debug build, rendering a switch that has neither a label nor an
/// accessibility label panics. Such a switch is announced as "switch" and
/// nothing else, which no test of its appearance reveals.
///
/// # Appearance
///
/// Off, the track is a quiet fill with a boundary and a small thumb; on, it
/// is the inverse of the surface with a larger thumb. The thumb travels on a
/// spring that keeps its velocity when the value changes again before it has
/// arrived, so quick toggling turns the thumb around instead of restarting
/// it. The fill changes without passing either colour. While the switch is
/// held the thumb grows. None of this changes the switch's layout box. Under
/// reduced motion every change is immediate. Keyboard focus draws an outline
/// around the track without taking space; see the
/// [crate documentation](crate#focus-outline) for the room it needs.
///
/// # Size
///
/// The label comes first and the track after it. The switch is as wide as
/// both and does not shrink in a row. With [`full_width`](Self::full_width)
/// it fills its container, the label takes the room the track leaves and
/// wraps when it needs more than one line, and the track sits at the far
/// edge. The switch is at least as tall as the minimum pointer target.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    checked: bool,
    label: Option<SharedString>,
    full_width: bool,
    disabled: bool,
    accessibility_label: Option<SharedString>,
    focus_handle: Option<FocusHandle>,
    on_change: Option<ChangeHandler>,
}

impl Switch {
    /// A switch that is off and has no label.
    ///
    /// The id keys the switch's focus and animation state. It must be unique
    /// among the elements rendered within the same parent id and stable
    /// between frames; a changed id resets focus and restarts motion.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Switch {
            id: id.into(),
            checked: false,
            label: None,
            full_width: false,
            disabled: false,
            accessibility_label: None,
            focus_handle: None,
            on_change: None,
        }
    }

    /// Sets whether the switch is on.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Sets the visible label, which is also the accessible name. It is
    /// part of the control: clicking it toggles the switch.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Makes the switch fill the width of its container, with the label at
    /// the near edge and the track at the far edge.
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Sets whether the switch ignores input. A disabled switch is dimmed,
    /// shows no hover, press or focus feedback and is skipped by Tab. It
    /// still shows whether it is on.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets the name reported to assistive technology, replacing the label.
    ///
    /// Required for a switch without a label. For a labelled switch, set it
    /// only when the visible label is not enough out of context, and keep
    /// the visible words in it so that voice control still matches.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Uses a caller-owned focus handle, so that the application can move
    /// focus to the switch or ask whether it has focus. Without one the
    /// switch keeps its own handle, keyed by its id.
    ///
    /// The focus outline shows while the keyboard was the last input.
    /// Focus moved through the handle after a click therefore shows no
    /// outline until a key is pressed.
    pub fn track_focus(mut self, focus_handle: &FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle.clone());
        self
    }

    /// Sets the handler for a requested change, by pointer, Enter, Space or
    /// an assistive-technology action. It receives the value the switch
    /// should take, which is the opposite of [`checked`](Self::checked). It
    /// is not called while the switch is disabled.
    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

/// Where the thumb is inside the track, measured from the track's top left
/// corner.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Thumb {
    diameter: f32,
    left: f32,
    top: f32,
}

/// The thumb at `position` between off (`0.0`) and on (`1.0`), grown by
/// `press` towards its held size.
///
/// Both progress values come from springs that may pass their targets, so
/// neither is clamped; the thumb itself is kept inside the track instead. Its
/// diameter stops at the inside of the track's boundary and its centre stops
/// where its edge would cross the end of the track.
fn thumb(tokens: &SwitchTokens, position: f32, press: f32) -> Thumb {
    let rest = motion::lerp(tokens.thumb_off, tokens.thumb_on, position);
    let largest = tokens.track_height - 2.0 * tokens.outline_width;
    let diameter = motion::lerp(rest, tokens.thumb_pressed, press).clamp(0.0, largest);
    let radius = diameter / 2.0;
    let end = tokens.track_height / 2.0;
    let center = motion::lerp(end, tokens.track_width - end, position)
        .clamp(radius, tokens.track_width - radius);
    Thumb { diameter, left: center - radius, top: (tokens.track_height - diameter) / 2.0 }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let palette = theme.control_palette(self.disabled);
        let tokens = theme.tokens.switch;
        let (checked, disabled, full_width) = (self.checked, self.disabled, self.full_width);
        let id = self.id;

        let focus_handle =
            self.focus_handle.unwrap_or_else(|| interaction::focus_handle(&id, window, cx));
        let state = Interaction::track(&id, window, cx);
        let Interaction { hovered, pressed } = Interaction::current(&state, !disabled, cx);

        // Position and size may pass their targets; `thumb` keeps the result
        // inside the track. Colours have hard bounds and are sampled clamped.
        let channel = |name: &'static str| (id.clone(), name);
        let spatial = motion::spatial(Speed::Fast, cx);
        let effects = motion::effects(Speed::Fast, cx);
        let position = motion::animate(channel("position"), checked, spatial, window, cx);
        let press_size = motion::animate(channel("press-size"), pressed, spatial, window, cx);
        let fill = motion::animate_fraction(channel("fill"), checked, effects, window, cx);
        let hover_progress =
            motion::animate_fraction(channel("hover"), hovered, effects, window, cx);
        let press_progress =
            motion::animate_fraction(channel("press"), pressed, effects, window, cx);

        // Off, boundary and thumb share the muted foreground and strengthen
        // to the full foreground under the pointer. On, the boundary gives
        // way to the fill beneath it.
        let quiet =
            mix(palette.on_surface_muted, palette.on_surface, hover_progress.max(press_progress));
        let fill = if disabled { f32::from(checked) } else { fill };
        let thumb_color = mix(quiet, palette.on_accent, fill);
        let layer = if disabled {
            0.0
        } else {
            interaction::state_layer_opacity(hover_progress, press_progress, cx)
        };
        let track_color = interaction::state_layer(
            mix(palette.surface_raised, palette.accent, fill),
            thumb_color,
            layer,
        );
        let boundary = quiet.opacity(1.0 - fill);
        // The lighter stroke distinguishes an unavailable off switch even
        // when the control has no visible label.
        let outline_width =
            if disabled { tokens.outline_width / 2.0 } else { tokens.outline_width };

        let Thumb { diameter, left, top } = thumb(&tokens, position, press_size);
        let track_height = px(tokens.track_height);
        let focus_visible = !disabled && interaction::focus_visible(&focus_handle, window);
        // The thumb is placed in a frame without a border, so its offsets
        // are measured from the track's outer edge.
        let track = div()
            .relative()
            .flex_none()
            .w(px(tokens.track_width))
            .h(track_height)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(track_height / 2.)
                    .border(px(outline_width))
                    .border_color(boundary)
                    .bg(track_color),
            )
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .size(px(diameter))
                    .rounded(px(diameter / 2.0))
                    .bg(thumb_color),
            )
            .when(focus_visible, |track| {
                track.child(interaction::focus_outline(None, track_height, cx))
            });

        let name = self.accessibility_label.or_else(|| self.label.clone());
        interaction::debug_assert_named("Switch", &id, name.as_ref());
        let on_change = self.on_change;

        gpui_base::Switch::new(id)
            .track_focus(&focus_handle)
            .checked(checked)
            .disabled(disabled)
            .when_some(name, |switch, name| switch.accessibility_label(name))
            .when_some(on_change, |switch, on_change| {
                switch.on_change(move |checked, _, window, cx| on_change(&checked, window, cx))
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(theme.space(Space::Medium))
            .min_target(cx)
            .map(|switch| if full_width { switch.w_full() } else { switch.flex_none() })
            .when(disabled, |switch| switch.text_color(palette.on_surface_muted))
            .when(!disabled, |switch| switch.cursor_pointer().observe_interaction(&state))
            .when_some(self.label, |switch, label| {
                // The padding keeps a label of several lines as far from
                // the rows above and below as a single line is.
                switch.child(
                    div()
                        .min_w_0()
                        .py(theme.space(Space::Small))
                        .when(full_width, |label| label.flex_1())
                        .child(Text::body(label).wrap()),
                )
            })
            .child(track)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Probe, Stage, measured, probe};
    use bluebabel_ui_tokens::Tokens;
    use gpui::{Bounds, Context, InteractiveElement as _, Pixels, Render, TestAppContext, point};

    const TOKENS: SwitchTokens = Tokens::DEFAULT.switch;

    #[test]
    fn thumb_rests_centred_at_either_end() {
        let off = thumb(&TOKENS, 0.0, 0.0);
        assert_eq!(off, Thumb { diameter: 16.0, left: 8.0, top: 8.0 });
        let on = thumb(&TOKENS, 1.0, 0.0);
        assert_eq!(on, Thumb { diameter: 24.0, left: 24.0, top: 4.0 });
        // Both ends leave the same space between thumb centre and track end.
        let center = |thumb: Thumb| thumb.left + thumb.diameter / 2.0;
        assert_eq!(center(off), TOKENS.track_width - center(on));
    }

    #[test]
    fn thumb_grows_in_place_while_held() {
        for position in [0.0, 1.0] {
            let rest = thumb(&TOKENS, position, 0.0);
            let held = thumb(&TOKENS, position, 1.0);
            assert_eq!(held.diameter, TOKENS.thumb_pressed);
            assert_eq!(held.left + held.diameter / 2.0, rest.left + rest.diameter / 2.0);
            assert_eq!(held.top + held.diameter / 2.0, TOKENS.track_height / 2.0);
        }
    }

    #[test]
    fn thumb_travels_one_way_as_the_position_advances() {
        let centers: Vec<f32> = (0..=20)
            .map(|step| thumb(&TOKENS, step as f32 / 20.0, 0.0))
            .map(|thumb| thumb.left + thumb.diameter / 2.0)
            .collect();
        assert!(centers.windows(2).all(|pair| pair[0] < pair[1]), "{centers:?}");
    }

    #[test]
    fn overshooting_springs_cannot_push_the_thumb_out_of_the_track() {
        let inside = TOKENS.track_height - 2.0 * TOKENS.outline_width;
        for position in [-0.4, -0.1, 0.0, 0.5, 1.0, 1.1, 1.4] {
            for press in [-0.3, 0.0, 0.5, 1.0, 1.3] {
                let thumb = thumb(&TOKENS, position, press);
                assert!(thumb.diameter >= 0.0 && thumb.diameter <= inside, "{thumb:?}");
                assert!(thumb.left >= 0.0, "{thumb:?}");
                assert!(thumb.left + thumb.diameter <= TOKENS.track_width, "{thumb:?}");
                assert!(thumb.top >= TOKENS.outline_width, "{thumb:?}");
            }
        }
        // An overshoot within the fast spatial spring's reach is not cut off
        // at rest size: the bounce stays visible.
        let overshoot = Tokens::DEFAULT.motion.spatial_fast.overshoot();
        let past = thumb(&TOKENS, 1.0 + overshoot, 0.0);
        let settled = thumb(&TOKENS, 1.0, 0.0);
        assert!(past.left + past.diameter / 2.0 > settled.left + settled.diameter / 2.0);
    }

    struct Harness {
        focus: FocusHandle,
        checked: bool,
        /// Whether a requested change is applied, as a caller normally does.
        accepts: bool,
        requests: Vec<bool>,
        disabled: bool,
        label: Option<&'static str>,
        /// Whether the switch is given a name other than its label.
        named: bool,
        full_width: bool,
        switch: Probe,
        neighbour: Probe,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let switch = Switch::new("auto-pause")
                .checked(self.checked)
                .disabled(self.disabled)
                .when(self.named, |switch| switch.accessibility_label("Auto pause"))
                .when_some(self.label, |switch, label| switch.label(label))
                .when(self.full_width, |switch| switch.full_width())
                .on_change(cx.listener(|harness, checked: &bool, _, cx| {
                    harness.requests.push(*checked);
                    if harness.accepts {
                        harness.checked = *checked;
                    }
                    cx.notify();
                }));
            div().track_focus(&self.focus).flex().items_start().child(
                div()
                    .flex()
                    .w(px(400.))
                    .child(
                        div()
                            .relative()
                            .when(self.full_width, |frame| frame.flex_1())
                            .child(probe(&self.switch))
                            .child(switch),
                    )
                    .child(div().relative().size(px(20.)).child(probe(&self.neighbour))),
            )
        }
    }

    fn open(cx: &mut TestAppContext, set_up: impl FnOnce(&mut Harness)) -> Stage<'_, Harness> {
        Stage::open(cx, |focus| {
            let mut harness = Harness {
                focus,
                checked: false,
                accepts: true,
                requests: Vec::new(),
                disabled: false,
                label: None,
                named: true,
                full_width: false,
                switch: Probe::default(),
                neighbour: Probe::default(),
            };
            set_up(&mut harness);
            harness
        })
    }

    fn bounds(stage: &mut Stage<'_, Harness>) -> Bounds<Pixels> {
        stage.read(|harness| measured(&harness.switch))
    }

    fn state(stage: &mut Stage<'_, Harness>) -> (bool, Vec<bool>) {
        stage.read(|harness| (harness.checked, harness.requests.clone()))
    }

    #[gpui::test]
    fn each_click_requests_the_opposite_value(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let center = bounds(&mut stage).center();
        stage.click(center);
        assert_eq!(state(&mut stage), (true, vec![true]));
        stage.click(center);
        assert_eq!(state(&mut stage), (false, vec![true, false]));
    }

    #[gpui::test]
    fn the_value_stays_where_the_caller_leaves_it(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.accepts = false);
        let center = bounds(&mut stage).center();
        stage.click(center);
        stage.click(center);
        assert_eq!(state(&mut stage), (false, vec![true, true]));
    }

    #[gpui::test]
    fn label_and_track_are_one_control(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.label = Some("Auto pause"));
        let switch = bounds(&mut stage);
        assert!(switch.size.width > px(TOKENS.track_width));
        // The label comes first and the track is at the far end.
        stage.click(point(switch.left() + px(3.), switch.center().y));
        assert_eq!(state(&mut stage), (true, vec![true]));
        stage.click(point(switch.right() - px(TOKENS.track_width / 2.0), switch.center().y));
        assert_eq!(state(&mut stage), (false, vec![true, false]));
    }

    #[gpui::test]
    fn tab_reaches_the_switch_and_space_and_enter_toggle_it(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.label = Some("Auto pause"));
        stage.key("tab");
        assert!(!stage.window_has_focus());
        stage.key("space");
        assert_eq!(state(&mut stage), (true, vec![true]));
        stage.key("enter");
        assert_eq!(state(&mut stage), (false, vec![true, false]));
    }

    #[gpui::test]
    fn the_switch_reports_role_name_and_state(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.label = Some("자동 일시 정지"));
        let off = stage.semantics("auto-pause");
        assert_eq!(off.role(), Some(gpui::Role::Switch));
        assert_eq!(off.checked(), Some(false));
        assert_ne!(off.disabled(), Some(true));
        // The explicit name replaces the painted label.
        assert_eq!(off.label(), Some("Auto pause"));

        stage.key("tab");
        stage.key("space");
        let on = stage.semantics("auto-pause");
        assert_eq!((on.checked(), on.focused()), (Some(true), Some(true)));

        stage.change(|harness| harness.disabled = true);
        assert_eq!(stage.semantics("auto-pause").disabled(), Some(true));
    }

    #[gpui::test]
    fn the_label_is_the_name_of_a_switch_without_another(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.label = Some("자동 일시 정지");
            harness.named = false;
        });
        assert_eq!(stage.semantics("auto-pause").label(), Some("자동 일시 정지"));
    }

    #[gpui::test]
    fn the_outline_surrounds_the_track_and_shows_only_for_the_keyboard(cx: &mut TestAppContext) {
        let controls = Tokens::DEFAULT.controls;
        let outset = px(controls.focus_outline_offset + controls.focus_outline_width);
        let mut stage = open(cx, |harness| harness.label = Some("Auto pause"));
        let switch = bounds(&mut stage);
        stage.click(switch.center());
        assert_eq!(stage.outlines(), []);

        stage.key("shift-tab");
        stage.key("tab");
        // The track is at the far end of the switch, centred in its height.
        let track = gpui::size(px(TOKENS.track_width), px(TOKENS.track_height));
        let center = point(switch.right() - track.width / 2., switch.center().y);
        assert_eq!(stage.outlines(), [Bounds::centered_at(center, track).dilate(outset)]);
        // It fits the height of the switch and passes its far edge.
        let outline = stage.outlines()[0];
        assert!(outline.top() >= switch.top() && outline.bottom() <= switch.bottom());
        assert_eq!(outline.right(), switch.right() + outset);
    }

    #[gpui::test]
    fn disabling_a_held_switch_does_not_leave_it_pressed(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let center = bounds(&mut stage).center();
        stage.press(center);
        stage.settle();
        stage.change(|harness| harness.disabled = true);
        stage.release(center);
        stage.settle();
        assert_eq!(state(&mut stage), (false, vec![]));

        stage.change(|harness| harness.disabled = false);
        // With the pointer away and at rest, a release elsewhere has
        // nothing to let go of.
        let elsewhere = point(center.x, center.y + px(200.));
        stage.move_to(elsewhere);
        stage.settle();
        stage.click(elsewhere);
        assert_eq!(stage.next_frame(), 0);
    }

    #[gpui::test]
    fn disabled_switch_ignores_pointer_and_keyboard(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.disabled = true;
            harness.checked = true;
        });
        let center = bounds(&mut stage).center();
        stage.click(center);
        stage.key("tab");
        assert!(stage.window_has_focus());
        stage.key("space");
        stage.key("enter");
        assert_eq!(state(&mut stage), (true, vec![]));
    }

    #[gpui::test]
    fn the_switch_keeps_the_minimum_target(cx: &mut TestAppContext) {
        let target = px(Tokens::DEFAULT.controls.min_target);
        let mut stage = open(cx, |_| {});
        let switch = bounds(&mut stage);
        assert_eq!(switch.size.height, target);
        assert_eq!(switch.size.width, px(TOKENS.track_width));
        // Two pixels inside the top edge is above the track.
        stage.click(point(switch.center().x, switch.top() + px(2.)));
        assert_eq!(state(&mut stage), (true, vec![true]));
    }

    #[gpui::test]
    fn a_full_width_switch_puts_its_track_at_the_far_edge(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.label = Some("Auto pause");
            harness.full_width = true;
        });
        let switch = bounds(&mut stage);
        assert_eq!(switch.size.width, px(380.));
        // The space between label and track belongs to the control too.
        stage.click(switch.center());
        stage.click(point(switch.right() - px(4.), switch.center().y));
        assert_eq!(state(&mut stage), (false, vec![true, false]));
    }

    #[gpui::test]
    fn holding_and_toggling_move_no_box(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.label = Some("Auto pause"));
        let boxes = |harness: &Harness| (measured(&harness.switch), measured(&harness.neighbour));
        let before = stage.read(boxes);
        assert_eq!(before.1.left(), before.0.right());
        let center = before.0.center();

        stage.press(center);
        for _ in 0..40 {
            stage.step();
            assert_eq!(stage.read(boxes), before);
        }
        stage.release(center);
        // The thumb travels and settles without resizing the switch.
        for _ in 0..40 {
            stage.step();
            assert_eq!(stage.read(boxes), before);
        }
        assert!(state(&mut stage).0);
    }

    #[gpui::test]
    fn quick_toggles_keep_animating_and_end_on_the_last_value(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let center = bounds(&mut stage).center();
        for expected in [true, false, true] {
            stage.click(center);
            assert_eq!(state(&mut stage).0, expected);
            // Two frames are far too few for the thumb to arrive.
            stage.step();
            stage.step();
            assert!(stage.next_frame() > 0);
        }
        stage.settle();
        stage.draw();
        assert_eq!(stage.next_frame(), 0);
        assert_eq!(state(&mut stage), (true, vec![true, false, true]));
    }

    #[gpui::test]
    fn a_value_set_by_the_caller_animates_without_input(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        stage.change(|harness| harness.checked = true);
        assert!(stage.next_frame() > 0);
        stage.settle();
        assert_eq!(state(&mut stage), (true, vec![]));
    }

    #[gpui::test]
    fn reduced_motion_settles_a_toggle_at_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        stage.key("tab");
        stage.key("space");
        assert_eq!(state(&mut stage), (true, vec![true]));
        assert_eq!(stage.next_frame(), 0);
    }
}
