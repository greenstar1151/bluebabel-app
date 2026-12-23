//! The notification area icon and the screen geometry its popover opens against.
//!
//! Windows delivers what happens to the icon to a window procedure, which can run while
//! GPUI's `App` is borrowed further up the stack. The procedure therefore never reaches
//! into GPUI: it puts each event on a channel for a GPUI task to take. The icon's menu
//! runs a message loop of its own, which hands GPUI its messages, so the procedure posts
//! the request for it to its own window and shows the menu when the app's message loop
//! delivers that.

use std::cell::Cell;
use std::mem::{size_of, size_of_val, zeroed};
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Bounds, DisplayId, Window, point, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use resvg::{tiny_skia, usvg};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Shell::{
    NIF_GUID, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
    NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, FindWindowW, GWLP_USERDATA,
    GetClientRect, GetCursorPos, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, HICON, MF_STRING, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SM_CXSMICON, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_NULL, WM_SETTINGCHANGE, WNDCLASSW, WS_POPUP,
};
use windows_sys::core::GUID;

use crate::failure;
use crate::icons;
use crate::shell::{ItemEvent, Placement};

/// The class of the window that receives the icon's messages. Another launch of the app
/// finds the running one by it.
const CLASS_NAME: &str = "BlueBabelNotificationArea";
/// Held by the one running instance of the app in a user's session.
const INSTANCE_NAME: &str = "Local\\BlueBabelInstance";
const ICON_ID: u32 = 1;
/// Names the icon across versions of the app. Windows remembers whether the user shows
/// or hides an icon, and it recognizes one without a GUID by the path of the executable,
/// which holds the version when the app is installed as a package.
const ICON_GUID: GUID = GUID::from_u128(0x3503_6e95_c53d_439d_b452_56bb_38a5_fc51);
/// What happened to the icon.
const WM_ICON: u32 = WM_APP + 1;
/// Another launch of the app asks for the window.
const WM_SHOW_WINDOW: u32 = WM_APP + 2;
/// The icon's menu was asked for at the point of the screen in the first parameter.
const WM_MENU: u32 = WM_APP + 3;
/// The icon was chosen with the keyboard.
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const COMMAND_OPEN: usize = 1;
const COMMAND_EXIT: usize = 2;
/// The space a popover keeps from the edges of the area the taskbar leaves to windows,
/// and from an icon it opens beside.
const MARGIN: f32 = 12.;
/// How often and how far apart another launch looks for the running instance.
const INSTANCE_TRIES: u32 = 40;
const INSTANCE_WAIT: Duration = Duration::from_millis(50);

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// What the window procedure works with. The window holds a share of it for as long as
/// it exists, and so does every call of the procedure while it runs: a call can start
/// inside another, and the window can be destroyed inside one.
struct State {
    events: async_channel::Sender<ItemEvent>,
    icon: Cell<HICON>,
    /// Whether the icon was drawn for a light taskbar.
    light: Cell<bool>,
    tip: [u16; 128],
    open_label: Vec<u16>,
    exit_label: Vec<u16>,
    /// The message the taskbar broadcasts when it starts again and has lost its icons.
    taskbar_created: u32,
    /// Whether the taskbar knows the icon by its GUID.
    named: Cell<bool>,
}

impl Drop for State {
    fn drop(&mut self) {
        let icon = self.icon.get();
        if !icon.is_null() {
            // SAFETY: the icon came from `draw_icon`, and nothing shows it any more.
            unsafe { DestroyIcon(icon) };
        }
    }
}

pub(crate) struct Item {
    window: HWND,
    state: Rc<State>,
}

