use std::collections::HashMap;

use bluebabel_device_contract::{Availability, CloseReason, WriteOutcome};
use bluebabel_macos_rfcomm::{PairedDevice, paired_devices};
use bluebabel_ui::{
    ActiveTheme, Button, ButtonVariant, ControlSize, LoadingIndicator, Select, SelectOption,
    Snackbar, Space, Surface, Text,
};
use gpui_kit::*;

use crate::live::{ConnectionOutcome, Phase};
use crate::session::{RequestError, RequestOutcome};
use crate::{DeviceSnapshot, DeviceView};

impl DeviceView {
    pub(super) fn display_source(&self, snapshot: Option<&DeviceSnapshot>) -> String {
        let Some(live) = &self.live else {
            return "Recorded session".into();
        };
        if live.device().is_none() {
            return String::new();
        }
        let phase = live.phase();
        let stale = live.snapshot_is_stale();
        let firmware = snapshot.and_then(|s| s.identity.firmware.as_deref());
        let source = match phase {
            Phase::Idle if stale => "Disconnected · Last known readings".to_owned(),
            Phase::Idle => "Disconnected".to_owned(),
            Phase::Discovering => "Checking Bluetooth services…".to_owned(),
            Phase::Opening => "Opening Bluetooth connection…".to_owned(),
            Phase::Initializing => "Reading headset settings…".to_owned(),
            Phase::Ready => match firmware {
                Some(version) => format!("Connected · Firmware {version}"),
                None => "Connected".to_owned(),
            },
        };
        if stale && phase != Phase::Idle {
            format!("{source} · Last known readings shown")
        } else {
            source
        }
    }

    pub(super) fn render_live_header(
        &self,
        snapshot: Option<&DeviceSnapshot>,
        cx: &mut Context<Self>,
    ) -> Surface {
        let live = self.live.as_ref().expect("live connection state");
        let theme = *cx.theme();
        let palette = theme.palette();

        let Some(device) = live.device() else {
            return self.render_setup_card(cx);
        };

        let phase = live.phase();
        let fallback_name = if device.name.is_empty() {
            device.address.as_str()
        } else {
            device.name.as_str()
        };
        let name = snapshot
            .and_then(|s| s.identity.model_name.as_deref())
            .unwrap_or(fallback_name);
        let status_text = self.display_source(snapshot);

        let indicator: AnyElement = match phase {
            Phase::Discovering | Phase::Opening | Phase::Initializing => {
                LoadingIndicator::new("connection-progress", status_text.clone())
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

        let action = (phase != Phase::Idle).then(|| {
            let (label, accessibility_label) = match phase {
                Phase::Ready => ("Disconnect", "Disconnect headset"),
                _ => ("Cancel", "Cancel connecting to headset"),
            };
            Button::new("end-bluetooth-connection")
                .label(label)
                .accessibility_label(accessibility_label)
                .variant(ButtonVariant::Tonal)
                .size(ControlSize::Compact)
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(live) = &mut view.live {
                        live.disconnect();
                    }
                    view.schedule_live(cx);
                }))
        });

