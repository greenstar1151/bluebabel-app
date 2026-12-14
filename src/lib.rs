mod icons;
#[cfg(target_os = "macos")]
mod live;
#[cfg(target_os = "macos")]
mod live_controls;
pub mod registry;
pub mod session;
mod snapshot;
pub mod trace;

use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::time::Duration;

use bluebabel_device_contract::{Availability, Component, PlacementState, Restriction};
use bluebabel_ui::{
    ActiveTheme, Battery, BatteryRow, ButtonGroup, ControlSize, Segment, SegmentWidth, Space,
    Surface, Text, TextWeight, Theme,
};
#[cfg(target_os = "macos")]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use icons::{Icon, status_mark};
use registry::{Registration, Registry};

/// The app offers no opt-in for experimental writes, so options a plugin has not
/// verified on the connected model stay read-only.
const EXPERIMENTAL_WRITES: bool = false;
pub use snapshot::{DeviceSnapshot, Recording};

#[cfg(target_os = "macos")]
gpui_kit::actions!(
    bluebabel,
    [Quit, CloseWindow, RefreshDevices, CancelConnect]
);

struct DeviceView {
    recording: Option<DeviceSnapshot>,
    focus: FocusHandle,
    #[cfg(target_os = "macos")]
    live: Option<live::Live>,
    #[cfg(target_os = "macos")]
    authorization: bluebabel_macos_rfcomm::BluetoothAuthorization,
    #[cfg(target_os = "macos")]
    paired: Option<Result<Vec<bluebabel_macos_rfcomm::PairedDevice>, String>>,
    #[cfg(target_os = "macos")]
    selected_address: Option<String>,
    #[cfg(target_os = "macos")]
    show_other_devices: bool,
    #[cfg(target_os = "macos")]
    wait_task: Option<Task<()>>,
    #[cfg(target_os = "macos")]
    confirm_fade_task: Option<Task<()>>,
}