impl Item {
    /// Adds the icon to the notification area. The icon reports clicks and the commands
    /// of its menu.
    pub(crate) fn new(label: &str, events: async_channel::Sender<ItemEvent>) -> Self {
        let mut tip = [0u16; 128];
        // The last element stays zero and ends the text.
        for (slot, unit) in tip.iter_mut().take(127).zip(label.encode_utf16()) {
            *slot = unit;
        }
        let light = taskbar_is_light();
        let state = Rc::new(State {
            events,
            icon: Cell::new(draw_icon(light)),
            light: Cell::new(light),
            tip,
            open_label: wide(&format!("Open {label}")),
            exit_label: wide("Exit"),
            // SAFETY: the name is a string that ends in zero.
            taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
            named: Cell::new(false),
        });
        let class_name = wide(CLASS_NAME);
        // SAFETY: the class and the strings it points to outlive the calls that read
        // them, and the procedure matches the signature Windows calls.
        let window = unsafe {
            let instance = GetModuleHandleW(ptr::null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_procedure),
                hInstance: instance,
                lpszClassName: class_name.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&class);
            // A top-level window that is never shown. A message-only window would not
            // receive what Windows broadcasts: the taskbar starting again, and a change
            // of the colour mode.
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                ptr::null(),
            )
        };
        if !window.is_null() {
            // SAFETY: the window is live. It keeps its share of the state until the
            // item is dropped, which takes the share back.
            unsafe {
                SetWindowLongPtrW(window, GWLP_USERDATA, Rc::into_raw(state.clone()) as isize);
                add_icon(window, &state);
            }
        }
        Self { window, state }
    }

    /// Where a popover of the given size opens: beside the icon, inside the area the
    /// taskbar leaves to windows. `None` when Windows cannot say where that is.
    pub(crate) fn popover_placement(&self, width: f32, height: f32) -> Option<Placement> {
        let identifier = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.window,
            uID: ICON_ID,
            guidItem: if self.state.named.get() {
                ICON_GUID
            } else {
                GUID::from_u128(0)
            },
        };
        // SAFETY: every structure is live, writable and carries its own size.
        unsafe {
            let mut icon: RECT = zeroed();
            if Shell_NotifyIconGetRect(&identifier, &mut icon) != 0 {
                // The icon has no place on the screen, so the pointer that clicked it
                // stands in.
                let mut pointer: POINT = zeroed();
                if GetCursorPos(&mut pointer) == 0 {
                    return None;
                }
                icon = RECT {
                    left: pointer.x,
                    top: pointer.y,
                    right: pointer.x,
                    bottom: pointer.y,
                };
            }
            let monitor = MonitorFromRect(&icon, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            let (mut dpi, mut dpi_y) = (96u32, 96u32);
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) != 0 {
                dpi = 96;
            }
            // GPUI places a window in the pixels of its display divided by that
            // display's scale.
            let scale = dpi as f32 / 96.;
            let place = place(
                Edges::scaled(icon, scale),
                Edges::scaled(info.rcWork, scale),
                width,
                height,
            );
            Some(Placement {
                bounds: Bounds::new(
                    point(px(place.x), px(place.y)),
                    size(px(width), px(place.height)),
                ),
                // GPUI names a display by its monitor handle.
                display: DisplayId::new(monitor as usize as u64),
                max_height: px(place.max_height),
                grows_up: place.grows_up,
            })
        }
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        if self.window.is_null() {
            return;
        }
        // SAFETY: the window came from `new`, and its share of the state is taken back
        // once. A call of the procedure that is still running holds a share of its own.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &icon_data(self.window, self.state.named.get()));
            let state = SetWindowLongPtrW(self.window, GWLP_USERDATA, 0) as *const State;
            DestroyWindow(self.window);
            if !state.is_null() {
                drop(Rc::from_raw(state));
            }
        }
    }
}

/// The data that names the icon to the notification area, by its GUID or by its window.
fn icon_data(window: HWND, named: bool) -> NOTIFYICONDATAW {
    // SAFETY: the structure is plain data, for which all zeroes is a valid value.
    let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = ICON_ID;
    if named {
        data.uFlags = NIF_GUID;
        data.guidItem = ICON_GUID;
    }
    data
}

