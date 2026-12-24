mod about;
#[cfg(bluetooth)]
mod devices;
#[cfg(target_os = "windows")]
pub mod failure;
mod fonts;
mod icons;
mod licenses;
#[cfg(bluetooth)]
mod live;
#[cfg(bluetooth)]
mod live_controls;
#[cfg(target_os = "macos")]
mod menu_bar;
#[cfg(status_item)]
mod popover;
pub mod registry;
pub mod session;
#[cfg(status_item)]
mod shell;
mod single_window;
mod snapshot;
pub mod trace;
#[cfg(target_os = "windows")]
mod tray;
mod window_frame;

use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;

use bluebabel_device_contract::{Availability, Component, PlacementState, Restriction};
use bluebabel_ui::{
    ActiveTheme, Battery, BatteryRow, ButtonGroup, ControlSize, ScrollArea, Segment, SegmentWidth,
    Space, Surface, Text, TextWeight, Theme,
};
#[cfg(bluetooth)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use icons::{Icon, status_mark};
use registry::{Registration, Registry};

/// Names the app to the desktop. The bundle identifier in `packaging/macos` and the names
/// of the files in `packaging/linux` are the same.
const APP_ID: &str = "dev.bluebabel.app";
/// The app offers no opt-in for experimental writes, so options a plugin has not
/// verified on the connected model stay read-only.
const EXPERIMENTAL_WRITES: bool = false;
pub use snapshot::{DeviceSnapshot, Recording};

#[cfg(bluetooth)]
gpui_kit::actions!(
    bluebabel,
    [About, Quit, CloseWindow, RefreshDevices, CancelConnect]
);

struct DeviceView {
    recording: Option<DeviceSnapshot>,
    focus: FocusHandle,
    /// The app's devices. A window that previews a recording has none.
    #[cfg(bluetooth)]
    devices: Option<Entity<devices::Devices>>,
    #[cfg(bluetooth)]
    selected_address: Option<String>,
    #[cfg(bluetooth)]
    show_other_devices: bool,
    #[cfg(bluetooth)]
    layout: Layout,
}

/// The two surfaces that show the app's devices. A popover opens from an item in the
/// menu bar or the notification area, so only a shell that has one opens it.
#[cfg(bluetooth)]
#[cfg_attr(not(status_item), allow(dead_code))]
#[derive(Clone, Copy)]
enum Layout {
    Window,
    Popover {
        max_height: Pixels,
        /// Whether the popover has held the keyboard focus. It closes on losing it.
        was_key: bool,
    },
}

