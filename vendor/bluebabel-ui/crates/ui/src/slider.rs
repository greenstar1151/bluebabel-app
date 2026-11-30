//! The slider.

use std::{
    cell::{Cell, RefCell},
    ops::RangeInclusive,
    rc::Rc,
};

use bluebabel_ui_tokens::{ControlTokens, SliderTokens};
use gpui::{
    App, Bounds, Context, Corners, DispatchPhase, ElementId, Entity, FocusHandle, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, RenderOnce,
    SharedString, Styled as _, Subscription, TouchDragEvent, TouchPhase, Window, canvas, div, fill,
    point, prelude::FluentBuilder as _, px, size,
};
use gpui_base::slider::{SliderEvent, SliderState, SliderValue};

use crate::{
    interaction::{self, Anchor, Interaction, InteractionExt as _},
    motion::{self, Speed},
    text::Text,
    theme::{Space, Theme},
};

type ValueHandler = Rc<dyn Fn(&f32, &mut Window, &mut App)>;
type ValueFormatter = Rc<dyn Fn(f32) -> SharedString>;

/// How many small steps the arrow keys take across a slider without a step.
/// It is fixed, not a token: gpui-base moves an assistive technology's
/// increment by the same hundredth, and the two must agree.
const CONTINUOUS_STEPS: f32 = 100.0;

/// How many large steps Page Up and Page Down take across the range, as
/// those keys do on a slider of every platform.
const LARGE_STEPS: f32 = 10.0;

/// How far from a whole number of steps a value may be and still count as
/// being on that step, in steps. A value the caller holds in decimal form
/// seldom equals the start plus a number of steps exactly.
const STEP_TOLERANCE: f32 = 1e-3;

/// A value chosen along a range.
///
/// ```ignore
/// Slider::new("ambient-level")
///     .accessibility_label("Ambient sound level")
///     .range(0.0..=20.0)
///     .step(1.0)
///     .stops()
///     .value(self.ambient_level)
///     .value_label(|level| format!("{level:.0}"))
///     .on_change(cx.listener(|this, level, _, cx| this.show_ambient_level(*level, cx)))
///     .on_commit(cx.listener(|this, level, _, cx| this.write_ambient_level(*level, cx)))
/// ```
///
/// # Value
///
/// The slider is controlled. It draws [`value`](Self::value) and never
/// changes it. Input calls [`on_change`](Self::on_change) with the value the
/// user asked for, and the handle moves when the caller passes that value
/// back on the next render. The handle stands exactly at the value: it is
/// never eased towards it, so it does not lag behind the pointer.
///
/// [`on_commit`](Self::on_commit) is called when an interaction ends: once
/// when the pointer is released after any number of changes, and after every
/// keyboard or assistive-technology step. It carries the value last passed
/// to `on_change`. Show the value from `on_change` and do work that should
/// not run for every intermediate position, such as writing to a device,
/// from `on_commit`. A caller that declines or adjusts a request in
/// `on_change` writes the value it kept instead of the one the commit
/// carries.
///
/// # Range and steps
///
/// [`range`](Self::range) sets the two ends, 0 to 100 by default. With a
/// [`step`](Self::step) the slider only asks for values that are a whole
/// number of steps above the start of the range; choose the range so that
/// its end is one of them, or the end cannot be reached. Without a step every
/// position is a value. A value passed in from outside is drawn where it is,
/// held within the range, even when it is not on a step.
///
/// # Behaviour
///
/// Role, value reporting, focus, pointer and touch dragging come from
/// gpui-base's slider. Pressing anywhere on the track, or above or below it
/// within the slider's height, moves the handle there, and dragging
/// continues outside it. The value label is display only. With keyboard focus, Right and
/// Up increase the value by one step and Left and Down decrease it, Page Up
/// and Page Down move by a tenth of the range rounded to whole steps, and
/// Home and End go to the ends. A slider without a step moves by a hundredth
/// of the range. A disabled slider ignores all of this, leaves the tab order
/// and is reported as disabled.
///
/// # Accessible name
///
/// The slider has no visible label of its own, so it has no name until
/// [`accessibility_label`](Self::accessibility_label) gives it one. The
/// slider reports its value, the ends of the range and the step to assistive
/// technology as numbers, so a unit belongs in the name. The text of a
/// [`value_label`](Self::value_label) is exposed beside the slider as a
/// label of its own, where the formatted value can be read.
///
/// # Panics
///
/// In a debug build, rendering a slider without an accessibility label
/// panics. Such a slider is announced as a bare number, which no test of
/// its appearance reveals.
///
/// # Appearance
///
/// The track is slimmer than the pointer target. The handle splits it into a
/// filled part and a tinted part. A fine outline keeps the unfilled range
/// visible against the surrounding surface. A dot marks the end of the
/// range, or each step with [`stops`](Self::stops). Hover and press tint the
/// track, and the handle narrows while the slider is held. These changes
/// settle at once under reduced motion and keep the same layout bounds.
///
/// # Size
///
/// The slider fills the width of its container and is as tall as the minimum
/// pointer target. It has no width of its own to fall back on, unlike a
/// control that is as wide as its label, so there is no `full_width` to ask
/// for. Its track runs from edge to edge, so it lines up with the
/// controls above and below it. The handle stops short of each edge by half
/// its width plus the focus outline, the same at both ends, so that the
/// outline of a handle at either end stays inside the slider's box.
///
/// With a [`value_label`](Self::value_label) the value is set after the
/// track in tabular numerals. The label is as wide as the wider of the
/// formatted ends of the range, so the track keeps its length while the value
/// changes. Sliders stacked in a column end their tracks at one place when
/// they are given the same
/// [`value_label_width`](Self::value_label_width).
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    value: f32,
    min: f32,
    max: f32,
    step: Option<f32>,
    stops: bool,
    disabled: bool,
    format: Option<ValueFormatter>,
    label_width: Option<Pixels>,
    accessibility_label: Option<SharedString>,
    focus_handle: Option<FocusHandle>,
    on_change: Option<ValueHandler>,
    on_commit: Option<ValueHandler>,
}