        let error_callout = live
            .connection_outcome()
            .filter(|outcome| is_error_outcome(outcome))
            .map(|outcome| {
                Surface::raised().child(
                    Text::body(outcome.to_string())
                        .id("connection-outcome")
                        .color(palette.error)
                        .wrap(),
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
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme.space(Space::Small))
                                    .child(indicator)
                                    .child(div().min_w_0().flex_1().child(
                                        Text::body(status_text).id("data-source").muted().wrap(),
                                    )),
                            ),
                    )
                    .children(action),
            )
            .children(error_callout)
    }

    fn render_setup_card(&self, cx: &mut Context<Self>) -> Surface {
        let theme = *cx.theme();
        let refresh = self.paired.is_some().then(|| self.refresh_button(cx));
        let body = self.render_paired_section(cx);

        Surface::new()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Large))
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
                            .child(Text::heading("BlueBabel").id("device-name"))
                            .child(
                                Text::body(
                                    "Connect a paired headset to view battery and noise control.",
                                )
                                .id("data-source")
                                .muted()
                                .wrap(),
                            ),
                    )
                    .children(refresh),
            )
            .child(body)
    }

    pub(super) fn render_device_switcher(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let live = self.live.as_ref()?;
        if live.device().is_none() || live.phase() != Phase::Idle {
            return None;
        }
        let theme = *cx.theme();
        let refresh = self.paired.is_some().then(|| self.refresh_button(cx));
        Some(
            Surface::new()
                .flex()
                .flex_col()
                .gap(theme.space(Space::Medium))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme.space(Space::Small))
                        .child(Text::title("Bluetooth").id("bluetooth-heading"))
                        .children(refresh),
                )
                .child(self.render_paired_section(cx))
                .into_any_element(),
        )
    }

    fn refresh_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("list-paired-devices")
            .label("Refresh")
            .accessibility_label("Refresh paired devices")
            .variant(ButtonVariant::Text)
            .size(ControlSize::Compact)
            .on_click(cx.listener(|view, _, _, cx| view.load_paired_devices(cx)))
    }

    fn load_paired_devices(&mut self, cx: &mut Context<Self>) {
        let devices = paired_devices()
            .map(|mut devices| {
                devices.sort_by_cached_key(|device| {
                    (device.name.trim().to_lowercase(), device.address.clone())
                });
                devices
            })
            .map_err(|error| error.to_string());
        if let Ok(devices) = &devices {
            preserve_selection(&mut self.selected_address, devices);
        }
        self.paired = Some(devices);
        self.schedule_live(cx);
    }

    fn render_paired_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let palette = theme.palette();
        match &self.paired {
            None => Surface::raised()
                .flex()
                .flex_col()
                .items_start()
                .gap(theme.space(Space::Medium))
                .child(
                    Text::body(
                        "Pair your headphones or earbuds in System Settings, then load your paired devices.",
                    )
                    .muted()
                    .wrap(),
                )
                .child(
                    Button::new("list-paired-devices")
                        .label("List paired devices")
                        .variant(ButtonVariant::Filled)
                        .on_click(cx.listener(|view, _, _, cx| view.load_paired_devices(cx))),
                )
                .into_any_element(),
            Some(Err(error)) => Surface::raised()
                .child(
                    Text::body(format!("Couldn’t list paired devices. {error}"))
                        .id("paired-device-list-error")
                        .color(palette.error)
                        .wrap(),
                )
                .into_any_element(),
            Some(Ok(devices)) if devices.is_empty() => Surface::raised()
                .child(
                    Text::body(
                        "No paired devices found. Pair a headset in System Settings, then refresh.",
                    )
                    .id("paired-device-list-empty")
                    .muted()
                    .wrap(),
                )
                .into_any_element(),
            Some(Ok(devices)) => self.paired_device_picker(devices, cx).into_any_element(),
        }
    }

    fn paired_device_picker(
        &self,
        devices: &[PairedDevice],
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let selected = selected_device(devices, self.selected_address.as_deref());
        let mut picker = Select::new("paired-device-picker", "Paired Bluetooth device")
            .placeholder("Choose a paired device")
            .full_width()
            .options(
                paired_labels(devices)
                    .map(|(device, label)| SelectOption::new(device.address.clone(), label)),
            )
            .on_change(cx.listener(|view, address: &String, _, cx| {
                view.selected_address = Some(address.clone());
                cx.notify();
            }));
        if let Some(device) = selected {
            picker = picker.selected(device.address.clone());
        }

        div()
            .flex()
            .items_center()
            .gap(cx.theme().space(Space::Small))
            .child(div().flex_1().min_w_0().child(picker))
            .child(
                Button::new("connect-selected-device")
                    .label("Connect")
                    .accessibility_label("Connect to selected device")
                    .variant(ButtonVariant::Filled)
                    .disabled(selected.is_none())
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let (Some(Ok(devices)), Some(live)) = (&view.paired, &mut view.live)
                            && live.phase() == Phase::Idle
                            && let Some(device) =
                                selected_device(devices, view.selected_address.as_deref())
                        {
                            live.connect(device);
                            view.schedule_live(cx);
                        }
                    })),
            )
    }

    pub(super) fn noise_interaction(
        &self,
        device: &DeviceSnapshot,
        stale: bool,
        cx: &Context<Self>,
    ) -> (bool, bool, Option<AnyElement>) {
        let theme = *cx.theme();
        let palette = theme.palette();
        let Some(live) = self.live.as_ref() else {
            let available = device.noise.availability == Availability::Available
                && !device.noise.options.is_empty();
            let footer = available.then(|| {
                Text::label("Captured from the bundled headset recording.")
                    .id("noise-request-status")
                    .muted()
                    .wrap()
                    .into_any_element()
            });
            return (false, false, footer);
        };

        let ready = live.phase() == Phase::Ready && !stale;
        let available = device.noise.availability == Availability::Available
            && !device.noise.options.is_empty();
        let has_selectable = device.noise.options.iter().any(|option| option.selectable);
        let pending = live.pending_label();
        let can_write = ready && available && has_selectable && pending.is_none();
        // Keep read-only connected sessions un-dimmed so the reported mode stays highlighted.
        let group_disabled = pending.is_some() || !ready;

        let footer = if let Some(label) = pending {
            Some(
                div()
                    .id("noise-request-status")
                    .flex()
                    .items_center()
                    .gap(theme.space(Space::Small))
                    .child(
                        LoadingIndicator::new("mode-pending", format!("Switching to {label}"))
                            .decorative(true),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(Text::label(format!("Switching to {label}…")).muted().wrap()),
                    )
                    .into_any_element(),
            )
        } else if let Some(outcome) = live.mode_outcome() {
            let text = Text::label(mode_outcome_label(outcome))
                .id("noise-request-status")
                .wrap();
            let styled = if is_error_mode_outcome(outcome) {
                text.color(palette.error)
            } else {
                text.muted()
            };
            Some(styled.into_any_element())
        } else if ready && available && !has_selectable {
            Some(
                Text::label("Reported by headset · mode switching is read-only for this plugin.")
                    .id("noise-request-status")
                    .muted()
                    .wrap()
                    .into_any_element(),
            )
        } else if stale && available {
            Some(
                Text::label("Last reported mode before disconnect.")
                    .id("noise-request-status")
                    .muted()
                    .wrap()
                    .into_any_element(),
            )
        } else {
            None
        };

        (can_write, group_disabled, footer)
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

fn is_error_outcome(outcome: &ConnectionOutcome) -> bool {
    matches!(
        outcome,
        ConnectionOutcome::Failed(_)
            | ConnectionOutcome::TimedOut
            | ConnectionOutcome::Closed(CloseReason::EngineEnd | CloseReason::IoError)
    )
}

fn is_error_mode_outcome(outcome: RequestOutcome) -> bool {
    matches!(
        outcome,
        RequestOutcome::Engine(WriteOutcome::Refused | WriteOutcome::Unavailable)
            | RequestOutcome::Unconfirmed
            | RequestOutcome::Interrupted
    )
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

fn paired_labels(devices: &[PairedDevice]) -> impl Iterator<Item = (&PairedDevice, String)> {
    let mut name_counts = HashMap::<String, usize>::new();
    for device in devices {
        *name_counts
            .entry(device.name.trim().to_lowercase())
            .or_default() += 1;
    }
    devices.iter().map(move |device| {
        let name = device.name.trim();
        let label = if name.is_empty() {
            format!("Unnamed device · {}", device.address)
        } else if name_counts[&name.to_lowercase()] > 1 {
            format!("{name} · {}", device.address)
        } else {
            name.to_owned()
        };
        (device, label)
    })
}

fn mode_outcome_label(outcome: RequestOutcome) -> &'static str {
    match outcome {
        RequestOutcome::Engine(WriteOutcome::Confirmed) => "Mode confirmed by the headset.",
        RequestOutcome::Engine(WriteOutcome::Different) => "The headset reported a different mode.",
        RequestOutcome::Engine(WriteOutcome::Refused) => "The headset declined the mode change.",
        RequestOutcome::Engine(WriteOutcome::Unavailable) => "That mode is unavailable.",
        RequestOutcome::Unconfirmed => "The headset did not confirm the mode change.",
        RequestOutcome::Interrupted => {
            "The connection ended before the headset confirmed the mode change."
        }
    }
}

fn mode_error_label(error: RequestError) -> &'static str {
    match error {
        RequestError::NotReady => "The headset connection is not ready.",
        RequestError::Unavailable => "That mode is unavailable.",
        RequestError::Busy => "A mode change is already in progress.",
    }
}