impl DeviceView {
    fn new(
        recording: Option<DeviceSnapshot>,
        #[cfg(target_os = "macos")] live: Option<live::Live>,
        #[cfg(target_os = "macos")] authorization: bluebabel_macos_rfcomm::BluetoothAuthorization,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_appearance(window, |_, window, cx| {
            Theme::set_appearance(window.appearance(), cx);
        })
        .detach();
        cx.on_focus_lost(window, |view, window, cx| view.focus.focus(window, cx))
            .detach();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        DeviceView {
            recording,
            focus,
            #[cfg(target_os = "macos")]
            live,
            #[cfg(target_os = "macos")]
            authorization,
            #[cfg(target_os = "macos")]
            paired: None,
            #[cfg(target_os = "macos")]
            selected_address: None,
            #[cfg(target_os = "macos")]
            show_other_devices: false,
            #[cfg(target_os = "macos")]
            wait_task: None,
            #[cfg(target_os = "macos")]
            confirm_fade_task: None,
        }
    }

    #[cfg(target_os = "macos")]
    fn schedule_live(&mut self, cx: &mut Context<Self>) {
        self.sync_confirm_fade(cx);
        self.wait_task = self
            .live
            .as_mut()
            .and_then(live::Live::next_wait)
            .map(|wait| {
                cx.spawn(async move |view, cx| {
                    let activity = async {
                        let _ = wait.activity.recv().await;
                        live::Trigger::Activity
                    };
                    let trigger = if let Some(deadline) = wait.deadline {
                        let delay = deadline.saturating_duration_since(std::time::Instant::now());
                        if delay.is_zero() {
                            live::Trigger::Timer
                        } else {
                            let timer = cx.background_executor().timer(delay);
                            futures_lite::future::or(
                                async {
                                    timer.await;
                                    live::Trigger::Timer
                                },
                                activity,
                            )
                            .await
                        }
                    } else {
                        activity.await
                    };
                    let _ = view.update(cx, |view, cx| {
                        if view
                            .live
                            .as_mut()
                            .is_some_and(|live| live.drive(wait.ticket, trigger))
                        {
                            view.schedule_live(cx);
                        }
                    });
                })
            });
        cx.notify();
    }

    #[cfg(target_os = "macos")]
    fn sync_confirm_fade(&mut self, cx: &mut Context<Self>) {
        use bluebabel_device_contract::WriteOutcome;
        use session::RequestOutcome;

        let confirmed = self.live.as_ref().is_some_and(|live| {
            live.mode_outcome() == Some(RequestOutcome::Engine(WriteOutcome::Confirmed))
        });
        if confirmed {
            if self.confirm_fade_task.is_none() {
                self.confirm_fade_task = Some(cx.spawn(async move |view, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1_600))
                        .await;
                    let _ = view.update(cx, |view, cx| {
                        view.confirm_fade_task = None;
                        if let Some(live) = &mut view.live
                            && live.mode_outcome()
                                == Some(RequestOutcome::Engine(WriteOutcome::Confirmed))
                        {
                            live.clear_mode_outcome();
                            cx.notify();
                        }
                    });
                }));
            }
        } else {
            self.confirm_fade_task = None;
        }
    }

    fn render_preview_header(
        &self,
        device: Option<&DeviceSnapshot>,
        cx: &Context<Self>,
    ) -> Surface {
        let theme = *cx.theme();
        let palette = theme.palette();
        let name = device
            .and_then(|snapshot| snapshot.identity.model_name.as_deref())
            .unwrap_or("Unknown device");
        Surface::new().flex().flex_col().child(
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
                            Text::body("Sample session")
                                .id("data-source")
                                .muted()
                                .wrap(),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .rounded_full()
                        .bg(palette.accent_surface)
                        .text_color(palette.on_accent_surface)
                        .px(theme.space(Space::Small))
                        .py(px(2.))
                        .child(Text::label("Preview").weight(TextWeight::Medium)),
                ),
        )
    }

    fn render_battery_card(
        &self,
        device: &DeviceSnapshot,
        stale: bool,
        cx: &Context<Self>,
    ) -> Surface {
        let theme = *cx.theme();
        let palette = theme.palette();
        let readings = &device.battery.readings;
        let body = if readings.is_empty() {
            div()
                .flex()
                .flex_col()
                .gap(theme.space(Space::ExtraSmall))
                .child(
                    Battery::new("battery-unknown")
                        .accessibility_label("Battery")
                        .level(None)
                        .stale(stale)
                        .full_width(),
                )
                .child(
                    Text::label("Waiting for battery level")
                        .id("battery-unavailable")
                        .muted(),
                )
                .into_any_element()
        } else {
            let single_headset = readings.len() == 1 && readings[0].component == Component::Headset;
            BatteryRow::new()
                .batteries(readings.iter().map(|reading| {
                    let label = match reading.component {
                        Component::Headset => "Headset",
                        Component::Left => "Left",
                        Component::Right => "Right",
                        Component::Case => "Case",
                    };
                    let battery = Battery::new(label)
                        .stale(stale)
                        .level(reading.percent)
                        .charging(reading.charging == Some(true));
                    // A kept reading says nothing about where the component is at present.
                    let note = device
                        .placement
                        .readings
                        .iter()
                        .find(|placed| !stale && placed.component == reading.component)
                        .and_then(|placed| placement_note(placed.state));
                    match (single_headset, note) {
                        (true, None) => battery.accessibility_label("Headset battery"),
                        (true, Some(note)) => battery.label(note).accessibility_label(format!(
                            "Headset battery, {}",
                            note.to_lowercase()
                        )),
                        (false, None) => battery.label(label),
                        (false, Some(note)) => battery
                            .label(format!("{label} · {note}"))
                            .accessibility_label(format!(
                                "{label} battery, {}",
                                note.to_lowercase()
                            )),
                    }
                }))
                .into_any_element()
        };

        let stale_mark = stale.then(|| {
            status_mark(
                "battery-stale",
                Icon::History,
                "Last known battery",
                palette.on_surface_muted,
                Some(palette.surface_raised),
                None,
                false,
            )
        });

        Surface::new()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Medium))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .min_h(px(28.))
                    .gap(theme.space(Space::Small))
                    .child(Text::title("Battery").id("battery-heading"))
                    .children(stale_mark),
            )
            .child(body)
    }

    fn render_noise_card(
        &self,
        device: &DeviceSnapshot,
        stale: bool,
        #[cfg(target_os = "macos")] address: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Surface {
        let theme = *cx.theme();
        let options = &device.noise.options;
        let available = device.noise.availability == Availability::Available && !options.is_empty();

        #[cfg(target_os = "macos")]
        let (can_write, group_disabled, trailing_mark) =
            self.noise_interaction(device, stale, address, cx);
        #[cfg(not(target_os = "macos"))]
        let (can_write, group_disabled, trailing_mark): (bool, bool, Option<AnyElement>) = {
            let palette = theme.palette();
            (
                false,
                stale,
                available.then(|| {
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
                }),
            )
        };

        let restriction_note = (available && !stale)
            .then(|| restriction_note(options))
            .flatten();

        let control_size = if options.len() <= 3 {
            ControlSize::Regular
        } else {
            ControlSize::Compact
        };

        let body = if available {
            let group = ButtonGroup::new("noise-control-group")
                .accessibility_label("Noise control")
                .size(control_size)
                .segment_width(SegmentWidth::Content)
                .full_width()
                .segments(options.iter().map(|option| {
                    Segment::new(option.id.clone(), option.label.clone())
                        .id(option.id.clone())
                        .selectable(can_write && session::is_eligible(option, EXPERIMENTAL_WRITES))
                }))
                .selected(device.noise.current.clone())
                .disabled(group_disabled);
            #[cfg(target_os = "macos")]
            let group = group.when(can_write, |group| {
                group.on_change(cx.listener(|view, id: &String, window, cx| {
                    view.request_noise_mode(id, window, cx);
                }))
            });
            group.into_any_element()
        } else {
            let label = device.noise_mode_label().unwrap_or("Not reported");
            Text::body(label.to_owned())
                .id("noise-mode")
                .muted()
                .into_any_element()
        };

        Surface::new()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Medium))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .min_h(px(28.))
                    .gap(theme.space(Space::Small))
                    .child(Text::title("Noise control").id("noise-heading"))
                    .children(trailing_mark),
            )
            .child(body)
            .children(
                restriction_note
                    .map(|note| Text::label(note).id("noise-restriction").muted().wrap()),
            )
    }

    fn render_firmware_footnote(&self, device: &DeviceSnapshot) -> Option<AnyElement> {
        let firmware = device.identity.firmware.as_deref()?;
        Some(
            div()
                .px(px(4.))
                .child(Text::label(format!("Firmware {firmware}")).muted())
                .into_any_element(),
        )
    }

    fn render_preview_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let snapshot = self.recording.clone();
        let header = self.render_preview_header(snapshot.as_ref(), cx);
        let battery_card = snapshot
            .as_ref()
            .map(|device| self.render_battery_card(device, false, cx));
        let noise_card = snapshot.as_ref().map(|device| {
            self.render_noise_card(
                device,
                false,
                #[cfg(target_os = "macos")]
                None,
                cx,
            )
        });
        let firmware = snapshot
            .as_ref()
            .and_then(|device| self.render_firmware_footnote(device));
        let top_inset = if cfg!(target_os = "macos") {
            px(40.)
        } else {
            theme.space(Space::ExtraLarge)
        };

        div()
            .id("preview-scroll")
            .size_full()
            .overflow_y_scroll()
            .px(theme.space(Space::ExtraLarge))
            .pt(top_inset)
            .pb(theme.space(Space::ExtraLarge))
            .child(
                div()
                    .mx_auto()
                    .max_w(px(520.))
                    .flex()
                    .flex_col()
                    .gap(theme.space(Space::Large))
                    .child(header)
                    .children(battery_card)
                    .children(noise_card)
                    .children(firmware),
            )
            .into_any_element()
    }
}