/// Shows the icon. It fails without harm while the taskbar is not running, and the
/// taskbar says when it is. Windows ties a GUID to the path of the executable that used
/// it and can refuse it to a copy of the app elsewhere, which then shows its icon
/// without one.
///
/// # Safety
///
/// `window` is the live window of `state`.
unsafe fn add_icon(window: HWND, state: &State) {
    for named in [true, false] {
        let mut data = icon_data(window, named);
        data.uFlags |= NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = WM_ICON;
        data.hIcon = state.icon.get();
        data.szTip = state.tip;
        // SAFETY: the data is live and carries its own size.
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                continue;
            }
            state.named.set(named);
            // The version in which a click arrives as one event and the menu request
            // carries where it was made.
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
        return;
    }
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the window holds either nothing or the share of the state `Item::new` gave
    // it, and Windows calls the procedure on the thread that made both. The call takes a
    // share of its own, which keeps the state alive until the call returns.
    let state = unsafe {
        let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *const State;
        if state.is_null() {
            return DefWindowProcW(window, message, wparam, lparam);
        }
        Rc::increment_strong_count(state);
        Rc::from_raw(state)
    };
    match message {
        WM_ICON => {
            match (lparam as u32) & 0xffff {
                NIN_SELECT | NIN_KEYSELECT => {
                    let _ = state.events.try_send(ItemEvent::Clicked(Instant::now()));
                }
                // The request carries the point of the screen it was made at.
                // SAFETY: posts to the live window this call is for.
                WM_CONTEXTMENU => unsafe {
                    PostMessageW(window, WM_MENU, wparam, 0);
                },
                _ => {}
            }
            0
        }
        WM_MENU => {
            let x = i32::from((wparam & 0xffff) as u16 as i16);
            let y = i32::from(((wparam >> 16) & 0xffff) as u16 as i16);
            if let Some(event) = state.choose_command(window, x, y) {
                let _ = state.events.try_send(event);
            }
            0
        }
        WM_SHOW_WINDOW => {
            let _ = state.events.try_send(ItemEvent::OpenWindow);
            0
        }
        // A request to close the program, such as one from `taskkill`, arrives here when no
        // other window is open. Without this window the app would run on with no way to
        // reach it, so the request ends the app.
        WM_CLOSE => {
            let _ = state.events.try_send(ItemEvent::Quit);
            0
        }
        WM_SETTINGCHANGE => {
            state.follow_colour_mode(window);
            // SAFETY: passes the message on unchanged.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        // The message has no number when Windows could not register it.
        message if state.taskbar_created != 0 && message == state.taskbar_created => {
            // SAFETY: `window` is the live window of `state`.
            unsafe { add_icon(window, &state) };
            0
        }
        // SAFETY: passes the message on unchanged.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

impl State {
    /// Shows the icon's menu at a point of the screen and waits for the choice.
    fn choose_command(&self, window: HWND, x: i32, y: i32) -> Option<ItemEvent> {
        // SAFETY: the menu is created, used and destroyed here, and its labels outlive
        // it.
        let command = unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            AppendMenuW(menu, MF_STRING, COMMAND_OPEN, self.open_label.as_ptr());
            AppendMenuW(menu, MF_STRING, COMMAND_EXIT, self.exit_label.as_ptr());
            // A menu closes on a click elsewhere only while its window is in front.
            SetForegroundWindow(window);
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                x,
                y,
                0,
                window,
                ptr::null(),
            );
            // Without a message to follow it, a menu dismissed without a choice can open
            // again on the next click.
            PostMessageW(window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            command
        };
        match usize::try_from(command) {
            Ok(COMMAND_OPEN) => Some(ItemEvent::OpenWindow),
            Ok(COMMAND_EXIT) => Some(ItemEvent::Quit),
            _ => None,
        }
    }

    /// Draws the icon again when the taskbar has changed between light and dark.
    fn follow_colour_mode(&self, window: HWND) {
        let light = taskbar_is_light();
        if light == self.light.get() {
            return;
        }
        let icon = draw_icon(light);
        if icon.is_null() {
            return;
        }
        let previous = self.icon.replace(icon);
        self.light.set(light);
        let mut data = icon_data(window, self.named.get());
        data.uFlags |= NIF_ICON;
        data.hIcon = icon;
        // SAFETY: the data is live, and the previous icon is no longer shown.
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
            if !previous.is_null() {
                DestroyIcon(previous);
            }
        }
    }
}

/// Whether the taskbar is light, which calls for a dark icon. Windows keeps the choice
/// in the registry and shows a dark taskbar when it holds none.
fn taskbar_is_light() -> bool {
    let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let name = wide("SystemUsesLightTheme");
    let mut value = 0u32;
    let mut length = size_of::<u32>() as u32;
    // SAFETY: the strings end in zero, and the value is writable for the length given.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&raw mut value).cast(),
            &mut length,
        )
    };
    status == 0 && value != 0
}

