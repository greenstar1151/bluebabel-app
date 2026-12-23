//! The connected button group: one choice out of a few, shown side by side.

use std::{rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, Axis, Corners, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px, relative,
};

use crate::{
    interaction::{self, Anchor, Interaction, InteractionExt as _},
    motion::{self, Speed},
    text::{Text, TextWeight},
    theme::{ControlSize, Theme, mix},
};

/// How the segments of a [`ButtonGroup`] share its width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SegmentWidth {
    /// Each segment is as wide as its content. In a group that fills its
    /// container the spare width is shared out evenly, so a longer label
    /// still gets a wider segment.
    #[default]
    Content,
    /// Every segment has the same width: that of the widest content, or an
    /// equal share of a group that fills its container. A label wider than
    /// its share ends with an ellipsis.
    Equal,
}

/// One option of a [`ButtonGroup`].
///
/// ```ignore
/// Segment::new(Mode::Ambient, "Ambient").icon(ear_icon())
/// ```
pub struct Segment<T> {
    value: T,
    id: Option<ElementId>,
    label: SharedString,
    icon: Option<AnyElement>,
    disabled: bool,
    selectable: bool,
    accessibility_label: Option<SharedString>,
}

impl<T> Segment<T> {
    /// An enabled, selectable segment that stands for `value`.
    ///
    /// The label is shown in the segment and is its accessible name. Values
    /// must be distinct within one group: the group finds the selected
    /// segment by comparing values.
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Segment {
            value,
            id: None,
            label: label.into(),
            icon: None,
            disabled: false,
            selectable: true,
            accessibility_label: None,
        }
    }

    /// Gives the segment an identity of its own, unique within its group.
    ///
    /// Without one a segment is identified by its position, which suits a
    /// group whose segments stay the same. When a segment is added or
    /// removed while the group is shown, the segments after it change
    /// position, and keyboard focus, hover and motion in progress would
    /// stay with the position and so pass to a different option. Give every
    /// segment of such a group an id, for instance one derived from its
    /// value, and that state stays with the option.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets an element shown before the label.
    ///
    /// The element is centred in a square of the size's icon dimension and
    /// inherits the segment's content colour as its text colour. It should
    /// not be interactive or carry an accessibility role: the segment is one
    /// control.
    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }

    /// Sets whether the segment ignores input. A disabled segment is dimmed,
    /// cannot be focused and is passed over by the arrow keys. It is dimmed
    /// even while it is the selected one.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets whether the user can choose this segment. The default is `true`.
    ///
    /// Use `false` for a value the application can report but not set, such
    /// as a mode that only the device itself can enter. While that value is
    /// the selected one the segment looks selected like any other and holds
    /// keyboard focus, so the user can see the state and move away from it.
    /// Once another segment is selected it behaves like a disabled segment:
    /// there is no way back to it from the control.
    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    /// Sets the name reported to assistive technology, replacing the label.
    /// Keep the visible words in it so that voice control still matches.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
}

type ChangeHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

/// Connected segments of which one is selected, in one row or several.
///
/// ```ignore
/// ButtonGroup::new("noise-control")
///     .accessibility_label("Noise control")
///     .segment(Segment::new(Mode::Off, "Off"))
///     .segment(Segment::new(Mode::NoiseCancelling, "Noise cancelling"))
///     .segment(Segment::new(Mode::Ambient, "Ambient"))
///     .selected(self.mode)
///     .full_width()
///     .on_change(cx.listener(|this, mode, _, cx| this.set_mode(*mode, cx)))
/// ```
///
/// # Selection
///
/// The group is controlled. It draws the segment whose value equals
/// [`selected`](Self::selected) as selected and never changes the selection
/// itself: choosing another segment calls [`on_change`](Self::on_change) with
/// that segment's value, and the selection moves when the caller passes the
/// value back on the next render. With no selected value, or one that no
/// segment has, nothing is drawn selected.
///
/// # Keyboard and accessibility
///
/// The group is a radio group and each segment a radio button, built on
/// gpui-base's `RadioGroup` and `Radio`. The group is a single tab stop: Tab
/// lands on the selected segment, or on the first one that can be chosen
/// when the selected one cannot hold focus. Left and Up choose the previous
/// segment, Right and Down the next, Home the first and End the last.
/// Disabled and unselectable segments are passed over.
///
/// Focus follows the request and selection follows the caller: an arrow key
/// moves focus to the segment it asks for at once, as a click does, and the
/// segment is drawn selected when the caller passes its value back. While a
/// caller has not applied a request, or when it declines one, focus rests on
/// a segment that is not the selected one. Tab still enters the group at the
/// selected segment.
///
/// Without [`on_change`](Self::on_change) the group only shows its
/// selection: it takes focus, but neither the pointer nor the keys ask for
/// anything.
///
/// Selection stops at the first and last segment instead of wrapping around.
/// The segments are visible side by side and choosing one takes effect at
/// once, so one key press too many at the end should do nothing, not jump to
/// the opposite setting. In a group of several rows the keys follow reading
/// order: the segment after the last of a row is the first of the next.
///
/// Each label is painted and has no accessibility node of its own; the
/// segment reports it as its name.
/// [`accessibility_label`](Self::accessibility_label) names the group.
///
/// # Appearance
///
/// Segments sit close together. An unselected segment has a quiet fill and
/// small corners towards its neighbours; a corner that is also a corner of
/// the group keeps the group's full rounding. The selected segment is the
/// inverse of the surface and fully rounded. When the selection changes,
/// fill and corners travel between the two states: the fill never passes
/// either colour and a corner radius changes in one direction only.
///
/// A held segment shrinks slightly and tightens the corners it turns towards
/// its neighbours. Its label keeps its size and position and its layout box
/// does not change, so no segment moves. Keyboard focus draws an outline
/// around the focused segment without taking space; see the
/// [crate documentation](crate#focus-outline) for the room it needs. The
/// outline crosses the neighbouring segments, and is lined on the inside so
/// that it stays visible where it crosses the selected one. Under reduced
/// motion every change is immediate.
///
/// # Size
///
/// The group is as wide as its segments and does not shrink in a row. With
/// [`full_width`](Self::full_width) it fills its container, and a label that
/// does not fit its segment ends with an ellipsis. Every segment keeps the
/// minimum pointer target in both axes, also at [`ControlSize::Compact`],
/// where the visible container is shorter than the target.
///
/// # Rows
///
/// A container too narrow for every label in one row can take the segments
/// in rows of [`columns`](Self::columns). Rows are as far apart as segments
/// in a row are, measured between pointer targets. A compact segment's
/// container is shorter than its target, so compact rows stand further apart
/// than their segments do; use [`ControlSize::Regular`] for several rows.
#[derive(IntoElement)]
pub struct ButtonGroup<T: Clone + PartialEq + 'static> {
    id: ElementId,
    segments: Vec<Segment<T>>,
    selected: Option<T>,
    size: ControlSize,
    segment_width: SegmentWidth,
    columns: Option<usize>,
    full_width: bool,
    disabled: bool,
    accessibility_label: Option<SharedString>,
    focus_handle: Option<FocusHandle>,
    on_change: Option<ChangeHandler<T>>,
}