impl DeviceView {
    fn new(
        recording: Option<DeviceSnapshot>,
        #[cfg(bluetooth)] devices: Option<Entity<devices::Devices>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_appearance(window, |_, window, cx| {
            Theme::set_appearance(window.appearance(), cx);
        })
        .detach();
        cx.on_focus_lost(window, |view, window, cx| view.focus.focus(window, cx))
            .detach();
        window_frame::observe(window, cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        #[cfg(bluetooth)]
        if let Some(devices) = &devices {
            cx.observe(devices, |view, _, cx| {
                view.sync_selection(cx);
                cx.notify();
            })
            .detach();
        }
        #[cfg_attr(not(bluetooth), allow(unused_mut))]
        let mut view = DeviceView {
            recording,
            focus,
            #[cfg(bluetooth)]
            devices,
            #[cfg(bluetooth)]
            selected_address: None,
            #[cfg(bluetooth)]
            show_other_devices: false,
            #[cfg(bluetooth)]
            layout: Layout::Window,
        };
        #[cfg(bluetooth)]
        view.sync_selection(cx);
        view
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
                        .child(
                            Text::label("Preview")
                                .weight(TextWeight::Medium)
                                .id("preview-mark"),
                        ),
                ),
        )
    }

    /// A meter for each battery the device reports, a placeholder until one arrives, or a
    /// line in their place for a device that reports none.
    fn render_battery_meters(
        &self,
        device: &DeviceSnapshot,
        stale: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = *cx.theme();
        let readings = &device.battery.readings;
        if device.battery.availability == Availability::Unsupported {
            Text::body("Not reported by this device")
                .id("battery-unavailable")
                .muted()
                .into_any_element()
        } else if readings.is_empty() {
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
        }
    }

    /// Marks battery levels kept from a session that has ended.
    /// Marks battery levels that come from an earlier connection.
    fn render_battery_stale_mark(
        &self,
        device: &DeviceSnapshot,
        stale: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let palette = cx.theme().palette();
        (stale && !device.battery.readings.is_empty()).then(|| {
            status_mark(
                "battery-stale",
                Icon::History,
                "Last known battery",
                palette.on_surface_muted,
                Some(palette.surface_raised),
                None,
                false,
            )
            .into_any_element()
        })
    }

    fn render_battery_card(
        &self,
        device: &DeviceSnapshot,
        stale: bool,
        cx: &Context<Self>,
    ) -> Surface {
        let theme = *cx.theme();
        let stale_mark = self.render_battery_stale_mark(device, stale, cx);
        let body = self.render_battery_meters(device, stale, cx);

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

    /// The noise control and what goes with it. A `narrow` layout has no room for more
    /// than three labels side by side and takes more options in rows of two.
    fn noise_parts(
        &self,
        device: &DeviceSnapshot,
        stale: bool,
        #[cfg(bluetooth)] address: Option<&str>,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> NoiseParts {
        let options = &device.noise.options;
        let available = device.noise.availability == Availability::Available && !options.is_empty();

        #[cfg(bluetooth)]
        let (can_write, group_disabled, trailing_mark) =
            self.noise_interaction(device, stale, address, cx);
        #[cfg(not(bluetooth))]
        let (can_write, group_disabled, trailing_mark): (bool, bool, Option<AnyElement>) = {
            let palette = cx.theme().palette();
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

        let in_rows = narrow && options.len() > 3;
        let few = options.len() <= 3;
        // Rows are evenly spaced only at the regular size.
        let control_size = if in_rows || (few && !narrow) {
            ControlSize::Regular
        } else {
            ControlSize::Compact
        };

        let control = if available {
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
            let group = if in_rows { group.columns(2) } else { group };
            #[cfg(bluetooth)]
            let group = group.when(can_write, |group| {
                group.on_change(cx.listener(|view, id: &String, window, cx| {
                    view.request_noise_mode(id, window, cx);
                }))
            });
            group.into_any_element()
        } else {
            Text::body(noise_placeholder(device).to_owned())
                .id("noise-mode")
                .muted()
                .into_any_element()
        };

        NoiseParts {
            mark: trailing_mark,
            control,
            note: restriction_note,
        }
    }

    fn render_noise_card(
        &self,
        device: &DeviceSnapshot,
        stale: bool,
        #[cfg(bluetooth)] address: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Surface {
        let theme = *cx.theme();
        let noise = self.noise_parts(
            device,
            stale,
            #[cfg(bluetooth)]
            address,
            false,
            cx,
        );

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
                    .children(noise.mark),
            )
            .child(noise.control)
            .children(
                noise
                    .note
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

    fn render_preview_body(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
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
                #[cfg(bluetooth)]
                None,
                cx,
            )
        });
        let firmware = snapshot
            .as_ref()
            .and_then(|device| self.render_firmware_footnote(device));

        window_pane("preview-scroll", window, &theme)
            .size_full()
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
                    .children(firmware)
                    .child(div().flex().child(about::open_button(cx))),
            )
            .into_any_element()
    }
}

impl Render for DeviceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(status_item)]
        if let Layout::Popover { max_height, .. } = self.layout {
            return self.render_popover(max_height, window, cx);
        }

        let theme = *cx.theme();
        let palette = theme.palette();

        #[cfg(bluetooth)]
        let body = if self.devices.is_some() {
            self.render_live_workspace(window, cx)
        } else {
            self.render_preview_body(window, cx)
        };
        #[cfg(not(bluetooth))]
        let body = self.render_preview_body(window, cx);

        let root = div()
            .id("device-window")
            .track_focus(&self.focus)
            .size_full()
            .text_color(palette.on_surface);

        #[cfg(bluetooth)]
        let root = root
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(cx.listener(|view, _: &RefreshDevices, _, cx| {
                view.load_paired_devices(cx);
            }))
            .on_action(cx.listener(|view, _: &CancelConnect, _, cx| {
                if let Some(devices) = &view.devices {
                    devices.update(cx, |devices, cx| devices.cancel_connecting(cx));
                }
            }));

        window_frame::frame(root.child(body), window, cx)
    }
}