impl Slider {
    /// A slider from 0 to 100 without a step, at 0.
    ///
    /// The id keys the slider's focus, drag and animation state. It must be
    /// unique among the elements rendered within the same parent id and
    /// stable between frames; a changed id ends a drag in progress.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Slider {
            id: id.into(),
            value: 0.0,
            min: 0.0,
            max: 100.0,
            step: None,
            stops: false,
            disabled: false,
            format: None,
            label_width: None,
            accessibility_label: None,
            focus_handle: None,
            on_change: None,
            on_commit: None,
        }
    }

    /// Sets the value the slider draws. A value outside the range is drawn
    /// at the nearer end.
    pub fn value(mut self, value: f32) -> Self {
        self.value = value;
        self
    }

    /// Sets the ends of the range.
    ///
    /// Both ends must be finite and the end greater than the start. A range
    /// that is not leaves nothing to choose between: the slider is drawn at
    /// its start and behaves as a disabled one.
    pub fn range(mut self, range: RangeInclusive<f32>) -> Self {
        (self.min, self.max) = range.into_inner();
        self
    }

    /// Restricts the values the slider asks for to the start of the range
    /// plus a whole number of steps. A step that is not a positive finite
    /// number is ignored.
    pub fn step(mut self, step: f32) -> Self {
        self.step = Some(step);
        self
    }

    /// Marks every step with a dot on the track. Stops are drawn only for a
    /// slider with a [`step`](Self::step), and only while they are at least
    /// the stop spacing of the tokens apart at the slider's width. Closer
    /// together they would read as a dotted line, so only the end of the
    /// range stays marked.
    pub fn stops(mut self) -> Self {
        self.stops = true;
        self
    }

    /// Shows the value after the track, formatted by `format`.
    ///
    /// `format` receives the value and returns the text, unit included
    /// (`|level| format!("{level:.0} dB")`). It is also called with both
    /// ends of the range to size the label, so its longest result should be
    /// that of one of the ends.
    ///
    /// The label is display only: it does not respond to the pointer. It is
    /// exposed to assistive technology as a label next to the slider.
    pub fn value_label<S: Into<SharedString>>(
        mut self,
        format: impl Fn(f32) -> S + 'static,
    ) -> Self {
        self.format = Some(Rc::new(move |value| format(value).into()));
        self
    }

    /// Sets the width of the value label, in place of the width of the wider
    /// formatted end of the range.
    ///
    /// Give the sliders of one column the same width, at least that of
    /// their widest label, so that their tracks end at the same place. The
    /// value is set against the far edge of that width. It has no effect
    /// without a [`value_label`](Self::value_label).
    pub fn value_label_width(mut self, width: impl Into<Pixels>) -> Self {
        self.label_width = Some(width.into());
        self
    }

    /// Sets whether the slider ignores input. A disabled slider is dimmed,
    /// shows no hover, press or focus feedback and is skipped by Tab. It
    /// still shows its value.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets the name reported to assistive technology. Name the quantity and
    /// its unit, since the slider reports its value as a bare number. A
    /// caption shown next to the slider does not name it; repeat its words
    /// here.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Uses a caller-owned focus handle, so that the application can move
    /// focus to the slider or ask whether it has focus. Without one the
    /// slider keeps its own handle, keyed by its id.
    ///
    /// The focus outline shows while the keyboard was the last input.
    /// Focus moved through the handle after a click therefore shows no
    /// outline until a key is pressed.
    pub fn track_focus(mut self, focus_handle: &FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle.clone());
        self
    }

    /// Sets the handler for a requested value, called for every change while
    /// the pointer drags and for every keyboard or assistive-technology
    /// step. It receives a value within the range, on a step when the slider
    /// has one, that differs from the value last drawn or requested. A value
    /// that stands on the same step as the drawn one, give or take a
    /// rounding error, does not differ. It is not called while the slider is
    /// disabled.
    pub fn on_change(mut self, handler: impl Fn(&f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Sets the handler for the end of an interaction: the release of the
    /// pointer, or one keyboard or assistive-technology step.
    ///
    /// It receives the value last passed to [`on_change`](Self::on_change)
    /// and is called only after at least one such call since the last
    /// commit, so a press that changes nothing commits nothing. A held arrow
    /// key commits each repeat.
    ///
    /// The slider does not know whether the caller took the value it asked
    /// for: a keyboard step is requested and committed in one go, before the
    /// caller can answer by rendering. A caller that declines or adjusts
    /// requests therefore acts on its own value here, not on the argument.
    ///
    /// An interaction that ends because the slider is disabled while it is
    /// held commits nothing.
    pub fn on_commit(mut self, handler: impl Fn(&f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_commit = Some(Rc::new(handler));
        self
    }
}

/// The values a slider can take.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scale {
    min: f32,
    max: f32,
    step: Option<f32>,
}

impl Scale {
    /// A scale from `min` to `max`. Ends that are not finite or not in order
    /// give an empty scale at `min`; a step that is not a positive finite
    /// number gives a continuous one.
    fn new(min: f32, max: f32, step: Option<f32>) -> Self {
        let step = step.filter(|step| step.is_finite() && *step > 0.0);
        if min.is_finite() && max.is_finite() && min < max {
            Scale { min, max, step }
        } else {
            let min = if min.is_finite() { min } else { 0.0 };
            Scale { min, max: min, step: None }
        }
    }

    /// Whether the scale has no two values to choose between.
    fn is_empty(&self) -> bool {
        self.max <= self.min
    }

    fn span(&self) -> f32 {
        self.max - self.min
    }

    /// `value` held within the scale. A value that is not a number is the
    /// start.
    fn clamp(&self, value: f32) -> f32 {
        if value.is_nan() { self.min } else { value.clamp(self.min, self.max) }
    }

    /// The number of whole steps between the ends.
    fn step_count(&self, step: f32) -> f32 {
        // The quotient of two decimal fractions can fall just short of the
        // whole number it stands for (0.3 / 0.1), which must not lose a step.
        (self.span() / step + 1e-3).floor()
    }

    /// The value the slider asks for in place of `value`: the nearest whole
    /// number of steps above the start that is still within the scale, or
    /// `value` itself within the scale when there is no step.
    fn snap(&self, value: f32) -> f32 {
        let value = self.clamp(value);
        let Some(step) = self.step else {
            return value;
        };
        let index = ((value - self.min) / step).round().min(self.step_count(step));
        (self.min + index * step).min(self.max)
    }

    /// Where `value` is between the ends, from 0 to 1.
    fn fraction(&self, value: f32) -> f32 {
        if self.is_empty() { 0.0 } else { (self.clamp(value) - self.min) / self.span() }
    }

    /// The distance an arrow key moves.
    fn small_step(&self) -> f32 {
        self.step.unwrap_or(self.span() / CONTINUOUS_STEPS)
    }

    /// The distance Page Up and Page Down move: a tenth of the scale, as a
    /// whole number of steps and at least one.
    fn large_step(&self) -> f32 {
        let tenth = self.span() / LARGE_STEPS;
        match self.step {
            Some(step) => step * (tenth / step).round().max(1.0),
            None => tenth,
        }
    }

    /// How far from a step a value of this scale may be and still count as
    /// on it, in steps: [`STEP_TOLERANCE`], or the resolution of `f32` at the
    /// scale's magnitude where that is coarser.
    fn tolerance(&self, step: f32) -> f32 {
        let magnitude = self.min.abs().max(self.max.abs());
        (8.0 * f32::EPSILON * magnitude / step).clamp(STEP_TOLERANCE, 0.25)
    }

    /// Whether the slider treats `a` and `b` as one value: on a scale with a
    /// step, when they stand on the same step; otherwise when they are
    /// equal.
    fn same(&self, a: f32, b: f32) -> bool {
        match self.step {
            Some(step) => ((a - b) / step).abs() < self.tolerance(step),
            None => a == b,
        }
    }

    /// The value a key moves `value` to, or `value` itself when the key has
    /// nowhere to go.
    ///
    /// On a scale with a step the destination is worked out in whole steps,
    /// so that a value which is on a step only approximately still moves by
    /// one step, and a value between two steps goes to the next step in the
    /// direction of the key, not one further. An increase never returns less
    /// than `value` and a decrease never more: above the last step of a
    /// scale whose end is not on a step there is nothing to increase to.
    fn moved(&self, value: f32, movement: Movement) -> f32 {
        let value = self.clamp(value);
        if self.is_empty() {
            return value;
        }
        let Some(step) = self.step else {
            return match movement {
                Movement::Increase => self.clamp(value + self.small_step()),
                Movement::Decrease => self.clamp(value - self.small_step()),
                Movement::LargeIncrease => self.clamp(value + self.large_step()),
                Movement::LargeDecrease => self.clamp(value - self.large_step()),
                Movement::Start => self.min,
                Movement::End => self.max,
            };
        };
        let count = self.step_count(step);
        let position = (value - self.min) / step;
        let nearest = position.round();
        let on_step = (position - nearest).abs() < self.tolerance(step);
        let large = (self.large_step() / step).round();
        let index = match movement {
            Movement::Increase if on_step => nearest + 1.0,
            Movement::Decrease if on_step => nearest - 1.0,
            Movement::Increase => position.ceil(),
            Movement::Decrease => position.floor(),
            Movement::LargeIncrease => (position + large).round(),
            Movement::LargeDecrease => (position - large).round(),
            Movement::Start => 0.0,
            Movement::End => count,
        }
        .clamp(0.0, count);
        if on_step && index == nearest {
            return value;
        }
        let moved = (self.min + index * step).min(self.max);
        match movement {
            Movement::Increase | Movement::LargeIncrease | Movement::End => moved.max(value),
            Movement::Decrease | Movement::LargeDecrease | Movement::Start => moved.min(value),
        }
    }

    /// Where the steps are between the ends, each from 0 to 1, when the
    /// handle travels `travel` pixels and stops need `spacing` pixels
    /// between them. Empty for a scale without a step and for steps that are
    /// closer than that.
    fn stops(&self, travel: f32, spacing: f32) -> Vec<f32> {
        let Some(step) = self.step else {
            return Vec::new();
        };
        let count = self.step_count(step);
        if count < 1.0 || travel / count < spacing {
            return Vec::new();
        }
        (0..=count as usize).map(|index| (index as f32 * step / self.span()).min(1.0)).collect()
    }

    /// Where the highest value the slider asks for is between the ends, from
    /// 0 to 1: the end of the scale, or its last step when the end is not on
    /// one. `None` for an empty scale, which has no end to mark.
    fn end_stop(&self) -> Option<f32> {
        (!self.is_empty()).then(|| self.fraction(self.snap(self.max)))
    }

    /// The stops to draw: every step when `all` is set and they fit, and
    /// otherwise the end of the range alone.
    fn marks(&self, all: bool, travel: f32, spacing: f32) -> Vec<f32> {
        let stops = if all { self.stops(travel, spacing) } else { Vec::new() };
        if stops.is_empty() { self.end_stop().into_iter().collect() } else { stops }
    }
}

/// What a key asks a slider to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Movement {
    Decrease,
    Increase,
    LargeDecrease,
    LargeIncrease,
    Start,
    End,
}

impl Movement {
    /// The movement a key stands for, by its keymap name.
    fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "left" | "down" => Movement::Decrease,
            "right" | "up" => Movement::Increase,
            "pagedown" => Movement::LargeDecrease,
            "pageup" => Movement::LargeIncrease,
            "home" => Movement::Start,
            "end" => Movement::End,
            _ => return None,
        })
    }
}

/// The distance between an edge of the slider and the handle's centre at
/// that end of its travel: half the handle plus its focus outline, so that
/// the outline of a handle at either end stays inside the slider.
fn inset(controls: &ControlTokens, tokens: &SliderTokens) -> f32 {
    tokens.handle_width / 2.0 + controls.focus_outline_offset + controls.focus_outline_width
}

/// The space between the handle and the track on either side. The focus
/// outline fills the resting gap exactly, so while it shows the track stands
/// back by the outline's own width and the two do not run together.
fn gap(controls: &ControlTokens, tokens: &SliderTokens, focus_visible: bool) -> f32 {
    if focus_visible { tokens.handle_gap + controls.focus_outline_width } else { tokens.handle_gap }
}