#[cfg(test)]
mod tests {
    use super::{PairedDevice, paired_labels, preserve_selection};

    #[test]
    fn includes_address_when_a_name_cannot_identify_the_device() {
        let devices = [
            PairedDevice {
                name: "Headset".into(),
                address: "AA".into(),
            },
            PairedDevice {
                name: " headset ".into(),
                address: "BB".into(),
            },
            PairedDevice {
                name: " ".into(),
                address: "CC".into(),
            },
            PairedDevice {
                name: "Speaker".into(),
                address: "DD".into(),
            },
        ];
        let labels: Vec<_> = paired_labels(&devices).map(|(_, label)| label).collect();
        assert_eq!(
            labels,
            [
                "Headset · AA",
                "headset · BB",
                "Unnamed device · CC",
                "Speaker"
            ]
        );
    }

    #[test]
    fn refresh_retains_a_selected_address_only_while_it_is_present() {
        let mut selection = Some("AA".into());
        let renamed = PairedDevice {
            name: "Renamed".into(),
            address: "AA".into(),
        };
        preserve_selection(&mut selection, &[renamed]);
        assert_eq!(selection.as_deref(), Some("AA"));
        let replacement = PairedDevice {
            name: "Renamed".into(),
            address: "BB".into(),
        };
        preserve_selection(&mut selection, &[replacement]);
        assert_eq!(selection, None);
    }
}
