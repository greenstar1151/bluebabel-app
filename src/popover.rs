//! The popover layout of the device view, which the item in the menu bar or the
//! notification area opens.
//!
//! One panel holds the chosen device's connection, battery and noise control, the other
//! audio devices to choose from, and the way to the window. Its parts are set apart by
//! space and small labels instead of surfaces of their own, which a panel of this width
//! has no room for.

use bluebabel_rfcomm::PairedDevice;
use bluebabel_ui::{
    ActiveTheme, Button, ButtonVariant, ControlSize, ScrollArea, Space, Surface, Text, TextWeight,
};
use gpui_kit::*;

use crate::devices::Devices;
use crate::live_controls::{Selected, paired_label_map, partition_devices};
use crate::{CancelConnect, CloseWindow, DeviceView, Layout, RefreshDevices, shell};

/// The command that ends the app, in the word each platform uses for it.
const QUIT_LABEL: &str = if cfg!(target_os = "windows") {
    "Exit"
} else {
    "Quit"
};
/// The height a status mark takes beside a section's label.
const MARK_HEIGHT: f32 = 28.;

impl DeviceView {
    /// A view for a popover window that grows to its content, up to `max_height`.
    pub(crate) fn popover(
        devices: Entity<Devices>,
        max_height: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new(None, Some(devices), window, cx);
        view.layout = Layout::Popover {
            max_height,
            was_key: false,
        };
        // A click anywhere else takes the keyboard focus, and that closes the popover.
        cx.observe_window_activation(window, |view, window, _| {
            let Layout::Popover { was_key, .. } = &mut view.layout else {
                return;
            };
            if window.is_window_active() {
                *was_key = true;
            } else if *was_key {
                window.remove_window();
            }
        })
        .detach();
        view
    }

    pub(super) fn render_popover(
        &self,
        max_height: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *cx.theme();
        let palette = theme.palette();
        let devices = self.devices(cx);
        let listed = devices.paired().is_some() && !devices.is_authorization_blocked();
        let body = if listed {
            self.render_popover_devices(window, cx)
        } else {
            div()
                .p(theme.space(Space::Large))
                .child(self.render_onboarding_content(cx))
                .into_any_element()
        };
        let footer = self.render_popover_footer(listed, cx);

        let panel = Surface::floating()
            .padding(Space::None)
            .w_full()
            .max_h(max_height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                // The track starts below the rounded corner of the panel.
                ScrollArea::new("popover-scroll")
                    .min_h_0()
                    .scrollbar_inset_top(theme.space(Space::Small))
                    .child(body),
            )
            .child(footer);
        // Windows draws a border around the popover's window, rounds its corners and
        // casts its shadow, so the panel fills that window to its edges. On macOS the
        // window has no shape of its own, and the panel is all that shows of it.
        #[cfg(target_os = "windows")]
        let panel = panel.rounded_none().border_0();

        div()
            // The window takes the height of the panel, which follows what it shows.
            .on_children_prepainted(|children, window, cx| {
                let Some(panel) = children.first() else {
                    return;
                };
                shell::fit_popover(window, panel.size.height.ceil(), cx);
            })
            .id("popover")
            .track_focus(&self.focus)
            .size_full()
            .text_color(palette.on_surface)
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(cx.listener(|view, _: &RefreshDevices, _, cx| {
                view.load_paired_devices(cx);
            }))
            // Escape stops a connection attempt, and closes the popover when there is none.
            .on_action(cx.listener(|view, _: &CancelConnect, window, cx| {
                let cancelled =
                    view.update_devices(cx, |devices, cx| devices.cancel_connecting(cx));
                if cancelled != Some(true) {
                    window.remove_window();
                }
            }))
            .child(panel)
            .into_any_element()
    }

    fn render_popover_devices(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let palette = theme.palette();
        let inset = theme.space(Space::Large);
        let devices = self.devices(cx);
        let Some(paired) = devices.paired().cloned() else {
            return div().into_any_element();
        };
        let audio: Vec<PairedDevice> = paired.as_ref().map_or_else(
            |_| Vec::new(),
            |listed| {
                let (audio, _) = partition_devices(listed, devices.live(), None);
                audio.into_iter().cloned().collect()
            },
        );
        let selected = self.selected(cx);

        let mut column = div().flex().flex_col().gap(inset).py(inset);

        // Without an audio device there is no obvious one to show, so the list comes
        // first: every paired device, or why there are none.
        if audio.is_empty() {
            let has_rows = paired.as_ref().is_ok_and(|listed| !listed.is_empty());
            column = column.child(if has_rows {
                self.render_device_list(&paired, window, cx)
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.space(Space::ExtraSmall))
                    .px(inset)
                    .children(self.render_unlisted_notice(&paired, cx))
                    .into_any_element()
            });
        }

