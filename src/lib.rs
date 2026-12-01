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

struct DeviceView {
    device: DeviceSnapshot,
}

impl Render for DeviceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let palette = theme.palette();
        let readings = &self.device.battery.readings;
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
                        .level(reading.percent)
                        .charging(reading.charging == Some(true))
                }))
                .into_any_element()
        };
        let name = self
            .device
            .identity
            .model_name
            .as_deref()
            .unwrap_or("Unknown device");
        let noise_mode = self.device.noise_mode_label().unwrap_or("Not reported");
        div()
            .id("device-window")
            .size_full()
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
                            .child(Text::body("Recorded session").id("data-source").muted()),
                    )
                    .child(
                        Surface::new()
                            .flex()
                            .flex_col()
                            .gap(theme.space(Space::Medium))
                            .child(Text::title("Battery").id("battery-heading"))
                            .child(battery)
                            .child(div().h_px().w_full().bg(palette.outline))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap(theme.space(Space::Small))
                                    .child(Text::title("Noise mode").id("noise-heading"))
                                    .child(Text::body(noise_mode.to_owned()).id("noise-mode")),
                            ),
                    ),
            )
    }
}

/// Opens the desktop preview with the readings produced by the matching plugin.
pub fn run(plugins: &[Registration], recording: Recording<'_>) -> Result<(), Box<dyn Error>> {
    let registry = Registry::new(plugins);
    {
        // A closed or missing standard error stream must not stop startup.
        let mut stderr = io::stderr().lock();
        for diagnostic in registry.diagnostics() {
            let _ = writeln!(stderr, "{diagnostic}");
        }
    }
    let device = recording.replay(&registry)?;
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(420.), px(320.)),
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
                cx.observe_window_appearance(window, |_, window, cx| {
                    Theme::set_appearance(window.appearance(), cx);
                })
                .detach();
                DeviceView { device }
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