/// Where the parts of a slider are along its width, measured from its left
/// edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    /// Centre of the handle.
    center: f32,
    /// Width of the handle.
    handle: f32,
    /// Right end of the filled part of the track, which starts at 0.
    filled_end: f32,
    /// Left end of the tinted part of the track, which ends at the width.
    tinted_start: f32,
    /// How far the handle's centre moves from one end of the scale to the
    /// other.
    travel: f32,
}

impl Layout {
    /// The layout of a slider `width` wide with its handle at `fraction` of
    /// its travel and narrowed by `press` towards its held width, with `gap`
    /// between the handle and the track on either side.
    ///
    /// `press` comes from a spring that may pass its targets and is not
    /// clamped; the handle keeps a width regardless. The track ends follow
    /// the handle so that the gap on either side stays the same.
    fn new(
        tokens: &SliderTokens,
        inset: f32,
        width: f32,
        fraction: f32,
        press: f32,
        gap: f32,
    ) -> Self {
        let travel = (width - 2.0 * inset).max(0.0);
        let center = inset + travel * fraction.clamp(0.0, 1.0);
        let handle = motion::lerp(tokens.handle_width, tokens.handle_pressed_width, press)
            .max(tokens.handle_pressed_width / 2.0);
        let clearance = handle / 2.0 + gap;
        // A part of the track too short to show both of its inner corners
        // would read as a stray line beside the handle, so it is left out.
        let shortest = 2.0 * tokens.inner_radius;
        let (filled_end, tinted_start) = (center - clearance, center + clearance);
        Layout {
            center,
            handle,
            filled_end: if filled_end < shortest { 0.0 } else { filled_end },
            tinted_start: if width - tinted_start < shortest { width } else { tinted_start },
            travel,
        }
    }

    /// The position of the stop at `fraction` of the travel, unless the
    /// handle or the gap around it is in the way.
    fn stop(&self, tokens: &SliderTokens, inset: f32, fraction: f32) -> Option<f32> {
        let position = inset + self.travel * fraction;
        // A dot keeps half its width between itself and the end of the
        // track it is on, as it does above and below.
        let reach = tokens.stop_size;
        let clear = position + reach <= self.filled_end || position - reach >= self.tinted_start;
        clear.then_some(position)
    }
}

/// What the slider's listeners share with its render: the handlers of the
/// latest render and the value they continue from.
///
/// Listeners outlive the render that registered them, and gpui-base reports
/// pointer input through an event subscription that is created once. Both
/// read the handlers from here, so they always call the ones the caller
/// passed last.
struct Shared {
    scale: Cell<Scale>,
    /// The value drawn by the latest render, or requested since.
    value: Cell<f32>,
    /// The value last requested, while no commit has followed it.
    pending: Cell<Option<f32>>,
    /// Whether a touch that started on the slider is still down.
    touched: Cell<bool>,
    on_change: RefCell<Option<ValueHandler>>,
    on_commit: RefCell<Option<ValueHandler>>,
}

impl Shared {
    /// Asks the caller for `value`, unless it is the value the slider
    /// already has.
    fn request(&self, value: f32, window: &mut Window, cx: &mut App) {
        let scale = self.scale.get();
        let value = scale.snap(value);
        if scale.same(value, self.value.get()) {
            return;
        }
        self.value.set(value);
        self.pending.set(Some(value));
        let handler = self.on_change.borrow().clone();
        if let Some(handler) = handler {
            handler(&value, window, cx);
        }
    }

    /// Reports the end of an interaction with the value it last requested,
    /// if it requested any.
    fn commit(&self, window: &mut Window, cx: &mut App) {
        let Some(value) = self.pending.take() else {
            return;
        };
        let handler = self.on_commit.borrow().clone();
        if let Some(handler) = handler {
            handler(&value, window, cx);
        }
    }

    /// Ends an interaction without reporting it, as when the slider is
    /// disabled while it is held: its handlers are not called from then on.
    fn abandon(&self) {
        self.pending.set(None);
        self.touched.set(false);
    }
}

/// The retained link between gpui-base's slider state and the handlers.
struct Link {
    shared: Rc<Shared>,
    _events: Subscription,
}

impl Link {
    fn new(
        base: &Entity<SliderState>,
        pointer: &Entity<Interaction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = Rc::new(Shared {
            scale: Cell::new(Scale::new(0.0, 0.0, None)),
            value: Cell::new(0.0),
            pending: Cell::new(None),
            touched: Cell::new(false),
            on_change: RefCell::new(None),
            on_commit: RefCell::new(None),
        });
        let events = cx.subscribe_in(base, window, {
            let (shared, pointer) = (shared.clone(), pointer.clone());
            move |_, _, event: &SliderEvent, window, cx| match event {
                SliderEvent::Change(value) => {
                    shared.request(value.end(), window, cx);
                    // A change that arrives while neither a button nor a
                    // touch is held is a step taken through assistive
                    // technology, which no release will follow.
                    if !pointer.read(cx).pressed && !shared.touched.get() {
                        shared.commit(window, cx);
                    }
                }
                SliderEvent::Release(_) => shared.commit(window, cx),
            }
        });
        Link { shared, _events: events }
    }
}

/// Brings gpui-base's slider state in line with the caller's scale and
/// value. The state maps pointer positions and reports the value to
/// assistive technology; it never decides what the slider draws.
fn synchronize(base: &Entity<SliderState>, scale: Scale, value: f32, cx: &mut App) {
    // gpui-base reads a step of zero as "no step".
    let step = scale.step.unwrap_or(0.0);
    base.update(cx, |state, _| {
        let current = (state.min_value(), state.max_value(), state.step_value(), state.value());
        if current != (scale.min, scale.max, step, SliderValue::Single(value)) {
            // The state's setters notify, which would draw the frame a
            // second time; its builders do not.
            *state = std::mem::replace(state, SliderState::new())
                .min(scale.min)
                .max(scale.max)
                .step(step)
                .default_value(value);
        }
    });
}

/// Records in `shared` whether a touch that started within `bounds` is down.
///
/// A touch drag is not a button press, so the pointer state the slider
/// tracks for its feedback does not show it. Without this a touch drag
/// would look like a series of assistive-technology steps and commit each
/// one.
fn watch_touches(bounds: Bounds<Pixels>, shared: Rc<Shared>, window: &mut Window) {
    window.on_mouse_event(move |event: &TouchDragEvent, phase, _, _| {
        // gpui-base claims the drag while the event bubbles and stops it
        // there, so the touch is noted on the way down.
        if phase != DispatchPhase::Capture {
            return;
        }
        match event.phase {
            TouchPhase::Started => shared.touched.set(bounds.contains(&event.start_position)),
            TouchPhase::Moved => {}
            TouchPhase::Ended | TouchPhase::Cancelled => shared.touched.set(false),
        }
    });
}

/// The colours of a slider's parts for one frame.
#[derive(Clone, Copy)]
struct Colors {
    filled: Hsla,
    tinted: Hsla,
    track_outline: Hsla,
    handle: Hsla,
    stop_on_filled: Hsla,
    stop_on_tinted: Hsla,
}

