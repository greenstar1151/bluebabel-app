use std::collections::HashMap;
use std::process::Command;

use bluebabel_device_contract::{Availability, CloseReason, WriteOutcome};
use bluebabel_macos_rfcomm::{
    BluetoothAuthorization, PairedDevice, bluetooth_authorization, paired_devices,
};
use bluebabel_ui::{
    ActiveTheme, Button, ButtonVariant, ControlSize, IndicatorSize, LoadingIndicator, Radius,
    Snackbar, Space, Surface, Text, TextWeight, Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::icons::{Icon, status_mark};
use crate::live::{ConnectionOutcome, Phase};
use crate::session::{RequestError, RequestOutcome, accepts_write};
use crate::{DeviceSnapshot, DeviceView};

impl DeviceView {
    pub(super) fn load_paired_devices(&mut self, cx: &mut Context<Self>) {
        self.authorization = bluetooth_authorization();
        if is_authorization_blocked(self.authorization) {
            self.paired = None;
            self.schedule_live(cx);
            return;
        }
        let devices = paired_devices()
            .map(|mut devices| {
                devices.sort_by_cached_key(|device| {
                    (device.name.trim().to_lowercase(), device.address.clone())
                });
                devices
            })
            .map_err(|error| error.to_string());
        self.authorization = bluetooth_authorization();
        if is_authorization_blocked(self.authorization) {
            self.paired = None;
            self.schedule_live(cx);
            return;
        }
        if let Ok(devices) = &devices {
            if let Some(live) = &self.live {
                ensure_selection(&mut self.selected_address, devices, live);
            } else {
                preserve_selection(&mut self.selected_address, devices);
            }
        }
        self.paired = Some(devices);
        self.schedule_live(cx);
    }

    pub(super) fn render_live_workspace(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.paired.is_none() || is_authorization_blocked(self.authorization) {
            return self.render_onboarding(cx);
        }

        let theme = *cx.theme();
        let palette = theme.palette();

        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(px(236.))
                    .flex_none()
                    .h_full()
                    .border_r_1()
                    .border_color(palette.outline.opacity(0.6))
                    .child(self.render_sidebar(window, cx)),
            )
            .child(
                div()
                    .id("detail-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .px(theme.space(Space::ExtraLarge))
                    .pt(px(40.))
                    .pb(theme.space(Space::ExtraLarge))
                    .child(
                        div()
                            .mx_auto()
                            .max_w(px(520.))
                            .flex()
                            .flex_col()
                            .gap(theme.space(Space::Large))
                            .child(self.render_detail_pane(cx)),
                    ),
            )
            .into_any_element()
    }

    fn render_onboarding(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let palette = theme.palette();
        let denied = is_authorization_blocked(self.authorization);

        let (title, body, primary): (&str, &str, AnyElement) = if denied {
            (
                "Bluetooth access is off",
                "Turn on Bluetooth access for BlueBabel in System Settings to view your paired headphones.",
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space(Space::Small))
                    .child(
                        Button::new("open-privacy-settings")
                            .label("Open Privacy Settings")
                            .variant(ButtonVariant::Filled)
                            .on_click(|_, _, _| {
                                let _ = Command::new("open")
                                    .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Bluetooth")
                                    .spawn();
                            }),
                    )
                    .child(
                        Button::new("list-paired-devices")
                            .label("Check again")
                            .variant(ButtonVariant::Text)
                            .on_click(cx.listener(|view, _, _, cx| view.load_paired_devices(cx))),
                    )
                    .into_any_element(),
            )
        } else {
            (
                "BlueBabel",
                "Check battery levels and control noise modes for your paired headphones.",
                Button::new("list-paired-devices")
                    .label("Show paired devices")
                    .variant(ButtonVariant::Filled)
                    .on_click(cx.listener(|view, _, _, cx| view.load_paired_devices(cx)))
                    .into_any_element(),
            )
        };

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px(theme.space(Space::ExtraLarge))
            .pt(px(36.))
            .pb(theme.space(Space::ExtraLarge))
            .child(
                Surface::new()
                    .radius(Radius::ExtraLarge)
                    .w_full()
                    .max_w(px(400.))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(theme.space(Space::Large))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(48.))
                            .rounded_full()
                            .bg(palette.surface_raised)
                            .child(Icon::Headphones.render(24., palette.on_surface)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme.space(Space::Small))
                            .child(Text::heading(title).id("device-name"))
                            .child(Text::body(body).id("data-source").muted().wrap()),
                    )
                    .child(primary),
            )
            .into_any_element()
    }

    fn render_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let palette = theme.palette();
        let live = self.live.as_ref().expect("live state for sidebar");

        let refresh = Tooltip::new(
            "refresh-tooltip",
            "Refresh paired devices (⌘R)",
            Button::new("list-paired-devices")
                .icon(Icon::Refresh.render(16., palette.on_surface))
                .accessibility_label("Refresh paired devices")
                .variant(ButtonVariant::Text)
                .size(ControlSize::Compact)
                .on_click(cx.listener(|view, _, _, cx| view.load_paired_devices(cx))),
        );

        let content: AnyElement = match &self.paired {
            Some(Err(error)) => div()
                .px(theme.space(Space::Small))
                .child(
                    Surface::raised().child(
                        Text::label(format!("Couldn’t load devices. {error}"))
                            .id("paired-device-list-error")
                            .color(palette.error)
                            .wrap(),
                    ),
                )
                .into_any_element(),
            Some(Ok(devices)) if devices.is_empty() => div()
                .px(theme.space(Space::Small))
                .child(
                    Surface::raised()
                        .flex()
                        .flex_col()
                        .gap(theme.space(Space::ExtraSmall))
                        .child(Text::body("No paired devices").weight(TextWeight::Medium))
                        .child(
                            Text::label("Pair headphones in System Settings, then refresh.")
                                .id("paired-device-list-empty")
                                .muted()
                                .wrap(),
                        ),
                )
                .into_any_element(),
            Some(Ok(devices)) => self.render_device_groups(devices, live, window, cx),
            None => div().into_any_element(),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(px(36.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(theme.space(Space::Large))
                    .pb(theme.space(Space::Small))
                    .child(
                        Text::label("DEVICES")
                            .weight(TextWeight::Semibold)
                            .muted()
                            .id("bluetooth-heading"),
                    )
                    .child(refresh),
            )
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(theme.space(Space::Small))
                    .pb(theme.space(Space::Large))
                    .child(content),
            )
            .into_any_element()
    }

    fn render_device_groups(
        &self,
        devices: &[PairedDevice],
        live: &crate::live::Live,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *cx.theme();
        let palette = theme.palette();
        let labels = paired_label_map(devices);
        let (audio, other) = partition_devices(devices, live, self.selected_address.as_deref());
        let no_audio = audio.is_empty();
        let other_expanded = self.show_other_devices || no_audio;

        let mut list = div()
            .flex()
            .flex_col()
            .gap(theme.space(Space::ExtraSmall))
            .px(px(6.));

        if no_audio && !other.is_empty() {
            list = list.child(
                div()
                    .px(theme.space(Space::Small))
                    .pb(theme.space(Space::Small))
                    .child(Text::label("No audio devices found").muted()),
            );
        }

        for device in audio {
            list = list.child(self.render_device_row(
                device,
                &labels[&device.address],
                false,
                live,
                window,
                cx,
            ));
        }

        if !other.is_empty() {
            let count = other.len();
            if no_audio {
                list = list.child(
                    div()
                        .mt(theme.space(Space::Small))
                        .px(theme.space(Space::Small))
                        .py(theme.space(Space::ExtraSmall))
                        .child(
                            Text::label(format!("Other devices ({count})"))
                                .weight(TextWeight::Medium)
                                .muted(),
                        ),
                );
            } else {
                let chevron = if other_expanded {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                };
                let toggle_id: ElementId = "toggle-other-devices".into();
                let focus_handle = keyed_focus_handle(&toggle_id, window, cx);
                let focus_visible =
                    focus_handle.is_focused(window) && window.last_input_was_keyboard();
                list = list.child(
                    gpui_base::Button::new(toggle_id)
                        .track_focus(&focus_handle)
                        .accessibility_label(format!("Other devices ({count})"))
                        .aria_expanded(other_expanded)
                        .w_full()
                        .mt(theme.space(Space::Small))
                        .px(theme.space(Space::Small))
                        .py(theme.space(Space::Small))
                        .rounded(theme.radius(Radius::Small))
                        .border_2()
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
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.show_other_devices = !view.show_other_devices;
                            cx.notify();
                        }))
                        .child(chevron.render(14., palette.on_surface_muted))
                        .child(
                            Text::label(format!("Other devices ({count})"))
                                .weight(TextWeight::Medium)
                                .muted(),
                        ),
                );
            }
            if other_expanded {
                for device in other {
                    list = list.child(self.render_device_row(
                        device,
                        &labels[&device.address],
                        true,
                        live,
                        window,
                        cx,
                    ));
                }
            }
        }

        list.into_any_element()
    }

    fn render_device_row(
        &self,
        device: &PairedDevice,
        label: &str,
        muted_row: bool,
        live: &crate::live::Live,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *cx.theme();
        let palette = theme.palette();
        let selected = self.selected_address.as_deref() == Some(device.address.as_str());
        let phase = live.phase_for(&device.address);
        let stale = live.snapshot_is_stale_for(&device.address);
        let address = device.address.clone();

        let glyph = if muted_row && !device.is_audio_device() {
            Icon::Device
        } else if device.is_speaker() {
            Icon::Speaker
        } else {
            Icon::Headphones
        };
        let icon_color = if selected {
            palette.on_accent_surface
        } else if muted_row {
            palette.on_surface_muted
        } else {
            palette.on_surface
        };

        let subtitle = match phase {
            Phase::Ready => Some("Connected"),
            Phase::Discovering | Phase::Opening | Phase::Initializing => Some("Connecting…"),
            Phase::Idle if stale => Some("Last known"),
            Phase::Idle => None,
        };

        let trailing: Option<AnyElement> = match phase {
            Phase::Ready => Some(
                div()
                    .flex_none()
                    .size(px(8.))
                    .rounded_full()
                    .bg(palette.accent)
                    .into_any_element(),
            ),
            Phase::Discovering | Phase::Opening | Phase::Initializing => Some(
                LoadingIndicator::new(format!("rail-loading-{}", device.address), "Connecting")
                    .size(IndicatorSize::Inline)
                    .decorative(true)
                    .into_any_element(),
            ),
            Phase::Idle if stale => Some(
                div()
                    .flex_none()
                    .size(px(8.))
                    .rounded_full()
                    .border_1()
                    .border_color(palette.on_surface_muted)
                    .into_any_element(),
            ),
            Phase::Idle => None,
        };

        let title = if muted_row && !selected {
            Text::body(label.to_owned())
                .weight(TextWeight::Medium)
                .muted()
                .truncate()
        } else {
            Text::body(label.to_owned())
                .weight(TextWeight::Medium)
                .truncate()
        };

        let row_id = ElementId::Name(format!("device-row-{}", device.address).into());
        let focus_handle = keyed_focus_handle(&row_id, window, cx);
        let focus_visible = focus_handle.is_focused(window) && window.last_input_was_keyboard();
        let accessible_name = match subtitle {
            Some(status) => format!("{label}, {status}"),
            None => label.to_owned(),
        };

        let entity = cx.entity().downgrade();

        gpui_base::Toggle::new(row_id)
            .track_focus(&focus_handle)
            .pressed(selected)
            .accessibility_label(accessible_name)
            .w_full()
            .min_h(px(theme.tokens.controls.min_target))
            .px(theme.space(Space::Small))
            .py(theme.space(Space::Small))
            .rounded(theme.radius(Radius::Small))
            .border_2()
            .border_color(if focus_visible {
                palette.accent
            } else {
                transparent_black()
            })
            .flex()
            .items_center()
            .gap(theme.space(Space::Small))
            .cursor_pointer()
            .when(selected, |row| {
                row.bg(palette.accent_surface)
                    .text_color(palette.on_accent_surface)
            })
            .when(!selected, |row| {
                row.hover(|style| style.bg(palette.surface_raised))
            })
            .on_change(move |_, _, _, cx| {
                let address = address.clone();
                let _ = entity.update(cx, |view, cx| {
                    view.selected_address = Some(address);
                    cx.notify();
                });
            })
            .child(glyph.render(16., icon_color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(title)
                    .when_some(subtitle, |col, text| col.child(Text::label(text).muted())),
            )
            .children(trailing)
            .into_any_element()
    }

    fn render_detail_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let palette = theme.palette();
        let live = self.live.as_ref().expect("live state for detail");

        let selected = self
            .paired
            .as_ref()
            .and_then(|res| res.as_ref().ok())
            .and_then(|devices| selected_device(devices, self.selected_address.as_deref()));

        let Some(device) = selected else {
            return Surface::new()
                .radius(Radius::ExtraLarge)
                .flex()
                .flex_col()
                .items_center()
                .gap(theme.space(Space::Medium))
                .py(theme.space(Space::ExtraExtraLarge))
                .child(Icon::Headphones.render(32., palette.on_surface_muted))
                .child(Text::title("Select a device").id("device-name"))
                .child(
                    Text::body(
                        "Choose headphones from the sidebar to check battery and noise control.",
                    )
                    .id("data-source")
                    .muted()
                    .wrap(),
                )
                .into_any_element();
        };

        let address = device.address.as_str();
        let phase = live.phase_for(address);
        let snapshot = live.snapshot_for(address).cloned();
        let stale = live.snapshot_is_stale_for(address);
        let other_connected = live
            .active_address()
            .is_some_and(|active| active != address && live.phase() != Phase::Idle);

        let header =
            self.render_device_header(device, snapshot.as_ref(), phase, other_connected, cx);

        let mut column = div()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Large))
            .child(header);

        if let Some(snapshot) = snapshot.as_ref() {
            column = column
                .child(self.render_battery_card(snapshot, stale, cx))
                .child(self.render_noise_card(snapshot, stale, Some(address), cx))
                .children(self.render_firmware_footnote(snapshot));
        } else if matches!(
            phase,
            Phase::Discovering | Phase::Opening | Phase::Initializing
        ) {
            let phase_text = phase_detail_label(phase);
            column = column.child(
                Surface::new()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(theme.space(Space::Medium))
                    .py(theme.space(Space::ExtraExtraLarge))
                    .child(
                        LoadingIndicator::new("connecting-hero", phase_text)
                            .size(IndicatorSize::Large)
                            .contained(true),
                    )
                    .child(Text::body(phase_text).muted()),
            );
        } else {
            let mut prompt = Surface::new()
                .flex()
                .flex_col()
                .gap(theme.space(Space::ExtraSmall))
                .child(
                    Text::body("Connect to view battery and noise control.")
                        .muted()
                        .wrap(),
                );
            if !device.is_audio_device() {
                prompt = prompt.child(Text::label("Not listed as an audio device.").muted().wrap());
            }
            column = column.child(prompt);
        }

        column.into_any_element()
    }

    fn render_device_header(
        &self,
        device: &PairedDevice,
        snapshot: Option<&DeviceSnapshot>,
        phase: Phase,
        other_connected: bool,
        cx: &mut Context<Self>,
    ) -> Surface {
        let theme = *cx.theme();
        let palette = theme.palette();
        let live = self.live.as_ref().expect("live state");
        let address = device.address.clone();

        let fallback_name = if device.name.is_empty() {
            device.address.as_str()
        } else {
            device.name.as_str()
        };
        let name = snapshot
            .and_then(|s| s.identity.model_name.as_deref())
            .unwrap_or(fallback_name);

        let (status_label, status_detail) = match phase {
            Phase::Ready => ("Connected", "Connected"),
            Phase::Discovering | Phase::Opening | Phase::Initializing => {
                ("Connecting…", phase_detail_label(phase))
            }
            Phase::Idle => ("Not connected", "Not connected"),
        };

        let indicator: AnyElement = match phase {
            Phase::Discovering | Phase::Opening | Phase::Initializing => {
                LoadingIndicator::new("connection-progress", status_detail)
                    .size(IndicatorSize::Inline)
                    .decorative(true)
                    .into_any_element()
            }
            Phase::Ready => div()
                .flex_none()
                .size(px(8.))
                .rounded_full()
                .bg(palette.accent)
                .into_any_element(),
            Phase::Idle => div()
                .flex_none()
                .size(px(8.))
                .rounded_full()
                .border_1()
                .border_color(palette.on_surface_muted)
                .into_any_element(),
        };

        let error_outcome = live
            .connection_outcome_for(&address)
            .filter(|outcome| is_error_outcome(outcome));

        let action: AnyElement = match phase {
            Phase::Ready => Button::new("end-bluetooth-connection")
                .label("Disconnect")
                .accessibility_label("Disconnect headset")
                .variant(ButtonVariant::Tonal)
                .size(ControlSize::Compact)
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(live) = &mut view.live {
                        live.disconnect();
                    }
                    view.schedule_live(cx);
                }))
                .into_any_element(),
            Phase::Discovering | Phase::Opening | Phase::Initializing => {
                Button::new("end-bluetooth-connection")
                    .label("Cancel")
                    .accessibility_label("Cancel connecting")
                    .variant(ButtonVariant::Tonal)
                    .size(ControlSize::Compact)
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Some(live) = &mut view.live {
                            live.disconnect();
                        }
                        view.schedule_live(cx);
                    }))
                    .into_any_element()
            }
            Phase::Idle => {
                let button_label = if other_connected {
                    "Switch & Connect"
                } else if error_outcome.is_some() {
                    "Retry"
                } else {
                    "Connect"
                };
                let target_device = device.clone();
                Button::new("connect-selected-device")
                    .label(button_label)
                    .accessibility_label(format!("{button_label} {name}"))
                    .variant(ButtonVariant::Filled)
                    .size(ControlSize::Compact)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(live) = &mut view.live {
                            live.connect(&target_device);
                            view.schedule_live(cx);
                        }
                    }))
                    .into_any_element()
            }
        };

        let status_row = div()
            .flex()
            .items_center()
            .gap(theme.space(Space::Small))
            .child(indicator)
            .child(Text::body(status_label).id("data-source").muted());
        let status_line: AnyElement = if status_detail != status_label {
            Tooltip::new("connection-phase-tooltip", status_detail, status_row).into_any_element()
        } else {
            status_row.into_any_element()
        };

        let error_callout = error_outcome.map(|outcome| {
            Surface::raised()
                .flex()
                .items_center()
                .gap(theme.space(Space::Small))
                .child(Icon::Alert.render(16., palette.error))
                .child(
                    div().flex_1().min_w_0().child(
                        Text::body(outcome.to_string())
                            .id("connection-outcome")
                            .color(palette.error)
                            .wrap(),
                    ),
                )
        });

        Surface::new()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Medium))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(theme.space(Space::Medium))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(theme.space(Space::ExtraSmall))
                            .child(Text::heading(name.to_owned()).id("device-name").wrap())
                            .child(status_line),
                    )
                    .child(action),
            )
            .children(error_callout)
    }

    pub(super) fn noise_interaction(
        &self,
        device: &DeviceSnapshot,
        stale: bool,
        address: Option<&str>,
        cx: &Context<Self>,
    ) -> (bool, bool, Option<AnyElement>) {
        let theme = *cx.theme();
        let palette = theme.palette();
        let available = device.noise.availability == Availability::Available
            && !device.noise.options.is_empty();

        let (Some(live), Some(address)) = (self.live.as_ref(), address) else {
            let mark = available.then(|| {
                status_mark(
                    "noise-status",
                    Icon::ViewOnly,
                    "View only",
                    palette.on_surface_muted,
                    Some(palette.surface_raised),
                    None,
                    false,
                )
                .into_any_element()
            });
            return (false, false, mark);
        };

        let ready = live.phase_for(address) == Phase::Ready && !stale;
        let has_selectable = device
            .noise
            .options
            .iter()
            .any(|option| accepts_write(option.write, crate::EXPERIMENTAL_WRITES));
        let pending = live.pending_label_for(address);
        let can_write = ready && available && has_selectable && pending.is_none();
        let group_disabled = pending.is_some() || !ready;

        let mark: Option<AnyElement> = if let Some(label) = pending {
            Some(
                Tooltip::new(
                    "noise-status-tooltip",
                    format!("Switching to {label}"),
                    div()
                        .id("noise-status")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.))
                        .child(
                            LoadingIndicator::new("mode-pending", format!("Switching to {label}"))
                                .size(IndicatorSize::Inline),
                        ),
                )
                .into_any_element(),
            )
        } else if let Some(outcome) = live.mode_outcome_for(address) {
            let current_mode = device.noise_mode_label().unwrap_or("another mode");
            let (icon, tooltip, ink, bg, border, alert) = match outcome {
                RequestOutcome::Engine(WriteOutcome::Confirmed) => (
                    Icon::Check,
                    "Confirmed".to_owned(),
                    palette.on_accent_surface,
                    Some(palette.accent_surface),
                    None,
                    false,
                ),
                RequestOutcome::Engine(WriteOutcome::Different) => (
                    Icon::Return,
                    format!("Device reported {current_mode}"),
                    palette.on_surface,
                    Some(palette.surface_raised),
                    Some(palette.outline),
                    false,
                ),
                RequestOutcome::Engine(WriteOutcome::Refused) => (
                    Icon::Ban,
                    "Declined by device".to_owned(),
                    palette.error,
                    Some(palette.surface_raised),
                    None,
                    true,
                ),
                RequestOutcome::Engine(WriteOutcome::Unavailable) => (
                    Icon::Ban,
                    "Mode unavailable".to_owned(),
                    palette.error,
                    Some(palette.surface_raised),
                    None,
                    true,
                ),
                RequestOutcome::Unconfirmed => (
                    Icon::Question,
                    "No response from device".to_owned(),
                    palette.on_surface_muted,
                    Some(palette.surface_raised),
                    None,
                    true,
                ),
                RequestOutcome::Interrupted => (
                    Icon::LinkBroken,
                    "Connection interrupted".to_owned(),
                    palette.error,
                    Some(palette.surface_raised),
                    None,
                    true,
                ),
            };
            Some(
                status_mark("noise-status", icon, tooltip, ink, bg, border, alert)
                    .into_any_element(),
            )
        } else if stale && available {
            Some(
                status_mark(
                    "noise-status",
                    Icon::History,
                    "Last known",
                    palette.on_surface_muted,
                    Some(palette.surface_raised),
                    None,
                    false,
                )
                .into_any_element(),
            )
        } else if ready && available && !has_selectable {
            Some(
                status_mark(
                    "noise-status",
                    Icon::ViewOnly,
                    "View only",
                    palette.on_surface_muted,
                    Some(palette.surface_raised),
                    None,
                    false,
                )
                .into_any_element(),
            )
        } else {
            None
        };

        (can_write, group_disabled, mark)
    }

    pub(super) fn request_noise_mode(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = &mut self.live else {
            return;
        };
        if let Err(error) = live.set_mode(id) {
            Snackbar::new(mode_error_label(error)).show(window, cx);
        }
        self.schedule_live(cx);
    }
}

