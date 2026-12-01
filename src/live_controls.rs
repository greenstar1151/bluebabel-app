use std::collections::HashMap;

use bluebabel_device_contract::{Availability, WriteOutcome};
use bluebabel_macos_rfcomm::{PairedDevice, paired_devices};
use bluebabel_ui::{
    ActiveTheme, Button, ButtonVariant, Select, SelectOption, Snackbar, Space, Surface, Text,
};
use gpui_kit::*;

use crate::DeviceView;
use crate::live::Phase;
use crate::session::{RequestError, RequestOutcome};

impl DeviceView {
    pub(super) fn display_source(&self) -> String {
        let Some(live) = &self.live else {
            return "Recorded session".into();
        };
        if live.device().is_none() {
            return String::new();
        }
        let phase = live.phase();
        let stale = live.snapshot_is_stale();
        let source = match phase {
            Phase::Idle if stale => "Last known readings",
            Phase::Idle => "Disconnected",
            Phase::Discovering => "Checking Bluetooth services…",
            Phase::Opening => "Opening Bluetooth connection…",
            Phase::Initializing => "Reading headset settings…",
            Phase::Ready => "Connected via Bluetooth",
        };
        if stale && phase != Phase::Idle {
            format!("{source} Last known readings shown.")
        } else {
            source.into()
        }
    }

    pub(super) fn render_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let live = self.live.as_ref().expect("live connection controls");
        let phase = live.phase();
        let theme = cx.theme();
        let action = if phase == Phase::Idle {
            let label = if self.paired.is_none() {
                "List paired devices"
            } else {
                "Refresh paired devices"
            };
            Button::new("list-paired-devices")
                .label(label)
                .variant(if self.paired.is_none() {
                    ButtonVariant::Filled
                } else {
                    ButtonVariant::Tonal
                })
                .on_click(cx.listener(|view, _, _, cx| {
                    let devices = paired_devices()
                        .map(|mut devices| {
                            devices.sort_by_cached_key(|device| {
                                (device.name.trim().to_lowercase(), device.address.clone())
                            });
                            devices
                        })
                        .map_err(|error| error.to_string());
                    if let Ok(devices) = &devices {
                        preserve_selection(&mut view.selected_address, devices);
                    }
                    view.paired = Some(devices);
                    view.schedule_live(cx);
                }))
        } else {
            let (label, accessibility_label) = match phase {
                Phase::Ready => ("Disconnect", "Disconnect headset"),
                _ => ("Cancel", "Cancel connecting to headset"),
            };
            Button::new("end-bluetooth-connection")
                .label(label)
                .accessibility_label(accessibility_label)
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(live) = &mut view.live {
                        live.disconnect();
                    }
                    view.schedule_live(cx);
                }))
        };

        let mut controls = Surface::new()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Small))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(theme.space(Space::Small))
                    .child(Text::title("Bluetooth").id("bluetooth-heading"))
                    .child(action),
            );
        if let Some(outcome) = live
            .connection_outcome()
            .map(ToString::to_string)
            .filter(|outcome| outcome != &self.display_source())
        {
            controls = controls.child(Text::body(outcome).id("connection-outcome").muted().wrap());
        }
        if phase == Phase::Idle {
            match &self.paired {
                None => {}
                Some(Err(error)) => {
                    controls = controls.child(
                        Text::body(format!("Couldn’t list paired devices. {error}"))
                            .id("paired-device-list-error")
                            .wrap(),
                    );
                }
                Some(Ok(devices)) if devices.is_empty() => {
                    controls = controls.child(
                        Text::body("No paired devices found. Pair a headset in System Settings, then refresh.")
                            .id("paired-device-list-empty")
                            .muted()
                            .wrap(),
                    );
                }
                Some(Ok(devices)) => {
                    controls = controls.child(self.paired_device_picker(devices, cx));
                }
            }
        }
        controls.into_any_element()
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
            .flex_col()
            .items_start()
            .gap(cx.theme().space(Space::Small))
            .child(picker)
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

    pub(super) fn render_mode_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let live = self.live.as_ref()?;
        let pending = live.pending_label();
        let feedback = pending
            .map(|label| format!("Requesting {label}…"))
            .or_else(|| {
                live.mode_outcome()
                    .map(|outcome| mode_outcome_label(outcome).into())
            });
        let options = live.snapshot().filter(|snapshot| {
            live.phase() == Phase::Ready
                && !live.snapshot_is_stale()
                && snapshot.noise.availability == Availability::Available
                && snapshot
                    .noise
                    .options
                    .iter()
                    .any(|option| option.selectable)
        });
        if options.is_none() && feedback.is_none() {
            return None;
        }

        let theme = cx.theme();
        let mut controls = div().flex().flex_col().gap(theme.space(Space::Small));
        if let Some(snapshot) = options {
            let buttons = snapshot
                .noise
                .options
                .iter()
                .filter(|option| option.selectable)
                .map(|option| {
                    let id = option.id.clone();
                    Button::new(format!("set-noise-mode-{id}"))
                        .label(option.label.clone())
                        .accessibility_label(format!("Set noise mode to {}", option.label))
                        .disabled(pending.is_some())
                        .on_click(cx.listener(move |view, _, window, cx| {
                            let Some(live) = &mut view.live else {
                                return;
                            };
                            if let Err(error) = live.set_mode(&id) {
                                Snackbar::new(mode_error_label(error)).show(window, cx);
                            }
                            view.schedule_live(cx);
                        }))
                });
            controls = controls.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme.space(Space::Small))
                    .children(buttons),
            );
        }
        if let Some(feedback) = feedback {
            controls = controls.child(
                Text::body(feedback)
                    .id("noise-request-status")
                    .muted()
                    .wrap(),
            );
        }
        Some(controls.into_any_element())
    }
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