/// The space a window leaves above its content. The content of a macOS window lies
/// under a transparent title bar, and so does the content of a window that draws its
/// own title bar, so it clears the window's buttons by `under_title_bar`. Elsewhere the
/// system draws the title bar above the content, which then keeps the distance
/// `otherwise`.
fn window_top_inset(
    window: &Window,
    under_title_bar: f32,
    otherwise: Space,
    theme: &Theme,
) -> Pixels {
    if lies_under_title_bar(window) {
        px(under_title_bar)
    } else {
        theme.space(otherwise)
    }
}

/// Whether the top of the window's content lies under a title bar: the transparent
/// one of a macOS window, or the one the window draws itself.
fn lies_under_title_bar(window: &Window) -> bool {
    cfg!(target_os = "macos") || window_frame::draws_title_bar(window)
}

/// A scrolling pane that reaches the top, the trailing edge and the bottom of the
/// window, with the padding its content keeps from those edges. Under a title bar the
/// scrollbar starts where the content does, which keeps the thumb out of the title bar
/// and away from its buttons. It ends short of the bottom, clear of the rounded corner
/// of the window.
fn window_pane(id: &'static str, window: &Window, theme: &Theme) -> ScrollArea {
    let top = window_top_inset(window, 40., Space::ExtraLarge, theme);
    let track_top = if lies_under_title_bar(window) {
        top
    } else {
        px(0.)
    };
    ScrollArea::new(id)
        .scrollbar_inset_top(track_top)
        .scrollbar_inset_bottom(theme.space(Space::Small))
        .px(theme.space(Space::ExtraLarge))
        .pt(top)
        .pb(theme.space(Space::ExtraLarge))
}

/// The parts of the noise control, for a layout to arrange.
struct NoiseParts {
    /// The outcome of the last request, or why the control only shows the mode.
    mark: Option<AnyElement>,
    control: AnyElement,
    /// What limits the modes that can be chosen.
    note: Option<&'static str>,
}

/// What stands in for the noise control while there are no options to show.
fn noise_placeholder(device: &DeviceSnapshot) -> &str {
    match device.noise.availability {
        Availability::Unsupported => "Not available on this device",
        _ => device.noise_mode_label().unwrap_or("Not reported"),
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

/// Whether this launch connects to headsets. macOS gives Bluetooth access to an app
/// bundle, so an executable started outside one cannot connect.
#[cfg(target_os = "macos")]
fn connects_to_devices() -> bool {
    objc2_foundation::NSBundle::mainBundle()
        .bundleIdentifier()
        .is_some_and(|id| id.to_string() == APP_ID)
}

#[cfg(not(target_os = "macos"))]
fn connects_to_devices() -> bool {
    cfg!(bluetooth)
}

/// Why a launch that cannot connect to headsets has no session to trace.
const NO_LIVE_SESSIONS: &str = if cfg!(target_os = "macos") {
    "--trace-sessions records live connections, which need the macOS app bundle"
} else {
    "--trace-sessions records live connections, which are not available on this platform"
};

/// Starts the app. A launch that connects to headsets shows the paired devices: from an
/// item in the menu bar or the notification area where the platform has one, and
/// otherwise in a window that quits the app when it closes. Any other launch previews a
/// recorded session in that window.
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
    let live = connects_to_devices();
    // The app keeps running without a window, so starting it again asks the running
    // instance for its window.
    #[cfg(target_os = "windows")]
    if live && !tray::claim_instance() {
        return Ok(());
    }
    if let Some(directory) = &options.trace_directory {
        if !live {
            return Err(NO_LIVE_SESSIONS.into());
        }
        std::fs::create_dir_all(directory).map_err(|error| {
            format!(
                "cannot create the trace directory {}: {error}",
                directory.display()
            )
        })?;
    }
    #[cfg(bluetooth)]
    let trace_directory = options.trace_directory;
    let recording = (!live).then(|| recording.replay(&registry)).transpose()?;
    let application = gpui_kit::application().with_assets(icons::Assets);
    // Opening the app again, from the Finder or the Dock, brings its window back.
    #[cfg(target_os = "macos")]
    application.on_reopen(|cx| {
        if shell::is_installed(cx) {
            shell::show_window(cx);
        }
    });
    application.run(move |cx| {
        gpui_kit::init(cx);
        fonts::init(cx);
        bluebabel_ui::init(cx.window_appearance(), cx);
        about::init(cx);
        #[cfg(bluetooth)]
        register_window_commands(cx);
        #[cfg(bluetooth)]
        let devices = live.then(|| {
            let authorization = bluebabel_rfcomm::bluetooth_authorization();
            let mut live = live::Live::new(registry);
            if let Some(directory) = trace_directory {
                live.record_traces(directory);
            }
            cx.new(|cx| {
                let mut devices = devices::Devices::new(live, authorization);
                // Listing prompts for Bluetooth access, so it waits for the user to ask
                // unless access is already granted.
                if authorization == bluebabel_rfcomm::BluetoothAuthorization::Allowed {
                    devices.load_paired(cx);
                }
                devices
            })
        });
        #[cfg(status_item)]
        if let Some(devices) = devices {
            shell::start(devices, cx);
            return;
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let opening = open_device_window(
            recording,
            #[cfg(bluetooth)]
            devices,
            cx,
        );
        cx.spawn(async move |cx| {
            opening.await.expect("failed to open the BlueBabel window");
            cx.update(|cx| cx.activate(true));
        })
        .detach();
    });
    Ok(())
}

/// Opens the window that shows the app's devices, or a recorded session without them.
/// The task ends when the window is open.
fn open_device_window(
    recording: Option<DeviceSnapshot>,
    #[cfg(bluetooth)] devices: Option<Entity<devices::Devices>>,
    cx: &mut App,
) -> Task<Result<AnyWindowHandle>> {
    #[cfg(bluetooth)]
    let live = devices.is_some();
    #[cfg(not(bluetooth))]
    let live = false;
    let (default_size, min_size) = if live {
        (size(px(760.), px(540.)), size(px(620.), px(400.)))
    } else {
        (size(px(480.), px(420.)), size(px(380.), px(320.)))
    };
    let options = window_options("BlueBabel", default_size, min_size, cx);
    let opening = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| {
            DeviceView::new(
                recording,
                #[cfg(bluetooth)]
                devices,
                window,
                cx,
            )
        })
    });
    cx.spawn(async move |_| {
        let (window, _) = opening.await?;
        Ok(window)
    })
}