impl<T: Clone + PartialEq + 'static> ButtonGroup<T> {
    /// A regular-size group with no segments and nothing selected.
    ///
    /// The id keys the focus and animation state of the group and its
    /// segments. It must be unique among the elements rendered within the
    /// same parent id and stable between frames. Segments are identified by
    /// their position unless they are given an id of their own; see
    /// [`Segment::id`] for when they need one.
    pub fn new(id: impl Into<ElementId>) -> Self {
        ButtonGroup {
            id: id.into(),
            segments: Vec::new(),
            selected: None,
            size: ControlSize::default(),
            segment_width: SegmentWidth::default(),
            columns: None,
            full_width: false,
            disabled: false,
            accessibility_label: None,
            focus_handle: None,
            on_change: None,
        }
    }

    /// Adds a segment after those already added.
    ///
    /// The design is meant for two to five segments; with more, labels have
    /// too little room and a list or menu serves better.
    pub fn segment(mut self, segment: Segment<T>) -> Self {
        self.segments.push(segment);
        self
    }

    /// Adds several segments after those already added.
    pub fn segments(mut self, segments: impl IntoIterator<Item = Segment<T>>) -> Self {
        self.segments.extend(segments);
        self
    }

    /// Sets the selected value. Accepts a value or an `Option`; `None` draws
    /// no segment as selected.
    pub fn selected(mut self, value: impl Into<Option<T>>) -> Self {
        self.selected = value.into();
        self
    }

    /// Sets the density of every segment. The default is
    /// [`ControlSize::Regular`].
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Sets how segments share the group's width. The default is
    /// [`SegmentWidth::Content`].
    pub fn segment_width(mut self, width: SegmentWidth) -> Self {
        self.segment_width = width;
        self
    }

    /// Lays the segments out in rows of `columns`, for a container too
    /// narrow for all of them side by side.
    ///
    /// Every column has the same width, as with [`SegmentWidth::Equal`], and
    /// a last row with fewer segments ends with one that reaches the end of
    /// the row, so the group stays a rectangle. A group with no more
    /// segments than `columns` is a single row and keeps its
    /// [`segment_width`](Self::segment_width); so does one given zero.
    pub fn columns(mut self, columns: usize) -> Self {
        self.columns = Some(columns);
        self
    }

    /// Makes the group fill the width of its container.
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Sets whether the whole group ignores input. Every segment of a
    /// disabled group is dimmed, the selected one included, and the group
    /// leaves the tab order.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets the name of the group reported to assistive technology, such as
    /// the setting the segments are values of. The segments name themselves.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Uses a caller-owned focus handle for the group as a whole.
    ///
    /// Focus itself lives on the segments. Moving focus to this handle
    /// passes it on to the segment Tab would stop at, and
    /// `handle.contains_focused(window, cx)` tells whether any segment has
    /// focus. The handle is not a tab stop of its own.
    ///
    /// The focus outline shows while the keyboard was the last input.
    /// Focus moved through the handle after a click therefore shows no
    /// outline until a key is pressed.
    pub fn track_focus(mut self, focus_handle: &FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle.clone());
        self
    }

    /// Sets the handler for a requested selection change, by pointer, key or
    /// an assistive-technology action. It receives the value of the chosen
    /// segment. It is not called for the segment that is already selected,
    /// nor for a disabled or unselectable one.
    ///
    /// A group without a handler asks for nothing: its segments can be
    /// focused, but clicks and arrow keys have no effect.
    pub fn on_change(mut self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

/// What a segment's place in the selection allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    selected: bool,
    /// The segment or its whole group is disabled.
    disabled: bool,
    selectable: bool,
}

impl Slot {
    /// The user can choose this segment.
    fn available(self) -> bool {
        !self.disabled && self.selectable
    }

    /// The segment can hold keyboard focus. An unselectable segment can
    /// while it is selected, so that the keyboard can leave it.
    fn focusable(self) -> bool {
        !self.disabled && (self.selectable || self.selected)
    }

    /// The segment is drawn dimmed and does not react to the pointer.
    fn dimmed(self) -> bool {
        !self.focusable()
    }
}

/// A step the keyboard asks the selection to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Move {
    Previous,
    Next,
    First,
    Last,
}

impl Move {
    /// The move a key asks for in a horizontal group. Up and Down act like
    /// Left and Right, as they do in every radio group.
    fn from_key(key: &str) -> Option<Move> {
        match key {
            "left" | "up" => Some(Move::Previous),
            "right" | "down" => Some(Move::Next),
            "home" => Some(Move::First),
            "end" => Some(Move::Last),
            _ => None,
        }
    }
}

/// The segment a move from `from` arrives at, or `None` when there is no
/// available segment in that direction. Moves stop at the ends of the row.
fn destination(slots: &[Slot], from: usize, movement: Move) -> Option<usize> {
    let available = |index: &usize| slots[*index].available();
    let from = from.min(slots.len());
    match movement {
        Move::Previous => (0..from).rev().find(available),
        Move::Next => (from + 1..slots.len()).find(available),
        Move::First => (0..from).find(available),
        Move::Last => (from + 1..slots.len()).rev().find(available),
    }
}

/// The one segment Tab stops at: the selected segment when it can hold
/// focus, otherwise the first that can be chosen.
fn tab_stop(slots: &[Slot]) -> Option<usize> {
    slots
        .iter()
        .position(|slot| slot.selected && slot.focusable())
        .or_else(|| slots.iter().position(|slot| slot.available()))
}

/// The corners of the segment at `index` that are also corners of a group of
/// `count` segments in rows of `columns`. The last segment ends its row
/// wherever it stands, because it reaches the end of an incomplete row.
fn outer_corners(index: usize, count: usize, columns: usize) -> Corners<bool> {
    let columns = columns.max(1);
    let (row, column) = (index / columns, index % columns);
    let last_row = count.saturating_sub(1) / columns;
    let (top, bottom) = (row == 0, row == last_row);
    let (starts, ends) = (column == 0, column + 1 == columns || index + 1 == count);
    Corners {
        top_left: top && starts,
        top_right: top && ends,
        bottom_right: bottom && ends,
        bottom_left: bottom && starts,
    }
}

/// The radius of one corner of a segment.
///
/// `full` is half the segment's height. A corner of the group is always
/// fully rounded. A corner that faces a neighbour goes from `inner` to `full`
/// with `selection` and from there to `held` with `press`, both in `0..=1`.
/// `held` never exceeds the radius it starts from, so each progress moves the
/// radius in one direction only.
fn corner_radius(full: f32, inner: f32, held: f32, outer: bool, selection: f32, press: f32) -> f32 {
    if outer {
        return full;
    }
    let rest = motion::lerp(inner.min(full), full, selection.clamp(0.0, 1.0));
    motion::lerp(rest, held.min(rest), press.clamp(0.0, 1.0))
}