        if let Some(selected) = &selected {
            column = column.child(self.render_popover_device(selected, cx));
        }

        // The other audio devices follow the chosen one. Choosing one puts it in its place.
        let others: Vec<&PairedDevice> = audio
            .iter()
            .filter(|device| Some(device.address.as_str()) != self.selected_address.as_deref())
            .collect();
        if !others.is_empty()
            && let Ok(listed) = &paired
        {
            let labels = paired_label_map(listed);
            let mut rows = div()
                .flex()
                .flex_col()
                .gap(theme.space(Space::ExtraSmall))
                // A row's own padding brings its icon to the inset of the panel.
                .px(px(6.))
                .pt(theme.space(Space::Small))
                .border_t_1()
                .border_color(palette.outline);
            for device in others {
                rows = rows.child(self.render_device_row(
                    device,
                    &labels[&device.address],
                    false,
                    window,
                    cx,
                ));
            }
            // The rows end the body; their own padding stands in for the panel's.
            column = column.pb(theme.space(Space::Small)).child(rows);
        }

        column.into_any_element()
    }

    /// The chosen device: its connection, then what it has reported.
    fn render_popover_device(&self, selected: &Selected, cx: &mut Context<Self>) -> Div {
        let theme = *cx.theme();
        let mut column = div()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Large))
            .px(theme.space(Space::Large))
            .child(self.render_device_header(selected, cx));

        let Some(snapshot) = selected.snapshot.as_ref() else {
            // The header already shows a connection in progress.
            if !selected.is_connecting() {
                let prompt = self.render_connect_prompt(selected);
                if !prompt.is_empty() {
                    column = column.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme.space(Space::ExtraSmall))
                            .children(prompt),
                    );
                }
            }
            return column;
        };

        let stale = selected.stale;
        let noise = self.noise_parts(
            snapshot,
            stale,
            Some(selected.device.address.as_str()),
            true,
            cx,
        );
        // The header names the device as it is paired, so the model is worth a line
        // only when it says something else.
        let model = snapshot
            .identity
            .model_name
            .as_deref()
            .filter(|model| *model != selected.label);
        let firmware = snapshot
            .identity
            .firmware
            .as_deref()
            .map(|firmware| format!("Firmware {firmware}"));
        let about = match (model, firmware) {
            (Some(model), Some(firmware)) => Some(format!("{model} · {firmware}")),
            (Some(model), None) => Some(model.to_owned()),
            (None, firmware) => firmware,
        };

        column
            .child(
                section(
                    "Battery",
                    "battery-heading",
                    self.render_battery_stale_mark(snapshot, stale, cx),
                    cx,
                )
                .child(self.render_battery_meters(snapshot, stale, cx)),
            )
            .child(
                section("Noise control", "noise-heading", noise.mark, cx)
                    .child(noise.control)
                    .children(
                        noise
                            .note
                            .map(|note| Text::label(note).id("noise-restriction").muted().wrap()),
                    ),
            )
            .children(about.map(|about| Text::label(about).id("device-about").muted().wrap()))
    }

    fn render_popover_footer(&self, listed: bool, cx: &mut Context<Self>) -> Div {
        let theme = *cx.theme();
        let palette = theme.palette();
        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme.space(Space::Small))
            // A text button's own padding brings its label to the inset of the panel.
            .px(theme.space(Space::Large) - px(theme.tokens.controls.compact.padding))
            .py(theme.space(Space::Small))
            .border_t_1()
            .border_color(palette.outline)
            .child(
                Button::new("open-window")
                    .label("Open BlueBabel")
                    .variant(ButtonVariant::Text)
                    .size(ControlSize::Compact)
                    .on_click(|_, window, cx| {
                        window.remove_window();
                        cx.defer(shell::show_window);
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space(Space::ExtraSmall))
                    .children(listed.then(|| self.render_refresh_button(cx)))
                    .child(
                        Button::new("quit")
                            .label(QUIT_LABEL)
                            .accessibility_label(format!("{QUIT_LABEL} BlueBabel"))
                            .variant(ButtonVariant::Text)
                            .size(ControlSize::Compact)
                            .on_click(|_, _, cx| cx.quit()),
                    ),
            )
    }
}

/// A part of the panel under a small label. The label's row is as tall as a status mark,
/// so a mark that comes and goes moves nothing below it.
fn section(label: &'static str, id: &'static str, mark: Option<AnyElement>, cx: &App) -> Div {
    let theme = *cx.theme();
    div()
        .flex()
        .flex_col()
        .gap(theme.space(Space::ExtraSmall))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .min_h(px(MARK_HEIGHT))
                .gap(theme.space(Space::Small))
                .child(Text::label(label).id(id).weight(TextWeight::Medium))
                .children(mark),
        )
}
