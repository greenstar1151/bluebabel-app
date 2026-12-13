#[cfg(target_os = "macos")]
mod live;
#[cfg(target_os = "macos")]
mod live_controls;
pub mod registry;
pub mod session;
mod snapshot;

use std::error::Error;
use std::io::{self, Write};

use bluebabel_device_contract::{Availability, Component};
use bluebabel_ui::{
    ActiveTheme, Battery, BatteryRow, ButtonGroup, ControlSize, Segment, SegmentWidth, Space,
    Surface, Text, TextWeight, Theme,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use registry::{Registration, Registry};
pub use snapshot::{DeviceSnapshot, Recording};

#[cfg(target_os = "macos")]
gpui_kit::actions!(bluebabel, [Quit, CloseWindow]);

struct DeviceView {
    recording: Option<DeviceSnapshot>,
    focus: FocusHandle,
    #[cfg(target_os = "macos")]
    live: Option<live::Live>,
    #[cfg(target_os = "macos")]
    paired: Option<Result<Vec<bluebabel_macos_rfcomm::PairedDevice>, String>>,
    #[cfg(target_os = "macos")]
    selected_address: Option<String>,
    #[cfg(target_os = "macos")]
    wait_task: Option<Task<()>>,
}

impl DeviceView {
    fn new(
        recording: Option<DeviceSnapshot>,
        #[cfg(target_os = "macos")] live: Option<live::Live>,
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
            paired: None,
            #[cfg(target_os = "macos")]
            selected_address: None,
            #[cfg(target_os = "macos")]
            wait_task: None,
        }
    }

    fn snapshot(&self) -> Option<&DeviceSnapshot> {
        #[cfg(target_os = "macos")]
        if let Some(live) = &self.live {
            return live.snapshot();
        }
        self.recording.as_ref()
    }

    #[cfg(target_os = "macos")]
    fn schedule_live(&mut self, cx: &mut Context<Self>) {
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

    fn render_preview_header(
        &self,
        device: Option<&DeviceSnapshot>,
        cx: &Context<Self>,
    ) -> Surface {
        let theme = cx.theme();
        let palette = theme.palette();
        let name = device
            .and_then(|snapshot| snapshot.identity.model_name.as_deref())
            .unwrap_or("Unknown device");
        let subtitle = match device.and_then(|snapshot| snapshot.identity.firmware.as_deref()) {
            Some(firmware) => format!("Recorded session · Firmware {firmware}"),
            None => "Recorded session".to_owned(),
        };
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
                        .child(Text::body(subtitle).id("data-source").muted().wrap()),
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
        let theme = cx.theme();
        let readings = &device.battery.readings;
        let heading = if stale {
            "Last known battery"
        } else {
            "Battery"
        };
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
                    Text::label("Not reported yet")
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
                    if single_headset {
                        battery.accessibility_label("Headset battery")
                    } else {
                        battery.label(label)
                    }
                }))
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
                    .gap(theme.space(Space::Small))
                    .child(Text::title(heading).id("battery-heading"))
                    .when(stale, |row| row.child(status_pill("Stale", theme))),
            )
            .child(body)
    }

    fn render_noise_card(
        &self,
        device: &DeviceSnapshot,
        stale: bool,
        cx: &mut Context<Self>,
    ) -> Surface {
        let theme = *cx.theme();
        let options = &device.noise.options;
        let available = device.noise.availability == Availability::Available && !options.is_empty();
        let has_selectable = options.iter().any(|option| option.selectable);

        #[cfg(target_os = "macos")]
        let (can_write, group_disabled, footer) = self.noise_interaction(device, stale, cx);
        #[cfg(not(target_os = "macos"))]
        let (can_write, group_disabled, footer): (bool, bool, Option<AnyElement>) = (
            false,
            stale,
            available.then(|| {
                Text::label("Captured from the bundled headset recording.")
                    .id("noise-request-status")
                    .muted()
                    .wrap()
                    .into_any_element()
            }),
        );

        let badge = if available && !has_selectable {
            Some(status_pill("Read-only", &theme))
        } else {
            None
        };

        let body = if available {
            let group = ButtonGroup::new("noise-control-group")
                .accessibility_label("Noise control")
                .size(ControlSize::Compact)
                .segment_width(SegmentWidth::Content)
                .full_width()
                .segments(options.iter().map(|option| {
                    Segment::new(option.id.clone(), option.label.clone())
                        .id(option.id.clone())
                        .selectable(can_write && option.selectable)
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
                    .gap(theme.space(Space::Small))
                    .child(Text::title("Noise control").id("noise-heading"))
                    .children(badge),
            )
            .child(body)
            .children(footer)
    }
}

pub(crate) fn status_pill(label: &'static str, theme: &Theme) -> Div {
    let palette = theme.palette();
    div()
        .flex_none()
        .rounded_full()
        .bg(palette.surface_raised)
        .px(theme.space(Space::Small))
        .py(px(2.))
        .child(Text::label(label).weight(TextWeight::Medium).muted())
}

impl Render for DeviceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.snapshot().cloned();
        #[cfg(target_os = "macos")]
        let stale = self
            .live
            .as_ref()
            .is_some_and(live::Live::snapshot_is_stale);
        #[cfg(not(target_os = "macos"))]
        let stale = false;

        #[cfg(target_os = "macos")]
        let (header, footer_controls) = if self.live.is_some() {
            (
                self.render_live_header(snapshot.as_ref(), cx),
                self.render_device_switcher(cx),
            )
        } else {
            (self.render_preview_header(snapshot.as_ref(), cx), None)
        };
        #[cfg(not(target_os = "macos"))]
        let (header, footer_controls): (Surface, Option<AnyElement>) =
            (self.render_preview_header(snapshot.as_ref(), cx), None);

        let battery_card = snapshot
            .as_ref()
            .map(|device| self.render_battery_card(device, stale, cx));
        let noise_card = snapshot
            .as_ref()
            .map(|device| self.render_noise_card(device, stale, cx));

        let theme = *cx.theme();
        let palette = theme.palette();
        let root = div().id("device-window").track_focus(&self.focus);
        #[cfg(target_os = "macos")]
        let root = root.on_action(|_: &CloseWindow, window, _| window.remove_window());
        let top_inset = if cfg!(target_os = "macos") {
            px(40.)
        } else {
            theme.space(Space::ExtraLarge)
        };

        root.size_full()
            .overflow_y_scroll()
            .bg(palette.background)
            .text_color(palette.on_surface)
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
                    .children(footer_controls),
            )
    }
}

/// Opens the device window. The standalone executable previews a recorded session.
pub fn run(plugins: &[Registration], recording: Recording<'_>) -> Result<(), Box<dyn Error>> {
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
    let recording = (!bundled)
        .then(|| recording.replay(&registry))
        .transpose()?;
    gpui_kit::application().run(move |cx| {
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
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(480.), px(if bundled { 560. } else { 420. })),
                cx,
            ))),
            window_min_size: Some(size(px(380.), px(320.))),
            titlebar,
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                DeviceView::new(
                    recording,
                    #[cfg(target_os = "macos")]
                    bundled.then(|| live::Live::new(registry)),
                    window,
                    cx,
                )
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
    ]);
    cx.set_menus([
        Menu::new("BlueBabel").items([MenuItem::action("Quit BlueBabel", Quit)]),
        Menu::new("File").items([MenuItem::action("Close Window", CloseWindow)]),
    ]);
}

#[cfg(all(target_os = "macos", test))]
mod window_tests;