fn is_authorization_blocked(authorization: BluetoothAuthorization) -> bool {
    matches!(
        authorization,
        BluetoothAuthorization::Denied | BluetoothAuthorization::Restricted
    )
}

fn keyed_focus_handle(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), "focus".into()),
            cx,
            |_, cx| cx.focus_handle(),
        )
        .read(cx)
        .clone()
}

fn phase_detail_label(phase: Phase) -> &'static str {
    match phase {
        Phase::Discovering => "Checking Bluetooth services…",
        Phase::Opening => "Opening connection…",
        Phase::Initializing => "Reading settings…",
        Phase::Ready => "Connected",
        Phase::Idle => "Not connected",
    }
}

fn is_error_outcome(outcome: &ConnectionOutcome) -> bool {
    matches!(
        outcome,
        ConnectionOutcome::Failed(_)
            | ConnectionOutcome::TimedOut
            | ConnectionOutcome::Ended(_)
            | ConnectionOutcome::Closed(
                CloseReason::EngineEnd | CloseReason::IoError | CloseReason::ReadyTimeout
            )
    )
}

fn partition_devices<'a>(
    devices: &'a [PairedDevice],
    live: &crate::live::Live,
    selected: Option<&str>,
) -> (Vec<&'a PairedDevice>, Vec<&'a PairedDevice>) {
    let mut audio = Vec::new();
    let mut other = Vec::new();
    for device in devices {
        let keep_visible = device.is_audio_device()
            || live.active_address() == Some(device.address.as_str())
            || live.has_cached_snapshot(&device.address);
        if keep_visible {
            audio.push(device);
        } else {
            other.push(device);
        }
    }
    // Keep unclassified / LE devices above known non-audio peripherals (e.g. keyboards, mice).
    other.sort_by_key(|device| {
        let selected_first = selected != Some(device.address.as_str());
        let has_class = device.class_of_device.is_some();
        (selected_first, has_class)
    });
    (audio, other)
}

