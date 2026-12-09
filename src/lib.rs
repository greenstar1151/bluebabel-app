#[cfg(target_os = "macos")]
mod live;
#[cfg(target_os = "macos")]
mod live_controls;
pub mod registry;
pub mod session;
mod snapshot;

use std::error::Error;
use std::io::{self, Write};

use bluebabel_device_contract::Component;
use bluebabel_ui::{ActiveTheme, Battery, BatteryRow, Space, Surface, Text, Theme};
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

    fn readings(&self, device: &DeviceSnapshot, cx: &mut Context<Self>) -> Surface {
        #[cfg(target_os = "macos")]
        let stale = self
            .live
            .as_ref()
            .is_some_and(live::Live::snapshot_is_stale);
        #[cfg(not(target_os = "macos"))]
        let stale = false;
        #[cfg(target_os = "macos")]
        let mode_controls = self.render_mode_controls(cx);
        #[cfg(not(target_os = "macos"))]
        let mode_controls: Option<AnyElement> = None;
        let theme = cx.theme();
        let readings = &device.battery.readings;
        let battery = if readings.is_empty() {
            Text::body("Not reported")
                .id("battery-unavailable")
                .muted()
                .into_any_element()
        } else {
            BatteryRow::new()
                .batteries(readings.iter().map(|reading| {
                    let label = match reading.component {
                        Component::Headset => "Headset",
                        Component::Left => "Left",
                        Component::Right => "Right",
                        Component::Case => "Case",
                    };
                    Battery::new(label)
                        .label(label)
                        .stale(stale)
                        .level(reading.percent)
                        .charging(reading.charging == Some(true))
                }))
                .into_any_element()
        };
        let noise_mode = device.noise_mode_label().unwrap_or("Not reported");
        Surface::new()
            .flex()
            .flex_col()
            .gap(theme.space(Space::Medium))
            .child(Text::title("Battery").id("battery-heading"))
            .child(battery)
            .child(div().h_px().w_full().bg(theme.palette().outline))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(theme.space(Space::Small))
                    .child(Text::title("Noise mode").id("noise-heading"))
                    .child(Text::body(noise_mode.to_owned()).id("noise-mode")),
            )
            .children(mode_controls)
    }
}

impl Render for DeviceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        let controls = self.live.is_some().then(|| self.render_controls(cx));
        #[cfg(not(target_os = "macos"))]
        let controls: Option<AnyElement> = None;
        let snapshot = self.snapshot();
        let name = snapshot.and_then(|device| device.identity.model_name.as_deref());
        #[cfg(target_os = "macos")]
        let name = name.or_else(|| {
            self.live.as_ref()?.device().map(|device| {
                if device.name.is_empty() {
                    device.address.as_str()
                } else {
                    device.name.as_str()
                }
            })
        });
        let name = name.unwrap_or(if self.recording.is_some() {
            "Unknown device"
        } else {
            "Headsets"
        });
        #[cfg(target_os = "macos")]
        let source = self.live.as_ref().map_or_else(
            || Some("Recorded session".to_owned()),
            |live| live.device().map(|_| self.display_source()),
        );
        #[cfg(not(target_os = "macos"))]
        let source = Some("Recorded session");
        let readings = snapshot.map(|device| self.readings(device, cx));
        let theme = cx.theme();
        let palette = theme.palette();
        let root = div().id("device-window").track_focus(&self.focus);
        #[cfg(target_os = "macos")]
        let root = root.on_action(|_: &CloseWindow, window, _| window.remove_window());
        root.size_full()
            .overflow_y_scroll()
            .bg(palette.background)
            .text_color(palette.on_surface)
            .p(theme.space(Space::Large))
            .child(
                div()
                    .mx_auto()
                    .max_w(px(560.))
                    .flex()
                    .flex_col()
                    .gap(theme.space(Space::Large))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme.space(Space::ExtraSmall))
                            .child(Text::heading(name.to_owned()).id("device-name").wrap())
                            .children(
                                source
                                    .map(|text| Text::body(text).id("data-source").muted().wrap()),
                            ),
                    )
                    .children(controls)
                    .children(readings),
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
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(420.), px(if bundled { 520. } else { 320. })),
                cx,
            ))),
            window_min_size: Some(size(px(280.), px(240.))),
            titlebar: Some(TitlebarOptions {
                title: Some("BlueBabel".into()),
                ..Default::default()
            }),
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
