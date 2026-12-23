//! What the window tests of the controls share: a window to render a view
//! in, input that takes the same path as real input, and probes that report
//! where an element was laid out.

use std::{cell::Cell, rc::Rc, time::Duration};

use gpui::{
    AppContext as _, Bounds, ElementId, Entity, FocusHandle, IntoElement, KeyDownEvent, KeyUpEvent,
    Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Render, Styled as _, TestAppContext, VisualTestContext, canvas,
};

use gpui_base::test_support::ElementSnapshot;

use crate::{interaction::Interaction, theme::Appearance};

/// The bounds of the element a [`probe`] was added to, once it has been drawn.
pub(crate) type Probe = Rc<Cell<Option<Bounds<Pixels>>>>;

/// An element that records the bounds of the `relative` element it is added
/// to.
pub(crate) fn probe(into: &Probe) -> impl IntoElement + use<> {
    let into = into.clone();
    canvas(move |bounds, _, _| into.set(Some(bounds)), |_, _, _, _| {}).absolute().size_full()
}

/// The bounds a drawn probe recorded.
pub(crate) fn measured(probe: &Probe) -> Bounds<Pixels> {
    probe.get().expect("the probed element was laid out")
}

thread_local! {
    static OUTLINES: std::cell::RefCell<Vec<Bounds<Pixels>>> = const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    static TEXT_NODES: std::cell::RefCell<Vec<(gpui::Role, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Notes that a text element was painted that is exposed to assistive
/// technology with this role and text.
pub(crate) fn record_text_node(role: gpui::Role, text: String) {
    TEXT_NODES.with(|nodes| nodes.borrow_mut().push((role, text)));
}

thread_local! {
    static INTERACTIONS: std::cell::RefCell<Vec<(gpui::EntityId, Interaction)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Notes the pointer state a control drew, with the identity of the state it
/// was read from.
pub(crate) fn record_interaction(state: gpui::EntityId, drawn: Interaction) {
    INTERACTIONS.with(|interactions| interactions.borrow_mut().push((state, drawn)));
}

/// Notes that a focus outline was painted with these outer bounds.
pub(crate) fn record_outline(bounds: Bounds<Pixels>) {
    OUTLINES.with(|outlines| outlines.borrow_mut().push(bounds));
}

/// A test window showing one view.
pub(crate) struct Stage<'a, V> {
    pub(crate) cx: &'a mut VisualTestContext,
    pub(crate) view: Entity<V>,
    /// The handle that has focus when the window opens.
    pub(crate) window_focus: FocusHandle,
}

impl<'a, V: Render + 'static> Stage<'a, V> {
    /// Opens a window on the view `build` returns, with the light theme.
    ///
    /// `build` receives a focus handle that the view must track on its root
    /// element. The stage focuses it, so that every test starts from the same
    /// place and can tell when a control has taken focus.
    ///
    /// The pointer starts over the window's origin, so a control placed
    /// there opens hovered. The stage returns once that has settled and the
    /// window is waiting for nothing.
    pub(crate) fn open(cx: &'a mut TestAppContext, build: impl FnOnce(FocusHandle) -> V) -> Self {
        cx.update(|cx| {
            gpui_base::init(cx);
            crate::init(Appearance::Light, cx);
        });
        let window_focus = cx.update(|cx| cx.focus_handle());
        let view = cx.new({
            let focus = window_focus.clone();
            move |_| build(focus)
        });
        let (_, cx) = cx.add_window_view({
            let view = view.clone();
            move |window, cx| gpui_base::Root::new(view, window, cx)
        });
        let mut stage = Stage { cx, view, window_focus };
        stage.draw();
        stage.cx.update(|window, cx| {
            window.activate_window();
            stage.window_focus.focus(window, cx);
        });
        stage.draw();
        stage.settle();
        stage
    }

    pub(crate) fn draw(&mut self) {
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// Delivers the next frame and returns how many callbacks were waiting
    /// for it. Zero means nothing is animating.
    pub(crate) fn next_frame(&mut self) -> usize {
        self.cx.update(|window, cx| window.simulate_next_frame(cx))
    }

    /// Advances the clock by one display frame and draws.
    pub(crate) fn step(&mut self) {
        self.cx.executor().advance_clock(Duration::from_millis(16));
        self.draw();
    }

    /// Delivers frames until none is requested. Panics if motion never
    /// comes to rest.
    pub(crate) fn settle(&mut self) {
        for _ in 0..240 {
            self.step();
            if self.next_frame() == 0 {
                return;
            }
        }
        panic!("the window kept requesting frames");
    }

    /// Reads from the view.
    pub(crate) fn read<R>(&mut self, read: impl FnOnce(&V) -> R) -> R {
        self.view.read_with(self.cx, |view, _| read(view))
    }

    /// Changes the view and draws the result.
    pub(crate) fn change(&mut self, change: impl FnOnce(&mut V)) {
        self.view.update(self.cx, |view, cx| {
            change(view);
            cx.notify();
        });
        self.draw();
    }

    /// Draws a frame and returns the outer bounds of every focus outline
    /// painted in it.
    pub(crate) fn outlines(&mut self) -> Vec<Bounds<Pixels>> {
        OUTLINES.with(|outlines| outlines.borrow_mut().clear());
        self.draw();
        OUTLINES.with(|outlines| outlines.borrow().clone())
    }

    /// Draws a frame and returns the pointer state every control drew in it,
    /// one entry per control, with the identity of the retained state the
    /// control read it from. Controls that share an identity share state.
    pub(crate) fn interactions(&mut self) -> Vec<(gpui::EntityId, Interaction)> {
        INTERACTIONS.with(|interactions| interactions.borrow_mut().clear());
        self.draw();
        INTERACTIONS.with(|interactions| interactions.borrow().clone())
    }

    /// Draws a frame and returns the role and text of every text element
    /// in it that is exposed to assistive technology, in paint order.
    pub(crate) fn text_nodes(&mut self) -> Vec<(gpui::Role, String)> {
        TEXT_NODES.with(|nodes| nodes.borrow_mut().clear());
        self.draw();
        TEXT_NODES.with(|nodes| nodes.borrow().clone())
    }

    /// Presses Tab until focus returns to where the first press took it, and
    /// returns the accessible name of each stop in order. A stop that
    /// reports no name is `None`.
    pub(crate) fn tab_order(&mut self) -> Vec<Option<String>> {
        let focused = |stage: &mut Self| {
            let mut focused: Vec<_> = stage
                .cx
                .update(|window, _| gpui_base::test_support::snapshots(window))
                .into_iter()
                .filter(|node| node.focused() == Some(true))
                .collect();
            assert!(focused.len() <= 1, "more than one control reports focus");
            focused.pop().map(|node| (node.path().to_vec(), node.label().map(str::to_owned)))
        };
        let mut order: Vec<(Vec<ElementId>, Option<String>)> = Vec::new();
        for _ in 0..64 {
            self.key("tab");
            let Some(stop) = focused(self) else {
                break;
            };
            if order.first().is_some_and(|first| first.0 == stop.0) {
                break;
            }
            order.push(stop);
        }
        order.into_iter().map(|(_, name)| name).collect()
    }

    /// Whether the handle the window opened with still has focus, which is
    /// the case as long as no control has taken it.
    pub(crate) fn window_has_focus(&mut self) -> bool {
        self.cx.update(|window, _| self.window_focus.is_focused(window))
    }

    /// What the gpui-base control with this element id reported to
    /// assistive technology in the last drawn frame: role, name and state.
    pub(crate) fn semantics(&mut self, id: impl Into<ElementId>) -> ElementSnapshot {
        let id = id.into();
        self.cx
            .update(|window, _| gpui_base::test_support::find(window, &[], &id))
            .unwrap_or_else(|| panic!("no control with id {id:?} was drawn"))
    }

    /// What the only control with this role reported to assistive technology
    /// in the last drawn frame. Finds a control whose element id is not known
    /// to the test, as that of gpui-base's slider is not.
    pub(crate) fn semantics_of(&mut self, role: gpui::Role) -> ElementSnapshot {
        let mut found: Vec<_> = self
            .cx
            .update(|window, _| gpui_base::test_support::snapshots(window))
            .into_iter()
            .filter(|node| node.role() == Some(role))
            .collect();
        assert_eq!(found.len(), 1, "expected one control with role {role:?}");
        found.remove(0)
    }

    /// The nodes with this role in the tree the window hands to the platform's
    /// accessibility adapter, each as the JSON object of its properties. It
    /// has what [`semantics`](Self::semantics) leaves out, such as the place
    /// of an item in its set.
    pub(crate) fn accessibility_nodes(&mut self, role: gpui::Role) -> Vec<serde_json::Value> {
        self.cx.simulate_accessibility_activation();
        self.draw();
        let json = self
            .cx
            .update(|window, _| window.debug_a11y_tree_json())
            .expect("an active accessibility tree");
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        let nodes = tree["nodes"].as_object().expect("the nodes of the tree");
        nodes
            .values()
            .map(|node| node["aria"].clone())
            .filter(|aria| aria["role"] == format!("{role:?}"))
            .collect()
    }

    /// Presses and releases a key, named as in a keymap, and draws.
    pub(crate) fn key(&mut self, key: &str) {
        self.key_without_drawing(key);
        self.draw();
    }

    /// Presses and releases `key`. Only a frame that the window asks for is drawn.
    pub(crate) fn key_without_drawing(&mut self, key: &str) {
        let keystroke =
            self.cx.update(|_, cx| Keystroke::parse_with_os(key, cx.platform_info().os).unwrap());
        self.cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        self.cx.simulate_event(KeyUpEvent { keystroke });
        self.cx.run_until_parked();
    }

    /// Moves the pointer to `position` with no button held, and draws.
    pub(crate) fn move_to(&mut self, position: Point<Pixels>) {
        self.cx.simulate_event(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        self.draw();
    }

    /// Moves the pointer out of the window and draws.
    pub(crate) fn leave(&mut self) {
        self.cx.simulate_event(MouseExitEvent::default());
        self.draw();
    }

    /// Holds the primary button down at `position`.
    pub(crate) fn press(&mut self, position: Point<Pixels>) {
        self.cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
    }

    /// Moves the pointer to `position` with the primary button held, as a
    /// drag does, and draws.
    pub(crate) fn drag(&mut self, position: Point<Pixels>) {
        self.cx.simulate_event(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        self.draw();
    }

    /// Lets the primary button go at `position` and draws.
    pub(crate) fn release(&mut self, position: Point<Pixels>) {
        self.cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
        });
        self.draw();
    }

    /// Presses and releases the primary button at `position` and draws.
    pub(crate) fn click(&mut self, position: Point<Pixels>) {
        self.press(position);
        self.release(position);
    }
}

/// The controls together, as an application lays them out in a popover.
#[cfg(test)]
mod tests {
    use gpui::{
        Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        Role, Styled as _, TestAppContext, Window, div, px,
    };

    use super::Stage;
    use crate::prelude::*;
    use bluebabel_ui_tokens::Tokens;

    struct Popover {
        focus: FocusHandle,
        pause: bool,
        mode: usize,
        level: f32,
    }

    impl Render for Popover {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.focus)
                .flex()
                .flex_col()
                .w(px(320.))
                .p(px(16.))
                .gap(px(8.))
                .child(Button::new("forget").label("Forget").disabled(true))
                .child(Button::new("connect").label("Connect"))
                .child(Switch::new("pause").label("Auto pause").checked(self.pause).on_change(
                    cx.listener(|popover, on: &bool, _, cx| {
                        popover.pause = *on;
                        cx.notify();
                    }),
                ))
                // A second switch at the other value: state shared between
                // the two would never come to rest.
                .child(Switch::new("detect").label("Speak to chat").checked(!self.pause))
                .child(
                    ButtonGroup::new("mode")
                        .accessibility_label("Noise control")
                        .segment(Segment::new(0, "Off"))
                        .segment(Segment::new(1, "Noise cancelling").disabled(true))
                        .segment(Segment::new(2, "Ambient"))
                        .selected(self.mode)
                        .size(ControlSize::Compact)
                        .full_width()
                        .on_change(cx.listener(|popover, mode: &usize, _, cx| {
                            popover.mode = *mode;
                            cx.notify();
                        })),
                )
                .child(
                    Slider::new("level")
                        .accessibility_label("Ambient sound level")
                        .range(0.0..=20.0)
                        .step(1.0)
                        .value(self.level)
                        .value_label(|level| format!("{level:.0}"))
                        .on_change(cx.listener(|popover, level: &f32, _, cx| {
                            popover.level = *level;
                            cx.notify();
                        })),
                )
                .child(
                    BatteryRow::new()
                        .battery(Battery::new("left").label("Left").level(82))
                        .battery(Battery::new("right").label("Right").level(12)),
                )
                .child(Button::new("done").label("Done").variant(ButtonVariant::Filled))
        }
    }

    fn open(cx: &mut TestAppContext) -> Stage<'_, Popover> {
        Stage::open(cx, |focus| Popover { focus, pause: false, mode: 0, level: 6.0 })
    }

    fn name(name: &str) -> Option<String> {
        Some(name.to_owned())
    }

    #[gpui::test]
    fn tab_visits_each_control_once_in_layout_order(cx: &mut TestAppContext) {
        let mut stage = open(cx);
        // The disabled button, the disabled segment and the readouts are
        // passed over, and the group is one stop at its selected segment.
        let forward = [
            name("Connect"),
            name("Auto pause"),
            name("Speak to chat"),
            name("Off"),
            name("Ambient sound level"),
            name("Done"),
        ];
        assert_eq!(stage.tab_order(), forward);

        // The walk ended back on the first stop. Inside the group the arrow
        // keys move, and Tab still leaves from wherever they went.
        for _ in 0..3 {
            stage.key("tab");
        }
        stage.key("right");
        assert_eq!(stage.read(|popover| popover.mode), 2);
        stage.key("tab");
        stage.key("right");
        assert_eq!(stage.read(|popover| popover.level), 7.0);
        // Backwards, the group is entered at its selection.
        stage.key("shift-tab");
        stage.key("left");
        assert_eq!(stage.read(|popover| popover.mode), 0);
    }

    #[gpui::test]
    fn every_control_is_named_and_keeps_the_minimum_target(cx: &mut TestAppContext) {
        let mut stage = open(cx);
        let target = px(Tokens::DEFAULT.controls.min_target);
        let nodes = stage.cx.update(|window, _| gpui_base::test_support::snapshots(window));
        let mut controls = 0;
        for node in nodes {
            let interactive = matches!(
                node.role(),
                Some(Role::Button | Role::Switch | Role::Slider | Role::RadioButton)
            );
            let display = node.role() == Some(Role::Meter);
            if !interactive && !display {
                continue;
            }
            controls += 1;
            assert!(node.label().is_some_and(|label| !label.is_empty()), "{node:?}");
            if interactive {
                assert!(node.bounds().size.height >= target, "{node:?}");
                assert!(node.bounds().size.width >= target, "{node:?}");
            }
        }
        // Three buttons, two switches, three segments, a slider and two
        // readouts.
        assert_eq!(controls, 11);
        // The formatted value of the slider is the one piece of text that
        // is exposed on its own.
        assert_eq!(stage.text_nodes(), [(Role::Label, "6".to_owned())]);
    }

    #[gpui::test]
    fn each_control_keeps_pointer_state_of_its_own(cx: &mut TestAppContext) {
        let mut stage = open(cx);
        // Three buttons, two switches, three segments and a slider.
        let count = 9;
        let distinct = |drawn: &[(gpui::EntityId, crate::interaction::Interaction)]| {
            let mut states: Vec<_> = drawn.iter().map(|(state, _)| *state).collect();
            states.sort();
            states.dedup();
            states.len()
        };
        let rest = stage.interactions();
        assert_eq!((rest.len(), distinct(&rest)), (count, count));
        assert!(rest.iter().all(|(_, drawn)| !drawn.pressed));

        for id in ["connect", "pause", "done"] {
            let position = stage.semantics(id).bounds().center();
            stage.move_to(position);
            stage.press(position);
            let held = stage.interactions();
            assert_eq!(held.iter().filter(|(_, drawn)| drawn.pressed).count(), 1, "{id}");
            assert_eq!(held.iter().filter(|(_, drawn)| drawn.hovered).count(), 1, "{id}");
            stage.release(position);
            stage.settle();
        }
        // One focus outline at a time, too.
        stage.key("tab");
        assert_eq!(stage.outlines().len(), 1);
    }
}