impl Render for DeviceView {
    fn render(
        &mut self,
        #[cfg_attr(not(target_os = "macos"), allow(unused_variables))] window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = *cx.theme();
        let palette = theme.palette();

        #[cfg(target_os = "macos")]
        let body = if self.live.is_some() {
            self.render_live_workspace(window, cx)
        } else {
            self.render_preview_body(cx)
        };
        #[cfg(not(target_os = "macos"))]
        let body = self.render_preview_body(cx);

        let root = div()
            .id("device-window")
            .track_focus(&self.focus)
            .size_full()
            .bg(palette.background)
            .text_color(palette.on_surface);

        #[cfg(target_os = "macos")]
        let root = root
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(cx.listener(|view, _: &RefreshDevices, _, cx| {
                if view.live.is_some() {
                    view.load_paired_devices(cx);
                }
            }))
            .on_action(cx.listener(|view, _: &CancelConnect, _, cx| {
                if let Some(live) = &mut view.live
                    && matches!(
                        live.phase(),
                        live::Phase::Discovering | live::Phase::Opening | live::Phase::Initializing
                    )
                {
                    live.disconnect();
                    view.schedule_live(cx);
                }
            }));

        root.child(body)
    }
}

/// What to show beside a component's battery. Worn is the expected state and gets no note.
fn placement_note(state: PlacementState) -> Option<&'static str> {
    match state {
        PlacementState::Worn => None,
        PlacementState::Removed => Some("Not worn"),
        PlacementState::InCase => Some("In case"),
    }
}