fn selected_device<'a>(
    devices: &'a [PairedDevice],
    address: Option<&str>,
) -> Option<&'a PairedDevice> {
    let address = address?;
    devices.iter().find(|device| device.address == address)
}

fn preserve_selection(selection: &mut Option<String>, devices: &[PairedDevice]) {
    if selected_device(devices, selection.as_deref()).is_none() {
        *selection = None;
    }
}

fn ensure_selection(
    selection: &mut Option<String>,
    devices: &[PairedDevice],
    live: &crate::live::Live,
) {
    preserve_selection(selection, devices);
    if selection.is_none() {
        let (audio, other) = partition_devices(devices, live, None);
        *selection = audio
            .first()
            .or_else(|| other.first())
            .map(|device| device.address.clone());
    }
}

fn paired_label_map(devices: &[PairedDevice]) -> HashMap<String, String> {
    let mut name_counts = HashMap::<String, usize>::new();
    for device in devices {
        *name_counts
            .entry(device.name.trim().to_lowercase())
            .or_default() += 1;
    }
    devices
        .iter()
        .map(|device| {
            let name = device.name.trim();
            let label = if name.is_empty() {
                format!("Unnamed device · {}", device.address)
            } else if name_counts[&name.to_lowercase()] > 1 {
                format!("{name} · {}", device.address)
            } else {
                name.to_owned()
            };
            (device.address.clone(), label)
        })
        .collect()
}