/// The id of a segment within `group`: by its own id when it has one, and
/// by its position otherwise. The two kinds cannot collide.
fn segment_id(group: &ElementId, index: usize, own: Option<&ElementId>) -> ElementId {
    match own {
        Some(own) => {
            let keyed = ElementId::NamedChild(Arc::new(group.clone()), "segment".into());
            ElementId::NamedChild(Arc::new(keyed), format!("{own:?}").into())
        }
        None => ElementId::NamedChild(Arc::new(group.clone()), format!("segment-{index}").into()),
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for ButtonGroup<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let palette = theme.palette();
        let disabled_palette = theme.control_palette(true);
        let controls = theme.tokens.controls;
        let tokens = theme.tokens.segments;
        let (metrics, padding) = match self.size {
            ControlSize::Regular => (controls.regular, tokens.padding),
            ControlSize::Compact => (controls.compact, tokens.compact_padding),
        };
        let weight = TextWeight::nearest(controls.label_weight);
        let count = self.segments.len();
        // Rows of equal columns, or a single row that follows `segment_width`.
        let columns = self.columns.filter(|columns| (1..count).contains(columns));
        let per_row = columns.unwrap_or(count).max(1);
        let full_width = self.full_width;
        let segment_width =
            if columns.is_some() { SegmentWidth::Equal } else { self.segment_width };

        let slots: Vec<Slot> = self
            .segments
            .iter()
            .map(|segment| Slot {
                selected: self.selected.as_ref() == Some(&segment.value),
                disabled: self.disabled || segment.disabled,
                selectable: segment.selectable,
            })
            .collect();
        let tab_stop = tab_stop(&slots);
        let ids: Vec<ElementId> = self
            .segments
            .iter()
            .enumerate()
            .map(|(index, segment)| segment_id(&self.id, index, segment.id.as_ref()))
            .collect();
        let handles: Vec<FocusHandle> =
            ids.iter().map(|id| interaction::focus_handle(id, window, cx)).collect();
        // Focus given to the group belongs on the segment Tab would stop at.
        if let (Some(group_focus), Some(stop)) = (&self.focus_handle, tab_stop)
            && group_focus.is_focused(window)
        {
            handles[stop].focus(window, cx);
        }

        // gpui-base's group moves focus on the arrow keys itself, wrapping
        // around at the ends. This listener runs before that one and leaves
        // it nothing to do.
        let on_key_down = {
            let on_change = self.on_change.clone();
            let values: Vec<T> =
                self.segments.iter().map(|segment| segment.value.clone()).collect();
            let (slots, handles) = (slots.clone(), handles.clone());
            move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let Some(movement) = Move::from_key(event.keystroke.key.as_str()) else {
                    return;
                };
                let Some(on_change) = &on_change else {
                    // The keys ask for nothing here and stay available to
                    // the elements around the group.
                    window.prevent_default();
                    return;
                };
                let Some(from) = handles.iter().position(|handle| handle.is_focused(window)) else {
                    return;
                };
                // The key belongs to the group even when the selection is
                // already at the end of the row; it must not scroll a parent.
                cx.stop_propagation();
                if let Some(to) = destination(&slots, from, movement) {
                    handles[to].focus(window, cx);
                    if !slots[to].selected {
                        on_change(&values[to], window, cx);
                    }
                }
            }
        };

        // A segment's neighbours are painted after it and would cover its
        // focus outline, so the outline is painted by the group, last.
        let anchor = Anchor::default();
        let mut outline = None;

        let mut group = gpui_base::RadioGroup::new(self.id)
            .axis(Axis::Horizontal)
            .when_some(self.accessibility_label, |group, label| group.aria_label(label))
            .when_some(self.focus_handle, |group, handle| group.track_focus(&handle))
            .on_key_down(on_key_down)
            .relative()
            .gap(px(tokens.gap))
            .map(|group| match segment_width {
                SegmentWidth::Content => group.flex(),
                SegmentWidth::Equal => group.grid().grid_cols(per_row as u16),
            })
            .map(|group| if full_width { group.w_full() } else { group.flex_none() });

        for (index, segment) in self.segments.into_iter().enumerate() {
            let (slot, id, handle) = (slots[index], ids[index].clone(), &handles[index]);
            let dimmed = slot.dimmed();
            let colors = if dimmed { disabled_palette } else { palette };
            let state = Interaction::track(&id, window, cx);
            let Interaction { hovered, pressed } = Interaction::current(&state, !dimmed, cx);

            // Scale may pass its target. Radius and colour have hard bounds
            // and are sampled clamped.
            let channel = |name: &'static str| (id.clone(), name);
            let scale_progress = motion::animate(
                channel("scale"),
                pressed,
                motion::spatial(Speed::Fast, cx),
                window,
                cx,
            );
            let shape = motion::shape(Speed::Fast, cx);
            let effects = motion::effects(Speed::Fast, cx);
            let press_shape =
                motion::animate_fraction(channel("press-shape"), pressed, shape, window, cx);
            let selection_shape = motion::animate_fraction(
                channel("selection-shape"),
                slot.selected,
                shape,
                window,
                cx,
            );
            let selection_fill = motion::animate_fraction(
                channel("selection-fill"),
                slot.selected,
                effects,
                window,
                cx,
            );
            let hover_progress =
                motion::animate_fraction(channel("hover"), hovered, effects, window, cx);
            let press_progress =
                motion::animate_fraction(channel("press"), pressed, effects, window, cx);

            let selection_fill = if dimmed { f32::from(slot.selected) } else { selection_fill };
            let container = mix(colors.accent_surface, colors.accent, selection_fill);
            let content = mix(colors.on_accent_surface, colors.on_accent, selection_fill);
            let layer = if dimmed {
                0.0
            } else {
                interaction::state_layer_opacity(hover_progress, press_progress, cx)
            };

            let outer = outer_corners(index, count, per_row);
            let radii = |height: f32, press: f32| {
                outer.map(|outer| {
                    px(corner_radius(
                        height / 2.0,
                        tokens.inner_radius,
                        tokens.pressed_inner_radius,
                        *outer,
                        selection_shape,
                        press,
                    ))
                })
            };
            let scale = motion::lerp(1.0, theme.tokens.states.pressed_scale, scale_progress);
            let height = metrics.height * scale;
            let corners = radii(height, press_shape);
            let backdrop = div()
                .h(px(height))
                .w(relative(scale))
                .rounded_tl(corners.top_left)
                .rounded_tr(corners.top_right)
                .rounded_br(corners.bottom_right)
                .rounded_bl(corners.bottom_left)
                .bg(interaction::state_layer(container, content, layer));

            let focus_visible = !dimmed && interaction::focus_visible(handle, window);
            if focus_visible {
                outline = Some(radii(metrics.height, 0.0));
            }
            // The last segment of an incomplete row takes the columns left over.
            let spare_columns = (index + 1 == count).then(|| per_row - 1 - index % per_row);

            let name = segment.accessibility_label.unwrap_or_else(|| segment.label.clone());
            let on_change = self.on_change.clone().filter(|_| slot.available());
            let value = segment.value;
            // A segment that stops being focusable while it has focus stays
            // in the focus order until focus leaves it, so that Tab and the
            // arrow keys still have somewhere to start from.
            let keeps_focus = slot.focusable() || handle.is_focused(window);

            group = group.child(
                gpui_base::Radio::new(id)
                    .track_focus(handle)
                    .checked(slot.selected)
                    .disabled(!keeps_focus)
                    .set_position(index + 1, count)
                    .accessibility_label(name)
                    .when_some(on_change, |radio, on_change| {
                        radio.on_change(move |_, _, window, cx| on_change(&value, window, cx))
                    })
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_target(cx)
                    .px(px(padding))
                    .when_some(spare_columns.filter(|spare| *spare > 0), |radio, spare| {
                        radio.col_span(spare as u16 + 1)
                    })
                    .map(|radio| match (segment_width, full_width) {
                        (SegmentWidth::Equal, _) => radio,
                        (SegmentWidth::Content, true) => radio.flex_auto(),
                        (SegmentWidth::Content, false) => radio.flex_none(),
                    })
                    .text_color(content)
                    .when(!dimmed, |radio| radio.cursor_pointer().observe_interaction(&state))
                    // The container is out of flow and centred, so resizing
                    // it for press feedback cannot change the segment's box.
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(backdrop),
                    )
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .min_w_0()
                            .gap(px(metrics.gap))
                            .when_some(segment.icon, |row, icon| {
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
                            .child(Text::body(segment.label).weight(weight).truncate()),
                    )
                    .when(focus_visible, |radio| radio.child(anchor.probe())),
            );
        }

        group.when_some(outline, |group, corners| {
            group.child(
                interaction::focus_outline(None, px(metrics.height), cx)
                    .corners(corners)
                    .halo(palette.on_accent)
                    .around(&anchor),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        button::Button,
        testing::{Probe, Stage, measured, probe},
    };
    use bluebabel_ui_tokens::Tokens;
    use gpui::{Bounds, Context, Pixels, Render, TestAppContext};

    const AVAILABLE: Slot = Slot { selected: false, disabled: false, selectable: true };
    const SELECTED: Slot = Slot { selected: true, ..AVAILABLE };
    const DISABLED: Slot = Slot { disabled: true, ..AVAILABLE };
    const REPORTED: Slot = Slot { selectable: false, ..AVAILABLE };

    #[test]
    fn moves_stop_at_the_ends_of_the_row() {
        let row = [SELECTED, AVAILABLE, AVAILABLE];
        assert_eq!(destination(&row, 0, Move::Next), Some(1));
        assert_eq!(destination(&row, 1, Move::Next), Some(2));
        assert_eq!(destination(&row, 2, Move::Next), None);
        assert_eq!(destination(&row, 2, Move::Previous), Some(1));
        assert_eq!(destination(&row, 0, Move::Previous), None);
        assert_eq!(destination(&row, 2, Move::First), Some(0));
        assert_eq!(destination(&row, 0, Move::First), None);
        assert_eq!(destination(&row, 0, Move::Last), Some(2));
        assert_eq!(destination(&row, 2, Move::Last), None);
    }

    #[test]
    fn moves_pass_over_segments_that_cannot_be_chosen() {
        let row = [AVAILABLE, DISABLED, AVAILABLE, REPORTED];
        assert_eq!(destination(&row, 0, Move::Next), Some(2));
        assert_eq!(destination(&row, 2, Move::Previous), Some(0));
        // Nothing beyond the third segment can be chosen.
        assert_eq!(destination(&row, 2, Move::Next), None);
        assert_eq!(destination(&row, 0, Move::Last), Some(2));
        // Leaving a reported value is possible; there is no way back.
        assert_eq!(destination(&row, 3, Move::Previous), Some(2));
        assert_eq!(destination(&row, 3, Move::First), Some(0));

        let blocked = [DISABLED, AVAILABLE, DISABLED];
        assert_eq!(destination(&blocked, 1, Move::Previous), None);
        assert_eq!(destination(&blocked, 1, Move::Next), None);
        assert_eq!(destination(&blocked, 1, Move::First), None);
        assert_eq!(destination(&blocked, 1, Move::Last), None);
    }

    #[test]
    fn moves_from_outside_the_row_are_harmless() {
        assert_eq!(destination(&[], 0, Move::Next), None);
        assert_eq!(destination(&[], 0, Move::First), None);
        assert_eq!(destination(&[AVAILABLE], 7, Move::Next), None);
        assert_eq!(destination(&[AVAILABLE], 7, Move::Previous), Some(0));
    }

    #[test]
    fn arrow_keys_of_both_axes_and_home_and_end_move_the_selection() {
        assert_eq!(Move::from_key("left"), Some(Move::Previous));
        assert_eq!(Move::from_key("up"), Some(Move::Previous));
        assert_eq!(Move::from_key("right"), Some(Move::Next));
        assert_eq!(Move::from_key("down"), Some(Move::Next));
        assert_eq!(Move::from_key("home"), Some(Move::First));
        assert_eq!(Move::from_key("end"), Some(Move::Last));
        assert_eq!(Move::from_key("tab"), None);
        assert_eq!(Move::from_key("space"), None);
    }

    #[test]
    fn a_reported_value_holds_focus_only_while_it_is_selected() {
        assert!(AVAILABLE.available() && AVAILABLE.focusable() && !AVAILABLE.dimmed());
        assert!(!DISABLED.available() && !DISABLED.focusable() && DISABLED.dimmed());
        assert!(!REPORTED.available() && !REPORTED.focusable() && REPORTED.dimmed());

        let reported_now = Slot { selected: true, ..REPORTED };
        assert!(!reported_now.available());
        assert!(reported_now.focusable() && !reported_now.dimmed());

        let disabled_selected = Slot { selected: true, ..DISABLED };
        assert!(!disabled_selected.focusable() && disabled_selected.dimmed());
    }

    #[test]
    fn tab_stops_at_the_selected_segment_or_the_first_that_can_be_chosen() {
        assert_eq!(tab_stop(&[AVAILABLE, SELECTED, AVAILABLE]), Some(1));
        assert_eq!(tab_stop(&[AVAILABLE, AVAILABLE]), Some(0));
        assert_eq!(tab_stop(&[DISABLED, AVAILABLE]), Some(1));
        // A reported value is where the keyboard starts from.
        let reported_now = Slot { selected: true, ..REPORTED };
        assert_eq!(tab_stop(&[AVAILABLE, reported_now]), Some(1));
        // A selected segment that is disabled cannot take focus.
        let disabled_selected = Slot { selected: true, ..DISABLED };
        assert_eq!(tab_stop(&[disabled_selected, AVAILABLE]), Some(1));
        assert_eq!(tab_stop(&[DISABLED, REPORTED]), None);
        assert_eq!(tab_stop(&[]), None);
    }

    /// `corner_radius` for a 44 px segment with the default tokens.
    fn radius(outer: bool, selection: f32, press: f32) -> f32 {
        let tokens = Tokens::DEFAULT.segments;
        corner_radius(
            22.0,
            tokens.inner_radius,
            tokens.pressed_inner_radius,
            outer,
            selection,
            press,
        )
    }

    /// The corners `outer_corners` reports, as top left, top right, bottom
    /// right and bottom left.
    fn outer(index: usize, count: usize, columns: usize) -> [bool; 4] {
        let corners = outer_corners(index, count, columns);
        [corners.top_left, corners.top_right, corners.bottom_right, corners.bottom_left]
    }

    #[test]
    fn only_the_corners_of_the_group_are_outer_corners() {
        // One row: the first segment has the left corners, the last the right.
        assert_eq!(outer(0, 3, 3), [true, false, false, true]);
        assert_eq!(outer(1, 3, 3), [false; 4]);
        assert_eq!(outer(2, 3, 3), [false, true, true, false]);
        assert_eq!(outer(0, 1, 1), [true; 4]);

        // Two rows of two: each segment has one corner of the group.
        assert_eq!(outer(0, 4, 2), [true, false, false, false]);
        assert_eq!(outer(1, 4, 2), [false, true, false, false]);
        assert_eq!(outer(2, 4, 2), [false, false, false, true]);
        assert_eq!(outer(3, 4, 2), [false, false, true, false]);

        // The last segment of an incomplete row reaches the end of the row.
        assert_eq!(outer(1, 3, 2), [false, true, false, false]);
        assert_eq!(outer(2, 3, 2), [false, false, true, true]);

        // One column: the first segment has the top corners, the last the bottom.
        assert_eq!(outer(0, 3, 1), [true, true, false, false]);
        assert_eq!(outer(1, 3, 1), [false; 4]);
        assert_eq!(outer(2, 3, 1), [false, false, true, true]);
    }

    #[test]
    fn segment_corners_follow_selection_and_press() {
        // The outside of the group stays fully rounded whatever happens.
        for (selection, press) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.4, 0.7)] {
            assert_eq!(radius(true, selection, press), 22.0);
        }
        assert_eq!(radius(false, 0.0, 0.0), 8.0);
        assert_eq!(radius(false, 1.0, 0.0), 22.0);
        assert_eq!(radius(false, 0.5, 0.0), 15.0);
        assert_eq!(radius(false, 0.0, 1.0), 4.0);
        assert_eq!(radius(false, 1.0, 1.0), 4.0);
        // Progress outside 0..=1 cannot push the radius past either shape.
        assert_eq!(radius(false, 1.3, 0.0), 22.0);
        assert_eq!(radius(false, -0.3, 0.0), 8.0);
        assert_eq!(radius(false, 0.0, 1.4), 4.0);
        assert_eq!(radius(false, 1.0, -0.4), 22.0);
    }

    #[test]
    fn segment_radius_changes_in_one_direction_only() {
        let steps = || (0..=20).map(|step| step as f32 / 20.0);
        for fixed in steps() {
            // Selecting only ever rounds a corner further, pressing only
            // ever tightens it.
            let selecting: Vec<f32> = steps().map(|t| radius(false, t, fixed)).collect();
            assert!(selecting.windows(2).all(|pair| pair[0] <= pair[1]), "{selecting:?}");
            let pressing: Vec<f32> = steps().map(|t| radius(false, fixed, t)).collect();
            assert!(pressing.windows(2).all(|pair| pair[0] >= pair[1]), "{pressing:?}");
        }
        // Releasing a segment that becomes selected moves both at once.
        let releasing: Vec<f32> = steps().map(|t| radius(false, t, 1.0 - t)).collect();
        assert!(releasing.windows(2).all(|pair| pair[0] <= pair[1]), "{releasing:?}");
    }

    #[test]
    fn a_short_segment_never_rounds_past_a_pill() {
        // Half the height is below the inner radius.
        assert_eq!(corner_radius(6.0, 8.0, 4.0, false, 0.0, 0.0), 6.0);
        assert_eq!(corner_radius(6.0, 8.0, 4.0, false, 1.0, 0.0), 6.0);
        assert_eq!(corner_radius(3.0, 8.0, 4.0, false, 0.0, 1.0), 3.0);
    }

    #[test]
    fn segment_ids_are_distinct_within_and_between_groups() {
        let (first, second) = (ElementId::from("first"), ElementId::from("second"));
        assert_eq!(segment_id(&first, 0, None), segment_id(&first, 0, None));
        assert_ne!(segment_id(&first, 0, None), segment_id(&first, 1, None));
        assert_ne!(segment_id(&first, 0, None), segment_id(&second, 0, None));
        // An id of its own identifies a segment wherever it stands, and is
        // never mistaken for a position.
        let (off, ambient) = (ElementId::from("off"), ElementId::from("ambient"));
        assert_eq!(segment_id(&first, 0, Some(&off)), segment_id(&first, 3, Some(&off)));
        assert_ne!(segment_id(&first, 0, Some(&off)), segment_id(&first, 0, Some(&ambient)));
        assert_ne!(segment_id(&first, 0, Some(&off)), segment_id(&second, 0, Some(&off)));
        let positional = ElementId::from("segment-0");
        assert_ne!(segment_id(&first, 0, Some(&positional)), segment_id(&first, 0, None));
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mode {
        Off,
        Cancelling,
        Ambient,
        Adaptive,
    }

    const MODES: [(Mode, &str); 3] =
        [(Mode::Off, "Off"), (Mode::Cancelling, "Noise cancelling"), (Mode::Ambient, "Ambient")];

    struct Harness {
        focus: FocusHandle,
        selected: Option<Mode>,
        /// Whether a requested change is applied, as a caller normally does.
        accepts: bool,
        requests: Vec<Mode>,
        disabled: bool,
        disabled_mode: Option<Mode>,
        /// Adds Adaptive as a value that is reported but cannot be chosen.
        reports_adaptive: bool,
        /// Gives every segment an id of its own, its label.
        keyed: bool,
        /// Leaves the first segment out.
        without_off: bool,
        /// A handle for the group as a whole.
        group_focus: Option<FocusHandle>,
        size: ControlSize,
        segment_width: SegmentWidth,
        columns: Option<usize>,
        full_width: bool,
        clicks_after: usize,
        group: Probe,
        neighbour: Probe,
        /// The leading element of each segment.
        icons: [Probe; 4],
    }

    impl Harness {
        fn new(focus: FocusHandle) -> Self {
            Harness {
                focus,
                selected: Some(Mode::Off),
                accepts: true,
                requests: Vec::new(),
                disabled: false,
                disabled_mode: None,
                reports_adaptive: false,
                keyed: false,
                without_off: false,
                group_focus: None,
                size: ControlSize::Regular,
                segment_width: SegmentWidth::Content,
                columns: None,
                full_width: false,
                clicks_after: 0,
                group: Probe::default(),
                neighbour: Probe::default(),
                icons: Default::default(),
            }
        }
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut group = ButtonGroup::new("mode")
                .selected(self.selected)
                .size(self.size)
                .segment_width(self.segment_width)
                .disabled(self.disabled)
                .on_change(cx.listener(|harness, mode: &Mode, _, cx| {
                    harness.requests.push(*mode);
                    if harness.accepts {
                        harness.selected = Some(*mode);
                    }
                    cx.notify();
                }));
            if self.full_width {
                group = group.full_width();
            }
            if let Some(columns) = self.columns {
                group = group.columns(columns);
            }
            if let Some(handle) = &self.group_focus {
                group = group.track_focus(handle);
            }
            for (index, (mode, label)) in MODES.into_iter().enumerate() {
                if self.without_off && mode == Mode::Off {
                    continue;
                }
                let segment = Segment::new(mode, label)
                    .icon(probe(&self.icons[index]))
                    .disabled(self.disabled_mode == Some(mode));
                group = group.segment(if self.keyed { segment.id(label) } else { segment });
            }
            if self.reports_adaptive {
                group = group.segment(
                    Segment::new(Mode::Adaptive, "Adaptive")
                        .icon(probe(&self.icons[3]))
                        .selectable(false),
                );
            }
            div()
                .track_focus(&self.focus)
                .flex()
                .flex_col()
                .items_start()
                .child(
                    div()
                        .flex()
                        .w(px(600.))
                        .child(
                            div()
                                .relative()
                                .when(self.full_width, |frame| frame.flex_1())
                                .child(probe(&self.group))
                                .child(group),
                        )
                        .child(div().relative().size(px(20.)).child(probe(&self.neighbour))),
                )
                .child(Button::new("after").label("After").on_click(cx.listener(
                    |harness, _, _, _| {
                        harness.clicks_after += 1;
                    },
                )))
        }
    }

    fn open(cx: &mut TestAppContext, set_up: impl FnOnce(&mut Harness)) -> Stage<'_, Harness> {
        let mut stage = Stage::open(cx, |focus| {
            let mut harness = Harness::new(focus);
            set_up(&mut harness);
            harness
        });
        // The pointer rests over the first segment, which shows hover.
        stage.settle();
        stage
    }

    /// Where the segment at `index` shows its leading element.
    fn icon(stage: &mut Stage<'_, Harness>, index: usize) -> Bounds<Pixels> {
        stage.read(|harness| measured(&harness.icons[index]))
    }

    fn click(stage: &mut Stage<'_, Harness>, index: usize) {
        let center = icon(stage, index).center();
        stage.click(center);
    }

    fn selected(stage: &mut Stage<'_, Harness>) -> Option<Mode> {
        stage.read(|harness| harness.selected)
    }

    fn requests(stage: &mut Stage<'_, Harness>) -> Vec<Mode> {
        stage.read(|harness| harness.requests.clone())
    }

    #[gpui::test]
    fn clicking_a_segment_requests_its_value_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        click(&mut stage, 2);
        assert_eq!(requests(&mut stage), [Mode::Ambient]);
        // The selected segment has nothing to request.
        click(&mut stage, 2);
        assert_eq!(requests(&mut stage), [Mode::Ambient]);
        click(&mut stage, 1);
        assert_eq!(requests(&mut stage), [Mode::Ambient, Mode::Cancelling]);
    }

    #[gpui::test]
    fn selection_stays_where_the_caller_leaves_it(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.accepts = false);
        click(&mut stage, 1);
        click(&mut stage, 1);
        assert_eq!(selected(&mut stage), Some(Mode::Off));
        assert_eq!(requests(&mut stage), [Mode::Cancelling, Mode::Cancelling]);
    }

    /// The label of the segment that reports focus, if one does.
    fn focused_segment(stage: &mut Stage<'_, Harness>) -> Option<String> {
        stage
            .cx
            .update(|window, _| gpui_base::test_support::snapshots(window))
            .into_iter()
            .filter(|node| node.role() == Some(gpui::Role::RadioButton))
            .find(|node| node.focused() == Some(true))
            .and_then(|node| node.label().map(str::to_owned))
    }

    #[gpui::test]
    fn focus_follows_the_request_and_selection_follows_the_caller(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.accepts = false);
        stage.key("tab");
        assert_eq!(focused_segment(&mut stage).as_deref(), Some("Off"));

        // The caller declines: the key moved focus, the selection stayed.
        stage.key("right");
        assert_eq!(requests(&mut stage), [Mode::Cancelling]);
        assert_eq!(selected(&mut stage), Some(Mode::Off));
        assert_eq!(focused_segment(&mut stage).as_deref(), Some("Noise cancelling"));
        // The next key continues from the focused segment.
        stage.key("right");
        assert_eq!(requests(&mut stage), [Mode::Cancelling, Mode::Ambient]);
        assert_eq!(focused_segment(&mut stage).as_deref(), Some("Ambient"));

        // Leaving and entering again lands on the selected segment.
        stage.key("tab");
        stage.key("shift-tab");
        assert_eq!(focused_segment(&mut stage).as_deref(), Some("Off"));
    }

    #[gpui::test]
    fn a_group_without_a_handler_takes_focus_and_asks_for_nothing(cx: &mut TestAppContext) {
        struct Shown {
            focus: FocusHandle,
        }
        impl Render for Shown {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().track_focus(&self.focus).child(
                    ButtonGroup::new("mode")
                        .segments(MODES.map(|(mode, label)| Segment::new(mode, label)))
                        .selected(Mode::Off),
                )
            }
        }
        let mut stage = Stage::open(cx, |focus| Shown { focus });
        stage.key("tab");
        assert!(!stage.window_has_focus());
        let first = stage.semantics(segment_id(&"mode".into(), 0, None));
        assert_eq!((first.checked(), first.focused()), (Some(true), Some(true)));
        // Arrow keys move nothing, focus included.
        stage.key("right");
        assert_eq!(stage.semantics(segment_id(&"mode".into(), 0, None)).focused(), Some(true));
    }

    #[gpui::test]
    fn a_segment_with_an_id_keeps_focus_when_one_before_it_is_removed(cx: &mut TestAppContext) {
        for keyed in [true, false] {
            let mut stage = open(cx, |harness| {
                harness.keyed = keyed;
                harness.selected = Some(Mode::Cancelling);
            });
            stage.key("tab");
            assert_eq!(focused_segment(&mut stage).as_deref(), Some("Noise cancelling"));

            stage.change(|harness| harness.without_off = true);
            stage.draw();
            // Identified by position, focus stays with the second place,
            // which another option has taken.
            let expected = if keyed { "Noise cancelling" } else { "Ambient" };
            assert_eq!(focused_segment(&mut stage).as_deref(), Some(expected), "{keyed}");
        }
    }

    #[gpui::test]
    fn focus_given_to_the_group_goes_to_its_tab_stop(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.selected = Some(Mode::Ambient));
        let handle = stage.cx.update(|_, cx| cx.focus_handle());
        stage.change(|harness| harness.group_focus = Some(handle.clone()));
        assert!(!stage.cx.update(|window, cx| handle.contains_focused(window, cx)));

        stage.cx.update(|window, cx| handle.focus(window, cx));
        stage.draw();
        stage.draw();
        assert_eq!(focused_segment(&mut stage).as_deref(), Some("Ambient"));
        assert!(stage.cx.update(|window, cx| handle.contains_focused(window, cx)));
        assert!(!stage.cx.update(|window, _| handle.is_focused(window)));

        // The handle adds no stop: Tab leaves the group for the next control.
        stage.key("tab");
        stage.key("enter");
        assert_eq!(stage.read(|harness| harness.clicks_after), 1);
        assert!(!stage.cx.update(|window, cx| handle.contains_focused(window, cx)));
    }

    #[gpui::test]
    fn the_outline_surrounds_the_focused_segment_and_shows_only_for_the_keyboard(
        cx: &mut TestAppContext,
    ) {
        let controls = Tokens::DEFAULT.controls;
        let outset = px(controls.focus_outline_offset + controls.focus_outline_width);
        let mut stage = open(cx, |_| {});
        assert_eq!(stage.outlines(), []);
        // Focus that follows a click shows no outline.
        click(&mut stage, 1);
        assert_eq!(stage.outlines(), []);
        // The first key shows it, around the segment that has focus.
        stage.key("right");
        let segment = stage.semantics(segment_id(&"mode".into(), 2, None)).bounds();
        assert_eq!(stage.outlines(), [segment.dilate(outset)]);
    }

    #[gpui::test]
    fn disabling_a_held_segment_does_not_leave_it_pressed(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let position = icon(&mut stage, 1).center();
        stage.press(position);
        stage.settle();
        stage.change(|harness| harness.disabled = true);
        stage.release(position);
        stage.settle();
        stage.change(|harness| harness.disabled = false);
        // With the pointer away and at rest, a release elsewhere has
        // nothing to let go of.
        let elsewhere = gpui::point(position.x, position.y + px(200.));
        stage.move_to(elsewhere);
        stage.settle();
        stage.click(elsewhere);
        assert_eq!(stage.next_frame(), 0);
        assert_eq!(requests(&mut stage), []);
    }

    #[gpui::test]
    fn arrow_keys_move_selection_and_stop_at_the_ends(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.selected = Some(Mode::Cancelling));
        stage.key("tab");
        stage.key("right");
        assert_eq!(selected(&mut stage), Some(Mode::Ambient));
        stage.key("right");
        stage.key("down");
        assert_eq!(selected(&mut stage), Some(Mode::Ambient));
        assert_eq!(requests(&mut stage), [Mode::Ambient]);

        stage.key("left");
        stage.key("up");
        assert_eq!(selected(&mut stage), Some(Mode::Off));
        stage.key("left");
        assert_eq!(selected(&mut stage), Some(Mode::Off));

        stage.key("end");
        assert_eq!(selected(&mut stage), Some(Mode::Ambient));
        stage.key("home");
        assert_eq!(selected(&mut stage), Some(Mode::Off));
        assert_eq!(
            requests(&mut stage),
            [Mode::Ambient, Mode::Cancelling, Mode::Off, Mode::Ambient, Mode::Off]
        );
    }

    #[gpui::test]
    fn arrow_keys_with_a_modifier_are_left_to_the_application(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        stage.key("tab");
        stage.key("alt-right");
        stage.key("shift-end");
        assert_eq!(requests(&mut stage), []);
    }

    #[gpui::test]
    fn arrow_keys_pass_over_a_disabled_segment(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.disabled_mode = Some(Mode::Cancelling));
        click(&mut stage, 1);
        assert_eq!(requests(&mut stage), []);

        stage.key("tab");
        stage.key("right");
        assert_eq!(selected(&mut stage), Some(Mode::Ambient));
        stage.key("left");
        assert_eq!(selected(&mut stage), Some(Mode::Off));
    }

    #[gpui::test]
    fn the_group_is_one_tab_stop_at_the_selected_segment(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.selected = Some(Mode::Ambient));
        stage.key("tab");
        // Focus is on the last segment: there is a previous one but no next.
        stage.key("right");
        assert_eq!(requests(&mut stage), []);
        stage.key("left");
        assert_eq!(selected(&mut stage), Some(Mode::Cancelling));

        // The next stop is outside the group.
        stage.key("tab");
        stage.key("enter");
        assert_eq!(stage.read(|harness| harness.clicks_after), 1);
        stage.key("shift-tab");
        stage.key("left");
        assert_eq!(selected(&mut stage), Some(Mode::Off));
    }

    #[gpui::test]
    fn a_reported_value_can_be_left_but_not_chosen(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.reports_adaptive = true;
            harness.selected = Some(Mode::Adaptive);
        });
        // It is where Tab lands, so the keyboard can leave it.
        stage.key("tab");
        stage.key("left");
        assert_eq!(selected(&mut stage), Some(Mode::Ambient));

        stage.key("right");
        stage.key("end");
        click(&mut stage, 3);
        assert_eq!(selected(&mut stage), Some(Mode::Ambient));
        assert_eq!(requests(&mut stage), [Mode::Ambient]);
    }

    #[gpui::test]
    fn a_reported_value_that_is_selected_ignores_the_pointer(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.reports_adaptive = true;
            harness.selected = Some(Mode::Adaptive);
        });
        click(&mut stage, 3);
        assert_eq!(requests(&mut stage), []);
        click(&mut stage, 0);
        assert_eq!(requests(&mut stage), [Mode::Off]);
    }

    /// The checked, focused and disabled state each segment reports.
    fn reported(stage: &mut Stage<'_, Harness>, count: usize) -> Vec<(bool, bool, bool)> {
        (0..count)
            .map(|index| {
                let segment = stage.semantics(segment_id(&"mode".into(), index, None));
                assert_eq!(segment.role(), Some(gpui::Role::RadioButton));
                (
                    segment.checked() == Some(true),
                    segment.focused() == Some(true),
                    segment.disabled() == Some(true),
                )
            })
            .collect()
    }

    #[gpui::test]
    fn segments_report_radio_semantics_and_focus_follows_selection(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.disabled_mode = Some(Mode::Cancelling));
        let names: Vec<String> = (0..3)
            .map(|index| stage.semantics(segment_id(&"mode".into(), index, None)))
            .map(|segment| segment.label().unwrap_or_default().to_string())
            .collect();
        assert_eq!(names, ["Off", "Noise cancelling", "Ambient"]);

        let (rest, checked, focused, disabled) = (
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (false, false, true),
        );
        assert_eq!(reported(&mut stage, 3), [checked, disabled, rest]);
        stage.key("tab");
        assert_eq!(reported(&mut stage, 3), [focused, disabled, rest]);
        stage.key("right");
        assert_eq!(reported(&mut stage, 3), [rest, disabled, focused]);
    }

    #[gpui::test]
    fn segments_report_their_place_and_the_group_its_size(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let mut segments: Vec<_> = stage
            .accessibility_nodes(gpui::Role::RadioButton)
            .iter()
            .map(|segment| (segment["position_in_set"].as_u64(), segment["label"].clone()))
            .collect();
        segments.sort_by_key(|(position, _)| *position);
        // The tree counts from zero, and the platform adapters add one.
        assert_eq!(
            segments,
            [
                (Some(0), "Off".into()),
                (Some(1), "Noise cancelling".into()),
                (Some(2), "Ambient".into())
            ]
        );
        // The adapters read the size of a set from the container of its items.
        let groups = stage.accessibility_nodes(gpui::Role::RadioGroup);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["size_of_set"], 3);
    }

    #[gpui::test]
    fn a_reported_value_is_disabled_once_it_is_left(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.reports_adaptive = true;
            harness.selected = Some(Mode::Adaptive);
        });
        stage.key("tab");
        // Selected and focused, and not disabled: it reports the state.
        assert_eq!(reported(&mut stage, 4)[3], (true, true, false));
        stage.key("left");
        assert_eq!(reported(&mut stage, 4)[2], (true, true, false));
        // Focus has left it, so nothing keeps it in the focus order.
        stage.draw();
        assert_eq!(reported(&mut stage, 4)[3], (false, false, true));
    }

    #[gpui::test]
    fn a_disabled_group_ignores_pointer_and_keyboard(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| harness.disabled = true);
        click(&mut stage, 1);
        // Tab goes straight to the button after the group.
        stage.key("tab");
        stage.key("right");
        stage.key("enter");
        assert_eq!(requests(&mut stage), []);
        assert_eq!(stage.read(|harness| harness.clicks_after), 1);
    }

    #[gpui::test]
    fn equal_segments_share_the_width_whatever_their_labels(cx: &mut TestAppContext) {
        for full_width in [false, true] {
            let mut stage = open(cx, |harness| {
                harness.segment_width = SegmentWidth::Equal;
                harness.full_width = full_width;
                harness.selected = None;
            });
            let group = stage.read(|harness| measured(&harness.group));
            if full_width {
                assert_eq!(group.size.width, px(580.));
            } else {
                assert!(group.size.width < px(580.));
            }
            // The labels differ in length, yet the segments meet at thirds
            // of the group: a press just before a third reaches one segment
            // and a press just after it the next.
            let modes = MODES.map(|(mode, _)| mode);
            for boundary in 1..3 {
                let x = group.left() + group.size.width * (boundary as f32 / 3.0);
                for (offset, mode) in [(-4., modes[boundary - 1]), (4., modes[boundary])] {
                    stage.change(|harness| harness.selected = None);
                    stage.click(gpui::point(x + px(offset), group.center().y));
                    assert_eq!(selected(&mut stage), Some(mode), "{full_width} {boundary}");
                }
            }
        }
    }

    #[gpui::test]
    fn columns_lay_the_segments_out_in_rows_of_equal_cells(cx: &mut TestAppContext) {
        let tokens = Tokens::DEFAULT;
        let (target, gap) = (px(tokens.controls.min_target), px(tokens.segments.gap));
        let mut stage = open(cx, |harness| {
            harness.columns = Some(2);
            harness.full_width = true;
            harness.reports_adaptive = true;
        });
        let group = stage.read(|harness| measured(&harness.group));
        assert_eq!(group.size, gpui::size(px(580.), target * 2. + gap));
        let cells: Vec<Bounds<Pixels>> = (0..4)
            .map(|index| stage.semantics(segment_id(&"mode".into(), index, None)).bounds())
            .collect();
        let cell = gpui::size((px(580.) - gap) / 2., target);
        assert!(cells.iter().all(|bounds| bounds.size == cell), "{cells:?}");
        assert_eq!(cells[0].origin, group.origin);
        assert_eq!(cells[1].top(), cells[0].top());
        assert_eq!(cells[1].right(), group.right());
        assert_eq!(cells[2].left(), cells[0].left());
        assert_eq!(cells[2].top(), cells[0].bottom() + gap);
        assert_eq!(cells[3].bottom_right(), group.bottom_right());

        // The keys follow reading order across the rows.
        stage.key("tab");
        for _ in 0..2 {
            stage.key("right");
        }
        assert_eq!(selected(&mut stage), Some(Mode::Ambient));
        stage.key("up");
        assert_eq!(selected(&mut stage), Some(Mode::Cancelling));
    }

    #[gpui::test]
    fn the_last_segment_of_an_incomplete_row_reaches_its_end(cx: &mut TestAppContext) {
        let mut stage = open(cx, |harness| {
            harness.columns = Some(2);
            harness.full_width = true;
        });
        let group = stage.read(|harness| measured(&harness.group));
        let last = stage.semantics(segment_id(&"mode".into(), 2, None)).bounds();
        assert_eq!((last.left(), last.right()), (group.left(), group.right()));
        assert_eq!(last.bottom(), group.bottom());
    }

    #[gpui::test]
    fn columns_that_hold_every_segment_leave_a_single_row(cx: &mut TestAppContext) {
        let widths = |stage: &mut Stage<'_, Harness>| -> Vec<Pixels> {
            (0..3)
                .map(|index| stage.semantics(segment_id(&"mode".into(), index, None)).bounds())
                .map(|bounds| bounds.size.width)
                .collect()
        };
        let mut plain = open(cx, |_| {});
        let expected = (plain.read(|harness| measured(&harness.group)), widths(&mut plain));
        for columns in [0, 3, 7] {
            let mut stage = open(cx, |harness| harness.columns = Some(columns));
            let found = (stage.read(|harness| measured(&harness.group)), widths(&mut stage));
            assert_eq!(found, expected, "{columns}");
        }
    }

    #[gpui::test]
    fn a_group_fills_its_container_only_when_asked(cx: &mut TestAppContext) {
        let mut hugging = open(cx, |_| {});
        let (group, neighbour) =
            hugging.read(|harness| (measured(&harness.group), measured(&harness.neighbour)));
        assert!(group.size.width < px(580.));
        assert_eq!(neighbour.left(), group.right());

        let mut filling = open(cx, |harness| harness.full_width = true);
        let group = filling.read(|harness| measured(&harness.group));
        assert_eq!(group.size.width, px(580.));
    }

    #[gpui::test]
    fn every_segment_keeps_the_minimum_target(cx: &mut TestAppContext) {
        let target = px(Tokens::DEFAULT.controls.min_target);
        for size in [ControlSize::Regular, ControlSize::Compact] {
            let mut stage = open(cx, |harness| harness.size = size);
            let group = stage.read(|harness| measured(&harness.group));
            assert_eq!(group.size.height, target, "{size:?}");
            // Two pixels inside the group's top edge is above a compact
            // segment's container and still chooses the segment.
            let position = gpui::point(icon(&mut stage, 1).center().x, group.top() + px(2.));
            stage.click(position);
            assert_eq!(selected(&mut stage), Some(Mode::Cancelling), "{size:?}");
        }
    }

    #[gpui::test]
    fn pressing_and_selecting_move_no_box(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        let boxes = |harness: &Harness| {
            (
                measured(&harness.group),
                measured(&harness.neighbour),
                [0, 1, 2].map(|index| measured(&harness.icons[index])),
            )
        };
        let before = stage.read(boxes);
        let position = before.2[2].center();

        stage.press(position);
        for _ in 0..40 {
            stage.step();
            assert_eq!(stage.read(boxes), before);
        }
        stage.release(position);
        assert_eq!(selected(&mut stage), Some(Mode::Ambient));
        // Fill and corners travel to the selected state without resizing.
        for _ in 0..40 {
            stage.step();
            assert_eq!(stage.read(boxes), before);
        }
    }

    #[gpui::test]
    fn a_selection_change_animates_and_comes_to_rest(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        stage.key("tab");
        stage.key("right");
        assert!(stage.next_frame() > 0);

        stage.settle();
        stage.draw();
        assert_eq!(stage.next_frame(), 0);
    }

    #[gpui::test]
    fn reduced_motion_settles_a_selection_change_at_once(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        stage.cx.update(|_, cx| cx.set_reduce_motion(true));
        stage.key("tab");
        stage.key("right");
        assert_eq!(selected(&mut stage), Some(Mode::Cancelling));
        let quads = |stage: &mut Stage<'_, Harness>| {
            stage.cx.update(|window, _| format!("{:?}", window.painted_quads()))
        };
        let drawn = quads(&mut stage);
        // gpui-base asks for one frame to move the group's tab stop, and
        // nothing on screen changes in it.
        assert_eq!(stage.next_frame(), 1);
        stage.draw();
        assert_eq!(quads(&mut stage), drawn);
        assert_eq!(stage.next_frame(), 0);
    }

    #[gpui::test]
    fn a_selection_set_by_the_caller_needs_no_input(cx: &mut TestAppContext) {
        let mut stage = open(cx, |_| {});
        stage.change(|harness| harness.selected = Some(Mode::Ambient));
        assert!(stage.next_frame() > 0);
        stage.settle();
        // Tab follows the selection to its segment.
        stage.key("tab");
        stage.key("left");
        assert_eq!(selected(&mut stage), Some(Mode::Cancelling));
        assert_eq!(requests(&mut stage), [Mode::Cancelling]);
    }
}