/// The app's headphones in the size of a notification area icon, dark for a light
/// taskbar and light for a dark one. Null when it cannot be drawn.
fn draw_icon(light_taskbar: bool) -> HICON {
    // SAFETY: reads a system metric.
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let Some(pixels) = icon_pixels(side as u32, if light_taskbar { 0 } else { 255 }) else {
        return ptr::null_mut();
    };
    let mask = icon_mask(side as u32, &pixels);
    // SAFETY: both buffers hold the bits of an icon of this size.
    unsafe {
        CreateIcon(
            ptr::null_mut(),
            side,
            side,
            1,
            32,
            mask.as_ptr(),
            pixels.as_ptr(),
        )
    }
}

/// The headphones drawn `side` pixels wide in one shade of grey: four bytes a pixel,
/// with the shade in the three colours and the coverage as the transparency. A pixel the
/// drawing leaves empty is all zeroes.
fn icon_pixels(side: u32, shade: u8) -> Option<Vec<u8>> {
    let markup = icons::svg_markup("icons/headphones.svg")?;
    let tree = usvg::Tree::from_str(markup, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(side, side)?;
    let scale = side as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(
        pixmap
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| match pixel[3] {
                0 => [0; 4],
                coverage => [shade, shade, shade, coverage],
            })
            .collect(),
    )
}

/// The mask of an icon's pixels: one bit a pixel, set where the pixel is empty, in rows
/// that end on a 16-bit boundary. Windows takes an icon's transparency from its colour
/// bits where it draws with them, and from the mask where it does not.
fn icon_mask(side: u32, pixels: &[u8]) -> Vec<u8> {
    let side = side as usize;
    let stride = side.div_ceil(16) * 2;
    let mut mask = vec![0u8; stride * side];
    for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] == 0 {
            let (row, column) = (index / side, index % side);
            mask[row * stride + column / 8] |= 0x80 >> (column % 8);
        }
    }
    mask
}

/// The edges of a rectangle on the screen, in the units GPUI places windows in.
#[derive(Clone, Copy, Debug)]
struct Edges {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Edges {
    fn scaled(rect: RECT, scale: f32) -> Self {
        Self {
            left: rect.left as f32 / scale,
            top: rect.top as f32 / scale,
            right: rect.right as f32 / scale,
            bottom: rect.bottom as f32 / scale,
        }
    }
}

#[derive(Debug, PartialEq)]
struct Place {
    x: f32,
    y: f32,
    height: f32,
    max_height: f32,
    grows_up: bool,
}

/// Places a popover beside the icon and inside `work`, the area the taskbar leaves to
/// windows. The popover is centred on the icon and kept on the screen.
///
/// The taskbar lies outside that area, along any edge of the screen, and so does an icon
/// in it. An icon inside the area is in the panel of hidden icons.
fn place(icon: Edges, work: Edges, width: f32, height: f32) -> Place {
    let left = work.left + MARGIN;
    let x = ((icon.left + icon.right) / 2. - width / 2.)
        .round()
        .clamp(left, (work.right - MARGIN - width).max(left));
    let (top, bottom) = (work.top + MARGIN, work.bottom - MARGIN);
    let (top, bottom, grows_up) = if icon.bottom <= work.top {
        // A taskbar along the top: the popover hangs under it.
        (top, bottom, false)
    } else if icon.top >= work.bottom {
        // A taskbar along the bottom: the popover stands on it.
        (top, bottom, true)
    } else if icon.right <= work.left || icon.left >= work.right {
        // A taskbar at the side: the popover is beside it, at the end of the screen
        // the icon is nearer to.
        let nearer_the_bottom = icon.top + icon.bottom >= work.top + work.bottom;
        (top, bottom, nearer_the_bottom)
    } else {
        // Among the hidden icons: the popover takes the side of the icon with more room.
        let (above, below) = (icon.top - MARGIN, icon.bottom + MARGIN);
        if above - top >= bottom - below {
            (top, above, true)
        } else {
            (below, bottom, false)
        }
    };
    let max_height = (bottom - top).max(height / 2.);
    let height = height.min(max_height);
    Place {
        x,
        y: if grows_up {
            top.max(bottom - height)
        } else {
            top
        },
        height,
        max_height,
        grows_up,
    }
}

/// The handle Windows knows a GPUI window by.
fn win32_handle(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

/// Brings back the border that Windows 11 draws around a window. GPUI turns it off for a
/// popup, and it is all that sets the edge of the popover apart from what lies behind.
pub(crate) fn restore_border(window: &Window) {
    let Some(window) = win32_handle(window) else {
        return;
    };
    let color = DWMWA_COLOR_DEFAULT;
    // SAFETY: the window is open, and the value is live and of the size passed with it.
    // Windows 10 does not know the attribute and changes nothing.
    unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_BORDER_COLOR as u32,
            (&raw const color).cast(),
            size_of_val(&color) as u32,
        );
    }
}