/// The options of a window that stands on its own, centered on the screen.
fn window_options(
    title: &'static str,
    default_size: Size<Pixels>,
    min_size: Size<Pixels>,
    cx: &mut App,
) -> WindowOptions {
    #[cfg(target_os = "macos")]
    let titlebar = TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: true,
        traffic_light_position: Some(point(px(16.), px(14.))),
    };
    #[cfg(not(target_os = "macos"))]
    let titlebar = TitlebarOptions {
        title: Some(title.into()),
        ..Default::default()
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            default_size,
            cx,
        ))),
        window_min_size: Some(min_size),
        titlebar: Some(titlebar),
        // A Linux desktop finds the window's desktop entry, and the icon in it, by this ID.
        app_id: Some(APP_ID.into()),
        #[cfg(target_os = "linux")]
        icon: icons::window_icon(),
        ..Default::default()
    }
}

/// The focus handle a control keeps between frames under its id.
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

/// The keys that close the window and refresh its devices. Shortcuts take Command on
/// macOS and Control elsewhere.
#[cfg(bluetooth)]
const CLOSE_WINDOW_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-w"
} else {
    "ctrl-w"
};
#[cfg(bluetooth)]
const REFRESH_DEVICES_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-r"
} else {
    "ctrl-r"
};

#[cfg(bluetooth)]
fn register_window_commands(cx: &mut App) {
    cx.on_action(|_: &About, cx| about::show(cx));
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([
        KeyBinding::new(CLOSE_WINDOW_KEY, CloseWindow, None),
        KeyBinding::new(REFRESH_DEVICES_KEY, RefreshDevices, None),
        KeyBinding::new("escape", CancelConnect, None),
    ]);
    // Only macOS gives an app a menu bar and a key that quits it. On Windows the app
    // quits from its popover or from the menu of its notification area icon.
    #[cfg(target_os = "macos")]
    {
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus([
            Menu::new("BlueBabel").items([
                MenuItem::action("About BlueBabel", About),
                MenuItem::separator(),
                MenuItem::action("Quit BlueBabel", Quit),
            ]),
            Menu::new("File").items([
                MenuItem::action("Refresh Devices", RefreshDevices),
                MenuItem::action("Close Window", CloseWindow),
            ]),
        ]);
    }
}

#[cfg(all(status_item, test))]
mod popover_tests;
#[cfg(all(bluetooth, test))]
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