/// Explains why some noise options cannot be chosen. The strictest condition among
/// the options says what the user has to do.
fn restriction_note(options: &[bluebabel_device_contract::NoiseOption]) -> Option<&'static str> {
    let restricted = |reason| {
        options
            .iter()
            .any(|option| option.restriction == Some(reason))
    };
    if restricted(Restriction::NeedsWorn) {
        Some("Put them on to change modes")
    } else if restricted(Restriction::NeedsBothWorn) {
        Some("Wear both earbuds for all modes")
    } else {
        None
    }
}

/// Choices made on the command line when the app starts.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Where each live session writes its [trace](trace).
    pub trace_directory: Option<PathBuf>,
}

impl Options {
    /// Reads the arguments that follow the program name. Platforms add arguments of
    /// their own when they launch an app, so unrecognized ones are skipped.
    pub fn from_args(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg == "--trace-sessions" {
                // An app opened through the desktop starts in a directory the user did
                // not choose, so a relative path would not name a predictable place.
                let directory = args
                    .next()
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .ok_or("--trace-sessions needs the absolute path of a directory")?;
                options.trace_directory = Some(directory);
            }
        }
        Ok(options)
    }
}

/// Opens the device window. The standalone executable previews a recorded session.
pub fn run(
    plugins: &[Registration],
    recording: Recording<'_>,
    options: Options,
) -> Result<(), Box<dyn Error>> {
    let registry = Registry::new(plugins);
    {
        // A closed or missing standard error stream must not stop startup.
        let mut stderr = io::stderr().lock();
        for diagnostic in registry.diagnostics() {
            let _ = writeln!(stderr, "{diagnostic}");
        }
    }
    #[cfg(target_os = "macos")]
    let bundled = objc2_foundation::NSBundle::mainBundle()
        .bundleIdentifier()
        .is_some_and(|id| id.to_string() == "dev.bluebabel.app");
    #[cfg(not(target_os = "macos"))]
    let bundled = false;
    if let Some(directory) = &options.trace_directory {
        if !bundled {
            return Err(
                "--trace-sessions records live connections, which need the macOS app bundle".into(),
            );
        }
        std::fs::create_dir_all(directory).map_err(|error| {
            format!(
                "cannot create the trace directory {}: {error}",
                directory.display()
            )
        })?;
    }
    #[cfg(target_os = "macos")]
    let trace_directory = options.trace_directory;
    let recording = (!bundled)
        .then(|| recording.replay(&registry))
        .transpose()?;
    gpui_kit::application()
        .with_assets(icons::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            bluebabel_ui::init(cx.window_appearance(), cx);
            #[cfg(target_os = "macos")]
            register_window_commands(cx);
            #[cfg(target_os = "macos")]
            let titlebar = Some(TitlebarOptions {
                title: Some("BlueBabel".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(16.), px(14.))),
            });
            #[cfg(not(target_os = "macos"))]
            let titlebar = Some(TitlebarOptions {
                title: Some("BlueBabel".into()),
                ..Default::default()
            });
            let (default_size, min_size) = if bundled {
                (size(px(760.), px(540.)), size(px(620.), px(400.)))
            } else {
                (size(px(480.), px(420.)), size(px(380.), px(320.)))
            };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    default_size,
                    cx,
                ))),
                window_min_size: Some(min_size),
                titlebar,
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| {
                    #[cfg(target_os = "macos")]
                    let authorization = if bundled {
                        bluebabel_macos_rfcomm::bluetooth_authorization()
                    } else {
                        bluebabel_macos_rfcomm::BluetoothAuthorization::NotDetermined
                    };
                    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
                    let mut view = DeviceView::new(
                        recording,
                        #[cfg(target_os = "macos")]
                        bundled.then(|| {
                            let mut live = live::Live::new(registry);
                            if let Some(directory) = trace_directory {
                                live.record_traces(directory);
                            }
                            live
                        }),
                        #[cfg(target_os = "macos")]
                        authorization,
                        window,
                        cx,
                    );
                    #[cfg(target_os = "macos")]
                    if bundled
                        && authorization == bluebabel_macos_rfcomm::BluetoothAuthorization::Allowed
                    {
                        view.load_paired_devices(cx);
                    }
                    view
                })
            })
            .expect("failed to open the BlueBabel window");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
    Ok(())
}