/// Paints the track, its stops and the handle into `bounds`.
fn paint(
    bounds: Bounds<Pixels>,
    tokens: &SliderTokens,
    inset: f32,
    layout: &Layout,
    stops: &[f32],
    colors: &Colors,
    window: &mut Window,
) {
    let middle = bounds.center().y;
    let band = |from: f32, to: f32, height: f32| {
        Bounds::new(
            point(bounds.left() + px(from), middle - px(height / 2.0)),
            size(px(to - from), px(height)),
        )
    };
    let quad = |bounds: Bounds<Pixels>, corners: Corners<Pixels>, color: Hsla| {
        fill(bounds, color).corner_radii(corners.clamp_radii_for_quad_size(bounds.size))
    };
    let (outer, inner) = (px(tokens.track_height / 2.0), px(tokens.inner_radius));
    let width = f32::from(bounds.size.width);

    if layout.filled_end > 0.0 {
        let corners =
            Corners { top_left: outer, bottom_left: outer, top_right: inner, bottom_right: inner };
        window.paint_quad(quad(
            band(0.0, layout.filled_end, tokens.track_height),
            corners,
            colors.filled,
        ));
    }
    if layout.tinted_start < width {
        let corners =
            Corners { top_left: inner, bottom_left: inner, top_right: outer, bottom_right: outer };
        let track =
            quad(band(layout.tinted_start, width, tokens.track_height), corners, colors.tinted);
        window.paint_quad(track.border_widths(px(1.)).border_color(colors.track_outline));
    }
    let radius = tokens.stop_size / 2.0;
    for position in stops.iter().filter_map(|stop| layout.stop(tokens, inset, *stop)) {
        let color =
            if position < layout.center { colors.stop_on_filled } else { colors.stop_on_tinted };
        window.paint_quad(quad(
            band(position - radius, position + radius, tokens.stop_size),
            Corners::all(px(radius)),
            color,
        ));
    }
    let half = layout.handle / 2.0;
    window.paint_quad(quad(
        band(layout.center - half, layout.center + half, tokens.handle_height),
        Corners::all(px(half)),
        colors.handle,
    ));
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let palette = theme.palette();
        let controls = theme.tokens.controls;
        let tokens = theme.tokens.slider;
        let id = self.id;

        let scale = Scale::new(self.min, self.max, self.step);
        let value = scale.clamp(self.value);
        // An empty scale offers no choice, so the slider is inert.
        let disabled = self.disabled || scale.is_empty();

        let state = Interaction::track(&id, window, cx);
        let base = window
            .use_keyed_state(interaction::channel(&id, "state"), cx, |_, _| SliderState::new());
        let shared = window
            .use_keyed_state(interaction::channel(&id, "link"), cx, |window, cx| {
                Link::new(&base, &state, window, cx)
            })
            .read(cx)
            .shared
            .clone();
        synchronize(&base, scale, value, cx);
        shared.scale.set(scale);
        shared.value.set(value);
        *shared.on_change.borrow_mut() = self.on_change;
        *shared.on_commit.borrow_mut() = self.on_commit;

        let focus_handle =
            self.focus_handle.unwrap_or_else(|| interaction::focus_handle(&id, window, cx));
        let focused = focus_handle.is_focused(window);
        let focus_visible = !disabled && interaction::focus_visible(&focus_handle, window);
        let Interaction { hovered, pressed } = Interaction::current(&state, !disabled, cx);
        if disabled {
            shared.abandon();
        }
        interaction::debug_assert_named("Slider", &id, self.accessibility_label.as_ref());

        // The handle's width may pass its targets; `Layout` keeps it
        // positive. Tints have hard bounds and are sampled clamped. The
        // value itself is not animated.
        let channel = |name: &'static str| (id.clone(), name);
        let effects = motion::effects(Speed::Fast, cx);
        let press_size = motion::animate(
            channel("press-size"),
            pressed,
            motion::spatial(Speed::Fast, cx),
            window,
            cx,
        );
        let hover_progress =
            motion::animate_fraction(channel("hover"), hovered, effects, window, cx);
        let press_progress =
            motion::animate_fraction(channel("press"), pressed, effects, window, cx);

        let layer = interaction::state_layer_opacity(hover_progress, press_progress, cx);
        let colors = Colors {
            filled: interaction::state_layer(palette.accent, palette.on_accent, layer),
            tinted: interaction::state_layer(
                palette.on_surface.opacity(controls.track_tint),
                palette.on_surface,
                layer,
            ),
            handle: palette.accent,
            track_outline: palette.on_surface_muted,
            stop_on_filled: palette.on_accent,
            stop_on_tinted: palette.on_surface,
        };

        let inset = inset(&controls, &tokens);
        let gap = gap(&controls, &tokens, focus_visible);
        let fraction = scale.fraction(value);
        let show_stops = self.stops;
        let anchor = Anchor::default();
        let parts = canvas(
            {
                let anchor = anchor.clone();
                move |bounds: Bounds<Pixels>, _, _| {
                    let width = f32::from(bounds.size.width);
                    let layout = Layout::new(&tokens, inset, width, fraction, press_size, gap);
                    // The focus outline surrounds the handle at its resting
                    // width, wherever the handle is.
                    anchor.record(Bounds::centered_at(
                        point(bounds.left() + px(layout.center), bounds.center().y),
                        size(px(tokens.handle_width), px(tokens.handle_height)),
                    ));
                    layout
                }
            },
            {
                let shared = shared.clone();
                move |bounds, layout, window, _| {
                    if !disabled {
                        watch_touches(bounds, shared, window);
                    }
                    let stops = scale.marks(show_stops, layout.travel, tokens.stop_spacing);
                    paint(bounds, &tokens, inset, &layout, &stops, &colors, window);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        // gpui-base maps a pointer position to a value across the bounds of
        // the indicator, which therefore spans the handle's travel and not
        // the whole track.
        let track = gpui_base::SliderTrack::new(&base)
            .disabled(disabled)
            .relative()
            .size_full()
            .child(
                gpui_base::SliderIndicator::new(&base)
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(inset))
                    .right(px(inset)),
            )
            .child(parts)
            .when(focus_visible, |track| {
                track.child(
                    interaction::focus_outline(
                        Some(px(tokens.handle_width)),
                        px(tokens.handle_height),
                        cx,
                    )
                    .around(&anchor),
                )
            });

        let on_key_down = {
            let shared = shared.clone();
            move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let Some(movement) = Movement::from_key(event.keystroke.key.as_str()) else {
                    return;
                };
                // The key belongs to the slider even at the end of its
                // range; it must not scroll a parent.
                cx.stop_propagation();
                let current = shared.value.get();
                let next = shared.scale.get().moved(current, movement);
                // A key with nowhere to go returns the value as it is, which
                // need not be on a step and must not be snapped to one.
                if next != current {
                    shared.request(next, window, cx);
                    shared.commit(window, cx);
                }
            }
        };

        // gpui-base's slider takes neither key nor hover listeners, so the
        // element around it carries them. Keys reach it because the focused
        // slider is its descendant.
        let control = div()
            .id("control")
            .flex_1()
            .min_w(px(tokens.min_width))
            .h(px(controls.min_target))
            .when(!disabled, |control| {
                control.cursor_pointer().observe_interaction(&state).on_key_down(on_key_down)
            })
            .child(
                gpui_base::Slider::new(&base)
                    .disabled(disabled)
                    // A slider disabled while it has focus keeps its place
                    // in the focus path, so that Tab can still leave it.
                    .when(!disabled || focused, |slider| {
                        slider.track_focus(&focus_handle.tab_index(0).tab_stop(!disabled))
                    })
                    .when_some(self.accessibility_label, |slider, label| {
                        slider.accessibility_label(label)
                    })
                    .size_full()
                    .child(track),
            );

        let label = self.format.map(|format| {
            // The formatted ends take no height and are clipped away; they
            // only make the column as wide as the widest value.
            let reserve = |value: f32| {
                div().h_0().overflow_hidden().child(Text::body(format(value)).tabular())
            };
            // The slider reports a bare number; the formatted value is
            // exposed as a label of its own beside it.
            let shown = Text::body(format(value)).tabular().id("value");
            let column = div().flex().flex_col().items_end().flex_none().child(shown);
            match self.label_width {
                Some(width) => column.w(width),
                None => column.child(reserve(scale.min)).child(reserve(scale.max)),
            }
        });

        div()
            .id(id)
            .flex()
            .items_center()
            .gap(theme.space(Space::Medium))
            .w_full()
            .text_color(palette.on_surface)
            .disabled_appearance(disabled, cx)
            .child(control)
            .children(label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Probe, Stage, measured, probe};
    use bluebabel_ui_tokens::Tokens;
    use gpui::{Render, Role, TestAppContext};

    const TOKENS: SliderTokens = Tokens::DEFAULT.slider;
    const CONTROLS: ControlTokens = Tokens::DEFAULT.controls;

    fn percent() -> Scale {
        Scale::new(0.0, 100.0, None)
    }

    fn levels() -> Scale {
        Scale::new(0.0, 20.0, Some(1.0))
    }

    #[test]
    fn values_are_held_within_the_scale() {
        let scale = Scale::new(-10.0, 10.0, None);
        assert_eq!(scale.clamp(-25.0), -10.0);
        assert_eq!(scale.clamp(3.5), 3.5);
        assert_eq!(scale.clamp(f32::INFINITY), 10.0);
        assert_eq!(scale.clamp(f32::NAN), -10.0);
        assert_eq!(scale.snap(42.0), 10.0);
        assert_eq!(scale.snap(3.5), 3.5);
    }

    #[test]
    fn a_value_maps_to_its_place_between_the_ends() {
        let scale = Scale::new(-10.0, 10.0, None);
        assert_eq!(scale.fraction(-10.0), 0.0);
        assert_eq!(scale.fraction(0.0), 0.5);
        assert_eq!(scale.fraction(10.0), 1.0);
        assert_eq!(scale.fraction(-40.0), 0.0);
        assert_eq!(scale.fraction(40.0), 1.0);
        assert_eq!(scale.fraction(f32::NAN), 0.0);
    }

    #[test]
    fn steps_count_from_the_start_of_the_scale() {
        // 3, 8, 13, ... and not multiples of five.
        let scale = Scale::new(3.0, 23.0, Some(5.0));
        assert_eq!(scale.snap(9.4), 8.0);
        assert_eq!(scale.snap(11.0), 13.0);
        assert_eq!(scale.snap(22.0), 23.0);
        assert_eq!(scale.snap(-4.0), 3.0);
    }

    #[test]
    fn an_end_that_is_not_on_a_step_is_never_asked_for() {
        let scale = Scale::new(0.0, 10.0, Some(3.0));
        assert_eq!(scale.snap(10.0), 9.0);
        assert_eq!(scale.snap(9.9), 9.0);
        assert_eq!(scale.moved(9.0, Movement::Increase), 9.0);
        assert_eq!(scale.moved(4.0, Movement::End), 9.0);
    }

    #[test]
    fn an_increase_never_lowers_the_value_and_a_decrease_never_raises_it() {
        // Above the last step of a scale whose end is not on a step there
        // is nothing to increase to.
        let scale = Scale::new(0.0, 10.0, Some(3.0));
        for value in [10.0, 9.6, 9.2] {
            assert_eq!(scale.moved(value, Movement::Increase), value);
            assert_eq!(scale.moved(value, Movement::LargeIncrease), value);
            assert_eq!(scale.moved(value, Movement::End), value);
            assert_eq!(scale.moved(value, Movement::Decrease), 9.0);
        }
        for scale in [scale, levels(), Scale::new(-12.0, 12.0, Some(0.1)), percent()] {
            for index in 0..=200 {
                let value = scale.min + scale.span() * index as f32 / 200.0;
                for up in [Movement::Increase, Movement::LargeIncrease] {
                    assert!(scale.moved(value, up) >= value, "{scale:?} {value}");
                }
                for down in [Movement::Decrease, Movement::LargeDecrease] {
                    assert!(scale.moved(value, down) <= value, "{scale:?} {value}");
                }
            }
        }
    }

    #[test]
    fn a_value_on_a_step_in_decimal_form_moves_by_one_step() {
        // A value read from a device or a preference is the decimal number,
        // which seldom equals the start plus a number of steps in `f32`.
        for (min, max, step) in [(-12.0, 12.0, 0.1), (20.0, 20_000.0, 0.1), (0.0, 1.0, 0.05)] {
            let scale = Scale::new(min, max, Some(step));
            let count = scale.step_count(step) as usize;
            let stride = (count / 2_000).max(1);
            for index in (0..=count).step_by(stride) {
                let value = (f64::from(min) + index as f64 * f64::from(step)) as f32;
                let steps = |moved: f32| (moved - value) / step;
                let up = steps(scale.moved(value, Movement::Increase));
                let down = steps(scale.moved(value, Movement::Decrease));
                let context = format!("{min}..={max} by {step} at {value}");
                if index < count {
                    assert!((up - 1.0).abs() < 0.3, "{context}: up {up}");
                } else {
                    assert_eq!(up, 0.0, "{context}");
                }
                if index > 0 {
                    assert!((down + 1.0).abs() < 0.3, "{context}: down {down}");
                } else {
                    assert_eq!(down, 0.0, "{context}");
                }
            }
        }
    }

    #[test]
    fn values_on_one_step_are_the_same_value() {
        let scale = Scale::new(-12.0, 12.0, Some(0.1));
        let decimal = -3.9_f32;
        let on_grid = scale.snap(decimal);
        assert!(scale.same(decimal, on_grid));
        assert!(!scale.same(decimal, on_grid + 0.1));
        // Without a step only equal values are the same.
        assert!(percent().same(42.5, 42.5));
        assert!(!percent().same(42.5, 42.500_004));
    }

    #[test]
    fn decimal_steps_keep_their_last_step() {
        let scale = Scale::new(0.0, 0.3, Some(0.1));
        assert_eq!(scale.step_count(0.1), 3.0);
        assert!((scale.snap(0.3) - 0.3).abs() < 1e-6);
        assert!(scale.snap(0.3) <= 0.3);
        assert!((scale.snap(0.26) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn a_step_that_is_not_a_positive_number_is_no_step() {
        for step in [0.0, -5.0, f32::NAN, f32::INFINITY] {
            let scale = Scale::new(0.0, 100.0, Some(step));
            assert_eq!(scale.step, None);
            assert_eq!(scale.snap(42.5), 42.5);
        }
    }

    #[test]
    fn ends_out_of_order_leave_an_empty_scale() {
        for (min, max) in [(5.0, 5.0), (9.0, 2.0), (0.0, f32::NAN), (0.0, f32::INFINITY)] {
            let scale = Scale::new(min, max, Some(1.0));
            assert!(scale.is_empty(), "{min}..={max}");
            assert_eq!(scale.fraction(7.0), 0.0);
            assert_eq!(scale.snap(7.0), min);
            assert_eq!(scale.moved(7.0, Movement::Increase), min);
        }
        assert_eq!(Scale::new(f32::NAN, 4.0, None).min, 0.0);
        assert!(!percent().is_empty());
    }

    #[test]
    fn arrow_keys_move_by_one_step() {
        let scale = levels();
        assert_eq!(scale.moved(7.0, Movement::Increase), 8.0);
        assert_eq!(scale.moved(7.0, Movement::Decrease), 6.0);
        assert_eq!(scale.moved(20.0, Movement::Increase), 20.0);
        assert_eq!(scale.moved(0.0, Movement::Decrease), 0.0);
        // Without a step, a hundredth of the scale.
        let scale = Scale::new(0.0, 50.0, None);
        assert_eq!(scale.moved(10.0, Movement::Increase), 10.5);
        assert_eq!(scale.moved(10.0, Movement::Decrease), 9.5);
        assert_eq!(scale.moved(49.8, Movement::Increase), 50.0);
    }

    #[test]
    fn a_value_between_steps_moves_to_the_next_step_in_the_key_direction() {
        let scale = levels();
        assert_eq!(scale.moved(7.3, Movement::Increase), 8.0);
        assert_eq!(scale.moved(7.3, Movement::Decrease), 7.0);
        assert_eq!(scale.moved(7.7, Movement::Increase), 8.0);
        assert_eq!(scale.moved(7.7, Movement::Decrease), 7.0);
    }

    #[test]
    fn page_keys_move_by_a_tenth_of_the_scale_in_whole_steps() {
        assert_eq!(levels().large_step(), 2.0);
        assert_eq!(levels().moved(7.0, Movement::LargeIncrease), 9.0);
        assert_eq!(levels().moved(1.0, Movement::LargeDecrease), 0.0);
        assert_eq!(percent().moved(35.0, Movement::LargeIncrease), 45.0);
        assert_eq!(percent().moved(95.0, Movement::LargeIncrease), 100.0);
        // A scale of few steps still moves by one.
        let coarse = Scale::new(0.0, 4.0, Some(1.0));
        assert_eq!(coarse.large_step(), 1.0);
        // 25 steps of 4: a tenth is 10, which is 2.5 steps, rounded to 3.
        assert_eq!(Scale::new(0.0, 100.0, Some(4.0)).large_step(), 12.0);
    }

    #[test]
    fn home_and_end_go_to_the_ends() {
        assert_eq!(levels().moved(7.0, Movement::Start), 0.0);
        assert_eq!(levels().moved(7.0, Movement::End), 20.0);
        let scale = Scale::new(-12.0, 12.0, Some(0.5));
        assert_eq!(scale.moved(1.5, Movement::Start), -12.0);
        assert_eq!(scale.moved(1.5, Movement::End), 12.0);
    }

    #[test]
    fn keys_map_to_movements() {
        for (key, movement) in [
            ("left", Movement::Decrease),
            ("down", Movement::Decrease),
            ("right", Movement::Increase),
            ("up", Movement::Increase),
            ("pagedown", Movement::LargeDecrease),
            ("pageup", Movement::LargeIncrease),
            ("home", Movement::Start),
            ("end", Movement::End),
        ] {
            assert_eq!(Movement::from_key(key), Some(movement), "{key}");
        }
        for key in ["tab", "space", "enter", "a", "escape"] {
            assert_eq!(Movement::from_key(key), None, "{key}");
        }
    }

    #[test]
    fn stops_mark_every_step_while_they_fit() {
        let spacing = TOKENS.stop_spacing;
        let stops = Scale::new(0.0, 4.0, Some(1.0)).stops(284.0, spacing);
        assert_eq!(stops, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(levels().stops(20.0 * spacing, spacing).len(), 21);
        // One pixel less and the dots would stand closer than the spacing.
        assert!(levels().stops(20.0 * spacing - 1.0, spacing).is_empty());
        // A hundred steps in the same width would run together.
        assert!(Scale::new(0.0, 100.0, Some(1.0)).stops(284.0, spacing).is_empty());
        assert!(percent().stops(284.0, spacing).is_empty());
        // The last stop of a scale whose end is not on a step lies before
        // the end.
        let stops = Scale::new(0.0, 10.0, Some(3.0)).stops(284.0, spacing);
        assert_eq!(stops.len(), 4);
        assert!((stops[3] - 0.9).abs() < 1e-6);
    }

    #[test]
    fn the_end_of_the_range_is_always_marked() {
        let spacing = TOKENS.stop_spacing;
        // Without stops, and with stops that are too close to draw.
        assert_eq!(percent().marks(false, 284.0, spacing), vec![1.0]);
        assert_eq!(levels().marks(false, 284.0, spacing), vec![1.0]);
        assert_eq!(Scale::new(0.0, 100.0, Some(1.0)).marks(true, 284.0, spacing), vec![1.0]);
        // Stops that fit include the end already.
        assert_eq!(Scale::new(0.0, 4.0, Some(1.0)).marks(true, 284.0, spacing).len(), 5);
        // The mark stands on the last value that can be chosen.
        let marks = Scale::new(0.0, 10.0, Some(3.0)).marks(false, 284.0, spacing);
        assert_eq!(marks.len(), 1);
        assert!((marks[0] - 0.9).abs() < 1e-6);
        // An empty scale has no end.
        assert!(Scale::new(5.0, 5.0, None).marks(true, 284.0, spacing).is_empty());
    }

    fn layout(width: f32, fraction: f32, press: f32) -> Layout {
        let gap = gap(&CONTROLS, &TOKENS, false);
        Layout::new(&TOKENS, inset(&CONTROLS, &TOKENS), width, fraction, press, gap)
    }

    #[test]
    fn the_track_stands_clear_of_a_visible_focus_outline() {
        let inset = inset(&CONTROLS, &TOKENS);
        let outline = CONTROLS.focus_outline_offset + CONTROLS.focus_outline_width;
        let gap = gap(&CONTROLS, &TOKENS, true);
        let focused = Layout::new(&TOKENS, inset, 300.0, 0.5, 0.0, gap);
        let outline_edge = TOKENS.handle_width / 2.0 + outline;
        assert!(focused.filled_end < focused.center - outline_edge);
        assert!(focused.tinted_start > focused.center + outline_edge);
        // Without the outline the track comes as close as the tokens say.
        assert_eq!(layout(300.0, 0.5, 0.0).tinted_start - 152.0, TOKENS.handle_gap);
    }

    #[test]
    fn the_handle_keeps_its_focus_outline_inside_the_slider_at_both_ends() {
        let inset = inset(&CONTROLS, &TOKENS);
        let outline = CONTROLS.focus_outline_offset + CONTROLS.focus_outline_width;
        let (start, end) = (layout(300.0, 0.0, 0.0), layout(300.0, 1.0, 0.0));
        assert_eq!(start.center - TOKENS.handle_width / 2.0 - outline, 0.0);
        assert_eq!(end.center + TOKENS.handle_width / 2.0 + outline, 300.0);
        // The space is the same at both ends.
        assert_eq!(start.center, 300.0 - end.center);
        assert_eq!(start.travel, 300.0 - 2.0 * inset);
        assert_eq!(layout(300.0, 0.5, 0.0).center, 150.0);
    }

    #[test]
    fn the_track_runs_from_edge_to_edge_around_the_handle() {
        let middle = layout(300.0, 0.5, 0.0);
        let clearance = TOKENS.handle_width / 2.0 + TOKENS.handle_gap;
        assert_eq!(middle.filled_end, 150.0 - clearance);
        assert_eq!(middle.tinted_start, 150.0 + clearance);
        // At an end the part beyond the handle has no width left.
        assert_eq!(layout(300.0, 0.0, 0.0).filled_end, 0.0);
        assert_eq!(layout(300.0, 1.0, 0.0).tinted_start, 300.0);
        // Near an end it is left out until it is long enough to have a shape.
        let shortest = 2.0 * TOKENS.inner_radius;
        let travel = layout(300.0, 0.0, 0.0).travel;
        assert_eq!(layout(300.0, (shortest - 1.0) / travel, 0.0).filled_end, 0.0);
        assert_eq!(layout(300.0, (shortest + 1.0) / travel, 0.0).filled_end, shortest + 1.0);
        assert_eq!(layout(300.0, 1.0 - (shortest - 1.0) / travel, 0.0).tinted_start, 300.0);
        for step in 0..=20 {
            let layout = layout(300.0, step as f32 / 20.0, 0.0);
            assert!(0.0 <= layout.filled_end && layout.filled_end < layout.center);
            assert!(layout.center < layout.tinted_start && layout.tinted_start <= 300.0);
        }
    }

    #[test]
    fn the_handle_narrows_in_place_while_held_and_never_vanishes() {
        let (rest, held) = (layout(300.0, 0.4, 0.0), layout(300.0, 0.4, 1.0));
        assert_eq!(rest.handle, TOKENS.handle_width);
        assert_eq!(held.handle, TOKENS.handle_pressed_width);
        assert_eq!(rest.center, held.center);
        // The gap between handle and track is the same held and at rest.
        assert_eq!(held.center - held.handle / 2.0 - held.filled_end, TOKENS.handle_gap);
        assert_eq!(rest.center - rest.handle / 2.0 - rest.filled_end, TOKENS.handle_gap);
        for press in [-0.5, 1.0, 1.2, 3.0, 40.0] {
            assert!(layout(300.0, 0.4, press).handle > 0.0, "{press}");
        }
    }

    #[test]
    fn a_fraction_out_of_range_or_a_narrow_slider_keeps_the_parts_inside() {
        for (width, fraction) in [(300.0, -0.5), (300.0, 1.5), (10.0, 0.5), (0.0, 0.0)] {
            let layout = layout(width, fraction, 0.0);
            assert!(layout.travel >= 0.0);
            assert!(layout.filled_end >= 0.0 && layout.tinted_start <= width, "{layout:?}");
        }
        assert_eq!(layout(300.0, 1.5, 0.0), layout(300.0, 1.0, 0.0));
    }

    #[test]
    fn stops_give_way_to_the_handle() {
        let inset = inset(&CONTROLS, &TOKENS);
        let layout = layout(300.0, 0.5, 0.0);
        assert_eq!(layout.stop(&TOKENS, inset, 0.0), Some(inset));
        assert_eq!(layout.stop(&TOKENS, inset, 1.0), Some(300.0 - inset));
        // The stop of the current value is under the handle.
        assert_eq!(layout.stop(&TOKENS, inset, 0.5), None);
        // One whose dot would touch the end of the track is hidden as well.
        let clearance = TOKENS.handle_width / 2.0 + TOKENS.handle_gap;
        let beside = |distance: f32| layout.stop(&TOKENS, inset, 0.5 + distance / layout.travel);
        assert_eq!(beside(clearance + TOKENS.stop_size - 0.5), None);
        assert!(beside(clearance + TOKENS.stop_size + 0.5).is_some());
        assert_eq!(beside(-(clearance + TOKENS.stop_size - 0.5)), None);
        assert!(beside(-(clearance + TOKENS.stop_size + 0.5)).is_some());
    }

    struct Harness {
        focus: FocusHandle,
        value: f32,
        /// Whether a requested change is applied, as a caller normally does.
        accepts: bool,
        changes: Vec<f32>,
        commits: Vec<f32>,
        range: RangeInclusive<f32>,
        step: Option<f32>,
        disabled: bool,
        labelled: bool,
        label_width: Option<f32>,
        slider: Probe,
        neighbour: Probe,
    }

    const WIDTH: f32 = 300.0;

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let slider = Slider::new("level")
                .accessibility_label("Ambient sound level")
                .range(self.range.clone())
                .value(self.value)
                .disabled(self.disabled)
                .stops()
                .when_some(self.step, |slider, step| slider.step(step))
                .when(self.labelled || self.label_width.is_some(), |slider| {
                    slider.value_label(|value| format!("{value:.0} dB"))
                })
                .when_some(self.label_width, |slider, width| slider.value_label_width(px(width)))
                .on_change(cx.listener(|harness, value: &f32, _, cx| {
                    harness.changes.push(*value);
                    if harness.accepts {
                        harness.value = *value;
                    }
                    cx.notify();
                }))
                .on_commit(cx.listener(|harness, value: &f32, _, cx| {
                    harness.commits.push(*value);
                    cx.notify();
                }));
            div().track_focus(&self.focus).flex().items_start().child(
                div()
                    .flex()
                    .child(div().relative().w(px(WIDTH)).child(probe(&self.slider)).child(slider))
                    .child(div().relative().size(px(20.)).child(probe(&self.neighbour))),
            )
        }
    }

    fn open(cx: &mut TestAppContext, set_up: impl FnOnce(&mut Harness)) -> Stage<'_, Harness> {
        Stage::open(cx, |focus| {
            let mut harness = Harness {
                focus,
                value: 0.0,
                accepts: true,
                changes: Vec::new(),
                commits: Vec::new(),
                range: 0.0..=100.0,
                step: Some(1.0),
                disabled: false,
                labelled: false,
                label_width: None,
                slider: Probe::default(),
                neighbour: Probe::default(),
            };
            set_up(&mut harness);
            harness
        })
    }

    /// The point on the slider where the handle stands at `fraction` of its
    /// travel.
    fn at(stage: &mut Stage<'_, Harness>, fraction: f32) -> gpui::Point<Pixels> {
        let slider = stage.read(|harness| measured(&harness.slider));
        let inset = inset(&CONTROLS, &TOKENS);
        let travel = f32::from(slider.size.width) - 2.0 * inset;
        point(slider.left() + px(inset + travel * fraction), slider.center().y)
    }

    /// Presses at `fraction` of the travel and moves far enough for GPUI to
    /// treat the gesture as a drag. That first movement starts the drag and
    /// reports no position of its own.
    fn begin_drag(stage: &mut Stage<'_, Harness>, fraction: f32) {
        let start = at(stage, fraction);
        stage.press(start);
        stage.draw();
        stage.drag(point(start.x, start.y + px(3.)));
    }

    fn record(stage: &mut Stage<'_, Harness>) -> (f32, Vec<f32>, Vec<f32>) {
        stage.read(|harness| (harness.value, harness.changes.clone(), harness.commits.clone()))
    }

    #[gpui::test]
    fn a_press_asks_for_the_value_under_the_pointer_and_release_commits_it(
        cx: &mut TestAppContext,
    ) {
        let mut stage = open(cx, |_| {});
        let position = at(&mut stage, 0.4);
        stage.press(position);
        stage.draw();
        // The value is there with the press, before any frame has passed.
        assert_eq!(record(&mut stage), (40.0, vec![40.0], vec![]));
        stage.release(position);
        assert_eq!(record(&mut stage), (40.0, vec![40.0], vec![40.0]));
    }

    #[gpui::test]
    fn a_drag_changes_continuously_and_commits_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        begin_drag(&mut stage, 0.2);
        for fraction in [0.3, 0.5, 0.75] {
            let position = at(&mut stage, fraction);
            stage.drag(position);
        }
        assert_eq!(record(&mut stage), (75.0, vec![20.0, 30.0, 50.0, 75.0], vec![]));
        let end = at(&mut stage, 0.75);
        stage.release(end);
        assert_eq!(record(&mut stage).2, vec![75.0]);
    }

    #[gpui::test]
    fn a_drag_past_an_end_stops_at_the_end_and_continues_outside_the_slider(
        cx: &mut TestAppContext,
    ) {
        let mut stage = open(cx, |harness| harness.value = 50.0);
        // Pressing where the handle already is asks for nothing.
        begin_drag(&mut stage, 0.5);
        assert_eq!(record(&mut stage).1, Vec::<f32>::new());
        let slider = stage.read(|harness| measured(&harness.slider));
        stage.drag(point(slider.right() + px(15.), slider.bottom() + px(60.)));
        assert_eq!(record(&mut stage).0, 100.0);
        stage.drag(point(slider.left() - px(40.), slider.bottom() + px(60.)));
        assert_eq!(record(&mut stage).0, 0.0);
        stage.release(point(slider.left() - px(40.), slider.bottom() + px(60.)));
        assert_eq!(record(&mut stage), (0.0, vec![100.0, 0.0], vec![0.0]));
    }

    #[gpui::test]
    fn a_touch_drag_changes_continuously_and_commits_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let start = at(&mut stage, 0.2);
        let touch = |stage: &mut Stage<'_, Harness>, phase, fraction| {
            let position = at(stage, fraction);
            stage.cx.simulate_event(TouchDragEvent { phase, start_position: start, position });
            stage.draw();
        };
        touch(&mut stage, TouchPhase::Started, 0.2);
        touch(&mut stage, TouchPhase::Moved, 0.5);
        touch(&mut stage, TouchPhase::Moved, 0.7);
        assert_eq!(record(&mut stage), (70.0, vec![20.0, 50.0, 70.0], vec![]));
        touch(&mut stage, TouchPhase::Ended, 0.7);
        assert_eq!(record(&mut stage).2, vec![70.0]);
    }

    #[gpui::test]
    fn a_step_from_assistive_technology_changes_and_commits(cx: &mut TestAppContext) {
        use gpui::AppContext as _;
        use std::cell::RefCell;

        // gpui-base performs an assistive technology's increment by
        // stepping its state, which reports a change and no release.
        let mut stage = open(cx, |_| {});
        let log = Rc::new(RefCell::new(Vec::new()));
        let (base, pointer, _link) = stage.cx.update(|window, cx| {
            let base = cx.new(|_| SliderState::new().step(1.0).default_value(40.0));
            let pointer = cx.new(|_| Interaction::default());
            let link = cx.new(|cx| Link::new(&base, &pointer, window, cx));
            let shared = link.read(cx).shared.clone();
            shared.scale.set(Scale::new(0.0, 100.0, Some(1.0)));
            shared.value.set(40.0);
            let record = |kind: &'static str| {
                let log = log.clone();
                let handler: ValueHandler =
                    Rc::new(move |value, _, _| log.borrow_mut().push((kind, *value)));
                Some(handler)
            };
            *shared.on_change.borrow_mut() = record("change");
            *shared.on_commit.borrow_mut() = record("commit");
            (base, pointer, link)
        });
        let step = |stage: &mut Stage<'_, Harness>, delta: f32| {
            stage.cx.update(|window, cx| {
                base.update(cx, |state, cx| state.step_thumb(false, delta, window, cx));
            });
        };
        step(&mut stage, 1.0);
        assert_eq!(*log.borrow(), [("change", 41.0), ("commit", 41.0)]);

        // While a button is held, changes wait for its release.
        log.borrow_mut().clear();
        stage.cx.update(|_, cx| pointer.update(cx, |pointer, _| pointer.pressed = true));
        step(&mut stage, 1.0);
        assert_eq!(*log.borrow(), [("change", 42.0)]);
    }

    #[gpui::test]
    fn the_space_beside_the_travel_belongs_to_the_nearer_end(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.value = 50.0);
        let slider = stage.read(|harness| measured(&harness.slider));
        stage.click(point(slider.left() + px(1.), slider.center().y));
        assert_eq!(record(&mut stage).0, 0.0);
        stage.click(point(slider.right() - px(1.), slider.center().y));
        assert_eq!(record(&mut stage).0, 100.0);
        // The target is as tall as the slider, not as the track.
        stage.click(point(slider.center().x, slider.top() + px(2.)));
        assert_eq!(record(&mut stage).0, 50.0);
    }

    #[gpui::test]
    fn a_press_that_changes_nothing_commits_nothing(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.value = 30.0);
        let position = at(&mut stage, 0.3);
        stage.click(position);
        assert_eq!(record(&mut stage), (30.0, vec![], vec![]));
    }

    #[gpui::test]
    fn pointer_values_land_on_steps(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.range = -10.0..=10.0;
            harness.step = Some(5.0);
            harness.value = -10.0;
        });
        for (fraction, value) in [(0.6, 0.0), (0.7, 5.0), (0.95, 10.0), (0.1, -10.0)] {
            let position = at(&mut stage, fraction);
            stage.click(position);
            assert_eq!(record(&mut stage).0, value, "{fraction}");
        }
        assert_eq!(record(&mut stage).2, vec![0.0, 5.0, 10.0, -10.0]);
    }

    #[gpui::test]
    fn a_slider_without_a_step_takes_every_position(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.step = None);
        let position = at(&mut stage, 0.333);
        stage.click(position);
        let value = record(&mut stage).0;
        assert!((value - 33.3).abs() < 0.2 && value.fract() != 0.0, "{value}");
    }

    #[gpui::test]
    fn the_value_stays_where_the_caller_leaves_it(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.accepts = false;
            harness.value = 10.0;
        });
        let position = at(&mut stage, 0.6);
        stage.click(position);
        // The same request is made again, because the value did not move.
        stage.click(position);
        // Each commit carries the value that was asked for, not the one the
        // caller kept.
        assert_eq!(record(&mut stage), (10.0, vec![60.0, 60.0], vec![60.0, 60.0]));
    }

    #[gpui::test]
    fn a_commit_carries_the_last_request_by_key_and_by_drag(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.accepts = false;
            harness.value = 10.0;
        });
        stage.key("tab");
        stage.key("right");
        assert_eq!(record(&mut stage), (10.0, vec![11.0], vec![11.0]));

        begin_drag(&mut stage, 0.4);
        for fraction in [0.5, 0.7] {
            let position = at(&mut stage, fraction);
            stage.drag(position);
        }
        let end = at(&mut stage, 0.7);
        stage.release(end);
        assert_eq!(record(&mut stage), (10.0, vec![11.0, 40.0, 50.0, 70.0], vec![11.0, 70.0]));
    }

    #[gpui::test]
    fn a_key_on_a_decimal_value_moves_one_step_at_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.range = -12.0..=12.0;
            harness.step = Some(0.1);
            harness.value = -3.9;
        });
        stage.key("tab");
        stage.key("right");
        let (value, changes, commits) = record(&mut stage);
        assert!((value - -3.8).abs() < 1e-4, "{value}");
        assert_eq!((changes.len(), commits.len()), (1, 1));
        // Pressing where the handle stands asks for nothing, although the
        // value is not the step's exact `f32`.
        stage.change(|harness| harness.value = -3.9);
        let position = at(&mut stage, (-3.9 + 12.0) / 24.0);
        stage.click(position);
        assert_eq!(record(&mut stage).1.len(), 1);
    }

    #[gpui::test]
    fn a_key_never_lowers_a_value_above_the_last_step(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.range = 0.0..=10.0;
            harness.step = Some(3.0);
            harness.value = 10.0;
        });
        stage.key("tab");
        for key in ["right", "up", "pageup", "end"] {
            stage.key(key);
        }
        assert_eq!(record(&mut stage), (10.0, vec![], vec![]));
        stage.key("left");
        assert_eq!(record(&mut stage), (9.0, vec![9.0], vec![9.0]));
    }

    #[gpui::test]
    fn disabling_a_held_slider_ends_the_drag_without_a_commit(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        begin_drag(&mut stage, 0.2);
        let position = at(&mut stage, 0.5);
        stage.drag(position);
        assert_eq!(record(&mut stage), (50.0, vec![20.0, 50.0], vec![]));

        stage.change(|harness| harness.disabled = true);
        stage.release(position);
        stage.settle();
        assert_eq!(record(&mut stage).2, Vec::<f32>::new());

        // Enabled again, a press that changes nothing has nothing left over
        // to commit.
        stage.change(|harness| harness.disabled = false);
        stage.click(position);
        assert_eq!(record(&mut stage), (50.0, vec![20.0, 50.0], vec![]));

        // Nor is the slider still held: with the pointer away and at rest,
        // a release elsewhere has nothing to let go of.
        let elsewhere = point(position.x, position.y + px(200.));
        stage.move_to(elsewhere);
        stage.settle();
        stage.click(elsewhere);
        assert_eq!(stage.next_frame(), 0);
    }

    #[gpui::test]
    fn the_formatted_value_is_exposed_as_a_label(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.labelled = true;
            harness.value = 12.0;
        });
        assert_eq!(stage.text_nodes(), [(Role::Label, "12 dB".to_owned())]);
        stage.change(|harness| harness.labelled = false);
        assert_eq!(stage.text_nodes(), []);
    }

    #[gpui::test]
    fn a_given_label_width_sets_where_the_track_ends(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.label_width = Some(64.0));
        let gap = Tokens::DEFAULT.spacing.medium;
        let track = stage.semantics_of(Role::Slider).bounds();
        assert_eq!(track.size.width, px(WIDTH - 64.0 - gap));
        // The width holds whatever the value is.
        stage.change(|harness| harness.value = 100.0);
        assert_eq!(stage.semantics_of(Role::Slider).bounds(), track);
    }

    #[gpui::test]
    fn tab_reaches_the_slider_and_keys_step_and_commit(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.value = 50.0);
        stage.key("tab");
        assert!(!stage.window_has_focus());
        let mut expected = Vec::new();
        for (key, value) in [
            ("right", 51.0),
            ("up", 52.0),
            ("left", 51.0),
            ("down", 50.0),
            ("pageup", 60.0),
            ("pagedown", 50.0),
            ("end", 100.0),
            ("home", 0.0),
        ] {
            stage.key(key);
            expected.push(value);
            assert_eq!(record(&mut stage).0, value, "{key}");
        }
        assert_eq!(record(&mut stage), (0.0, expected.clone(), expected));
    }

    #[gpui::test]
    fn keys_at_an_end_ask_for_nothing(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.value = 100.0);
        stage.key("tab");
        for key in ["right", "up", "pageup", "end"] {
            stage.key(key);
        }
        assert_eq!(record(&mut stage), (100.0, vec![], vec![]));
        // A key with a modifier is left to the application.
        stage.key("cmd-left");
        stage.key("shift-home");
        assert_eq!(record(&mut stage).1, Vec::<f32>::new());
    }

    #[gpui::test]
    fn keys_continue_from_the_last_request_between_frames(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.accepts = false);
        stage.key("tab");
        // Each key is drawn before the next, and the caller keeps the value
        // at 0: every key asks for the first step again.
        stage.key("right");
        stage.key("right");
        assert_eq!(record(&mut stage).1, vec![1.0, 1.0]);
    }

    #[gpui::test]
    fn a_disabled_slider_ignores_pointer_and_keyboard(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.disabled = true;
            harness.value = 20.0;
        });
        let position = at(&mut stage, 0.8);
        stage.click(position);
        stage.press(position);
        let end = at(&mut stage, 0.9);
        stage.drag(end);
        stage.release(end);
        stage.key("tab");
        assert!(stage.window_has_focus());
        stage.key("right");
        assert_eq!(record(&mut stage), (20.0, vec![], vec![]));
    }

    #[gpui::test]
    fn an_empty_range_behaves_as_disabled(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.range = 5.0..=5.0);
        let position = at(&mut stage, 0.8);
        stage.click(position);
        stage.key("tab");
        assert!(stage.window_has_focus());
        assert_eq!(record(&mut stage).1, Vec::<f32>::new());
        assert_eq!(stage.semantics_of(Role::Slider).disabled(), Some(true));
    }

    #[gpui::test]
    fn the_slider_reports_role_name_focus_and_disabled_state(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let slider = stage.semantics_of(Role::Slider);
        assert_eq!(slider.label(), Some("Ambient sound level"));
        assert_ne!(slider.disabled(), Some(true));
        assert_ne!(slider.focused(), Some(true));
        stage.key("tab");
        assert_eq!(stage.semantics_of(Role::Slider).focused(), Some(true));
        stage.change(|harness| harness.disabled = true);
        assert_eq!(stage.semantics_of(Role::Slider).disabled(), Some(true));
    }

    #[gpui::test]
    fn the_range_step_and_value_reach_what_assistive_technology_reads(cx: &mut TestAppContext) {
        use gpui::AppContext as _;
        // gpui-base reports the numbers of its slider state; the slider's
        // part is to keep that state at the caller's scale and value.
        cx.update(|cx| {
            let base = cx.new(|_| SliderState::new());
            let read = |base: &Entity<SliderState>, cx: &App| {
                let state = base.read(cx);
                (state.min_value(), state.max_value(), state.step_value(), state.value().end())
            };
            synchronize(&base, Scale::new(-6.0, 6.0, Some(0.5)), 1.5, cx);
            assert_eq!(read(&base, cx), (-6.0, 6.0, 0.5, 1.5));
            synchronize(&base, Scale::new(0.0, 20.0, Some(1.0)), 12.0, cx);
            assert_eq!(read(&base, cx), (0.0, 20.0, 1.0, 12.0));
            // No step is gpui-base's zero.
            synchronize(&base, percent(), 35.0, cx);
            assert_eq!(read(&base, cx), (0.0, 100.0, 0.0, 35.0));
        });
    }

    #[gpui::test]
    fn the_outline_surrounds_the_handle_inside_the_slider(cx: &mut TestAppContext) {
        let outset = px(CONTROLS.focus_outline_offset + CONTROLS.focus_outline_width);
        let handle = size(px(TOKENS.handle_width), px(TOKENS.handle_height));
        let mut stage = open(cx, |harness| harness.value = 0.0);
        assert_eq!(stage.outlines(), []);
        stage.key("tab");
        let slider = stage.read(|harness| measured(&harness.slider));
        for (key, fraction) in [("home", 0.0), ("end", 1.0)] {
            stage.key(key);
            let center = at(&mut stage, fraction);
            let outline = Bounds::centered_at(center, handle).dilate(outset);
            assert_eq!(stage.outlines(), [outline], "{key}");
            // At either end it stays within the slider's own box.
            assert!(outline.left() >= slider.left() && outline.right() <= slider.right());
            assert!(outline.top() >= slider.top() && outline.bottom() <= slider.bottom());
        }
    }

    #[gpui::test]
    fn the_slider_fills_its_container_at_the_target_height(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let slider = stage.read(|harness| measured(&harness.slider));
        assert_eq!(slider.size, size(px(WIDTH), px(CONTROLS.min_target)));
        assert_eq!(stage.semantics_of(Role::Slider).bounds(), slider);
    }

    #[gpui::test]
    fn the_value_label_keeps_the_track_length_while_the_value_changes(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.labelled = true);
        let narrow = stage.semantics_of(Role::Slider).bounds();
        assert!(narrow.size.width < px(WIDTH));
        for value in [100.0, 7.0, 54.0] {
            stage.change(|harness| harness.value = value);
            assert_eq!(stage.semantics_of(Role::Slider).bounds(), narrow, "{value}");
        }
    }

    #[gpui::test]
    fn holding_and_dragging_move_no_box(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.labelled = true);
        let boxes = |harness: &Harness| (measured(&harness.slider), measured(&harness.neighbour));
        let before = stage.read(boxes);
        assert_eq!(before.1.left(), before.0.right());
        let start = at(&mut stage, 0.1);
        stage.press(start);
        for step in 0..30 {
            stage.step();
            let position = at(&mut stage, 0.1 + step as f32 * 0.01);
            stage.drag(position);
            assert_eq!(stage.read(boxes), before);
        }
        stage.release(start);
        stage.settle();
        assert_eq!(stage.read(boxes), before);
    }

    #[gpui::test]
    fn press_feedback_animates_and_comes_to_rest(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        stage.draw();
        assert_eq!(stage.next_frame(), 0);
        let position = at(&mut stage, 0.5);
        stage.press(position);
        stage.draw();
        assert!(stage.next_frame() > 0);
        stage.settle();
        stage.draw();
        assert_eq!(stage.next_frame(), 0);
        stage.release(position);
        assert!(stage.next_frame() > 0);
        stage.settle();
    }

    #[gpui::test]
    fn the_value_itself_is_never_animated(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        // No pointer feedback is involved when the caller or a key moves
        // the value, so nothing may ask for a frame.
        stage.change(|harness| harness.value = 80.0);
        assert_eq!(stage.next_frame(), 0);
        stage.key("tab");
        stage.settle();
        stage.key("left");
        assert_eq!(record(&mut stage).0, 79.0);
        assert_eq!(stage.next_frame(), 0);
    }

    #[gpui::test]
    fn reduced_motion_settles_a_press_at_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        let position = at(&mut stage, 0.5);
        stage.press(position);
        stage.draw();
        assert_eq!(stage.next_frame(), 0);
        stage.release(position);
        assert_eq!(stage.next_frame(), 0);
        assert_eq!(record(&mut stage), (50.0, vec![50.0], vec![50.0]));
    }
}