/// Gives a popover window that opened above the icon a content area `height` device
/// pixels tall. The window keeps its lower edge where it is and moves its upper edge.
pub(crate) fn grow_popover_up(window: &Window, height: i32, cx: &mut App) {
    let popover = Window::window_handle(window);
    // Moving a window makes Windows call back into GPUI, which the update that asks for
    // the height is still inside of.
    cx.spawn(async move |cx| {
        // The popover can have closed since, and Windows gives the handle of a closed
        // window to a later one.
        let Ok(Some(window)) = popover.update(cx, |_, window, _| win32_handle(window)) else {
            return;
        };
        // SAFETY: the window is open, and the structures are live and writable.
        unsafe {
            let (mut frame, mut client): (RECT, RECT) = (zeroed(), zeroed());
            if GetWindowRect(window, &mut frame) == 0 || GetClientRect(window, &mut client) == 0 {
                return;
            }
            let growth = height - (client.bottom - client.top);
            if growth != 0 {
                SetWindowPos(
                    window,
                    ptr::null_mut(),
                    frame.left,
                    frame.top - growth,
                    frame.right - frame.left,
                    frame.bottom - frame.top + growth,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    })
    .detach();
}

/// Makes this process the one instance of the app in the user's session. When another
/// instance is running, asks it to show its window, or shows the dialog it failed with,
/// and returns `false`.
pub(crate) fn claim_instance() -> bool {
    let (name, class_name) = (wide(INSTANCE_NAME), wide(CLASS_NAME));
    // An instance that is starting holds the claim before it has the window that takes
    // the request, and one that is quitting has lost that window before it lets go of
    // the claim. Both pass, so the launch looks again.
    for _ in 0..INSTANCE_TRIES {
        // SAFETY: the strings end in zero, and the mutex is closed only where this
        // process does not keep it.
        unsafe {
            let mutex = CreateMutexW(ptr::null(), 0, name.as_ptr());
            if mutex.is_null() || GetLastError() != ERROR_ALREADY_EXISTS {
                // The mutex is never closed: the process holds it until it ends, which
                // is what releases the claim.
                return true;
            }
            CloseHandle(mutex);
            if failure::show_again() {
                return false;
            }
            let window = FindWindowW(class_name.as_ptr(), ptr::null());
            if !window.is_null() {
                // Only the process the user just started may bring a window to the
                // front, and it passes that on.
                let mut process = 0u32;
                GetWindowThreadProcessId(window, &mut process);
                AllowSetForegroundWindow(process);
                PostMessageW(window, WM_SHOW_WINDOW, 0, 0);
                return false;
            }
        }
        std::thread::sleep(INSTANCE_WAIT);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{Edges, MARGIN, icon_mask, icon_pixels, place};

    /// A 1920 by 1080 screen whose taskbar takes 48 pixels along one edge.
    const SCREEN: (f32, f32) = (1920., 1080.);

    fn edges(left: f32, top: f32, right: f32, bottom: f32) -> Edges {
        Edges {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_popover_opens_above_an_icon_in_a_taskbar_along_the_bottom() {
        let work = edges(0., 0., SCREEN.0, SCREEN.1 - 48.);
        let icon = edges(1500., 1044., 1524., 1068.);
        let place = place(icon, work, 340., 360.);
        assert_eq!(place.x, 1512. - 170.);
        assert_eq!(place.y + place.height, work.bottom - MARGIN);
        assert_eq!(place.height, 360.);
        assert_eq!(place.max_height, work.bottom - 2. * MARGIN);
        assert!(place.grows_up);
    }

    #[test]
    fn a_popover_stays_inside_the_area_the_taskbar_leaves() {
        let work = edges(0., 0., SCREEN.0, SCREEN.1 - 48.);
        let at_the_right_edge = place(edges(1890., 1044., 1914., 1068.), work, 340., 360.);
        assert_eq!(at_the_right_edge.x, SCREEN.0 - MARGIN - 340.);
        let at_the_left_edge = place(edges(4., 1044., 28., 1068.), work, 340., 360.);
        assert_eq!(at_the_left_edge.x, MARGIN);
    }

    #[test]
    fn a_popover_hangs_under_a_taskbar_along_the_top() {
        let work = edges(0., 48., SCREEN.0, SCREEN.1);
        let place = place(edges(1500., 12., 1524., 36.), work, 340., 360.);
        assert_eq!(place.y, 48. + MARGIN);
        assert!(!place.grows_up);
    }

    #[test]
    fn a_popover_opens_above_an_icon_among_the_hidden_icons() {
        let work = edges(0., 0., SCREEN.0, SCREEN.1 - 48.);
        let place = place(edges(1700., 900., 1724., 924.), work, 340., 360.);
        assert_eq!(place.y + place.height, 900. - MARGIN);
        assert!(place.grows_up);
    }

    #[test]
    fn a_popover_opens_below_an_icon_among_the_hidden_icons_under_a_taskbar_along_the_top() {
        let work = edges(0., 48., SCREEN.0, SCREEN.1);
        let place = place(edges(1700., 70., 1724., 94.), work, 340., 360.);
        assert_eq!(place.y, 94. + MARGIN);
        assert_eq!(place.height, 360.);
        assert_eq!(place.max_height, SCREEN.1 - MARGIN - (94. + MARGIN));
        assert!(!place.grows_up);
    }

    #[test]
    fn a_popover_opens_beside_a_taskbar_at_the_side() {
        let work = edges(0., 0., SCREEN.0 - 60., SCREEN.1);
        let near_the_bottom = place(edges(1872., 960., 1896., 984.), work, 340., 360.);
        assert_eq!(near_the_bottom.x, work.right - MARGIN - 340.);
        assert_eq!(
            near_the_bottom.y + near_the_bottom.height,
            SCREEN.1 - MARGIN
        );
        assert_eq!(near_the_bottom.max_height, SCREEN.1 - 2. * MARGIN);
        assert!(near_the_bottom.grows_up);
        let near_the_top = place(edges(1872., 40., 1896., 64.), work, 340., 360.);
        assert_eq!(near_the_top.y, MARGIN);
        assert_eq!(near_the_top.max_height, SCREEN.1 - 2. * MARGIN);
        assert!(!near_the_top.grows_up);
        let on_the_left = place(
            edges(18., 960., 42., 984.),
            edges(60., 0., SCREEN.0, SCREEN.1),
            340.,
            360.,
        );
        assert_eq!(on_the_left.x, 60. + MARGIN);
    }

    #[test]
    fn a_popover_is_no_taller_than_the_space_it_opens_in() {
        let work = edges(0., 0., 800., 300.);
        let place = place(edges(700., 310., 724., 334.), work, 340., 360.);
        assert_eq!(place.max_height, 300. - 2. * MARGIN);
        assert_eq!(place.height, place.max_height);
        assert_eq!(place.y, MARGIN);
    }

    #[test]
    fn the_icon_is_drawn_in_one_shade_with_some_of_it_covered() {
        for shade in [0, 255] {
            let pixels = icon_pixels(16, shade).unwrap();
            assert_eq!(pixels.len(), 16 * 16 * 4);
            let pixels = pixels.as_chunks::<4>().0;
            assert!(pixels.iter().all(|pixel| match pixel[3] {
                0 => *pixel == [0; 4],
                _ => pixel[..3] == [shade; 3],
            }));
            assert!(pixels.iter().any(|pixel| pixel[3] > 128));
            assert!(pixels.iter().any(|pixel| pixel[3] == 0));
        }
    }

    #[test]
    fn the_mask_marks_the_empty_pixels_in_rows_of_whole_words() {
        // Three pixels a row: a row of the mask takes one word, of which it uses three
        // bits.
        let covered = [255, 255, 255, 200];
        let empty = [0; 4];
        let pixels = [
            [covered, empty, empty],
            [empty, covered, empty],
            [empty, empty, empty],
        ]
        .as_flattened()
        .as_flattened()
        .to_vec();
        assert_eq!(
            icon_mask(3, &pixels),
            [0b0110_0000, 0, 0b1010_0000, 0, 0b1110_0000, 0]
        );
        // Twenty pixels a row take two words.
        assert_eq!(icon_mask(20, &[0; 20 * 20 * 4]).len(), 20 * 4);
    }
}