#[cfg(target_os = "macos")]
fn register_window_commands(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-r", RefreshDevices, None),
        KeyBinding::new("escape", CancelConnect, None),
    ]);
    cx.set_menus([
        Menu::new("BlueBabel").items([MenuItem::action("Quit BlueBabel", Quit)]),
        Menu::new("File").items([
            MenuItem::action("Refresh Devices", RefreshDevices),
            MenuItem::action("Close Window", CloseWindow),
        ]),
    ]);
}

#[cfg(all(target_os = "macos", test))]
mod window_tests;

#[cfg(test)]
mod tests {
    use bluebabel_device_contract::{NoiseOption, PlacementState, Restriction, WriteLevel};

    use super::{placement_note, restriction_note};

    #[test]
    fn only_a_component_that_is_not_worn_gets_a_placement_note() {
        assert_eq!(placement_note(PlacementState::Worn), None);
        assert_eq!(placement_note(PlacementState::Removed), Some("Not worn"));
        assert_eq!(placement_note(PlacementState::InCase), Some("In case"));
    }

    #[test]
    fn the_restriction_note_names_the_strictest_condition() {
        let options = |restrictions: &[Option<Restriction>]| -> Vec<NoiseOption> {
            restrictions
                .iter()
                .map(|restriction| NoiseOption {
                    id: "mode".into(),
                    label: "Mode".into(),
                    write: WriteLevel::Verified,
                    tag: None,
                    restriction: *restriction,
                })
                .collect()
        };
        let both = Some(Restriction::NeedsBothWorn);
        let worn = Some(Restriction::NeedsWorn);
        assert_eq!(restriction_note(&options(&[None, None])), None);
        assert_eq!(
            restriction_note(&options(&[None, both])),
            Some("Wear both earbuds for all modes")
        );
        assert_eq!(
            restriction_note(&options(&[both, worn, None])),
            Some("Put them on to change modes")
        );
    }
}