fn mode_error_label(error: RequestError) -> &'static str {
    match error {
        RequestError::NotReady => "Device isn’t ready yet.",
        RequestError::Unavailable => "Mode unavailable.",
        RequestError::Busy => "A mode change is already in progress.",
    }
}

#[cfg(test)]
mod tests {
    use super::{PairedDevice, paired_label_map, partition_devices, preserve_selection};
    use crate::live::Live;
    use crate::registry::Registry;

    fn paired(name: &str, address: &str, cod: Option<u32>) -> PairedDevice {
        PairedDevice {
            name: name.into(),
            address: address.into(),
            class_of_device: cod,
        }
    }

    #[test]
    fn includes_address_when_a_name_cannot_identify_the_device() {
        let devices = [
            paired("Headset", "AA", Some(0x240418)),
            paired(" headset ", "BB", Some(0x240418)),
            paired(" ", "CC", None),
            paired("Speaker", "DD", Some(0x240414)),
        ];
        let labels = paired_label_map(&devices);
        assert_eq!(labels["AA"], "Headset · AA");
        assert_eq!(labels["BB"], "headset · BB");
        assert_eq!(labels["CC"], "Unnamed device · CC");
        assert_eq!(labels["DD"], "Speaker");
    }

    #[test]
    fn partitions_audio_devices_first_and_orders_unclassified_before_peripherals() {
        let live = Live::new(Registry::new(&[]));
        let devices = [
            paired("Magic Keyboard", "KK", Some(0x002540)),
            paired("WH-1000XM6", "XM", Some(0x240418)),
            paired("BLE Earbuds", "LE", None),
        ];
        let (audio, other) = partition_devices(&devices, &live, None);
        assert_eq!(
            audio.iter().map(|d| d.address.as_str()).collect::<Vec<_>>(),
            ["XM"]
        );
        assert_eq!(
            other.iter().map(|d| d.address.as_str()).collect::<Vec<_>>(),
            ["LE", "KK"]
        );
    }

    #[test]
    fn refresh_retains_a_selected_address_only_while_it_is_present() {
        let mut selection = Some("AA".into());
        let renamed = paired("Renamed", "AA", Some(0x240418));
        preserve_selection(&mut selection, &[renamed]);
        assert_eq!(selection.as_deref(), Some("AA"));
        let replacement = paired("Renamed", "BB", Some(0x240418));
        preserve_selection(&mut selection, &[replacement]);
        assert_eq!(selection, None);
    }
}
