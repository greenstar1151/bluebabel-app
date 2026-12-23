//! Dialogs for the errors that end the app or keep its window from opening.
//!
//! A release build for Windows has no console, so what it writes to standard error is
//! lost. Without a dialog, an app that cannot start looks like one that did nothing.

use std::error::Error;
use std::fmt::Display;
use std::panic::{self, PanicHookInfo};
use std::path::Path;
use std::ptr;
use std::sync::Once;
use std::thread::{self, JoinHandle};

use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW, SetForegroundWindow,
};

use crate::tray::wide;

/// The title of a dialog the app goes on after.
const TITLE: &str = "BlueBabel";
/// The title of a dialog the app ends with. Another launch finds the dialog by it.
const FATAL_TITLE: &str = "BlueBabel error";
/// The class Windows gives its dialogs.
const DIALOG_CLASS: &str = "#32770";

/// Reports a panic of the calling thread, which must be the main one. The app cannot go
/// on without that thread, and the dialog keeps it from ending until the user has read
/// why. A panic on one of GPUI's pool threads also ends the app, without a dialog.
pub fn report_panics() {
    let main = thread::current().id();
    let write = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        write(info);
        if thread::current().id() != main {
            return;
        }
        // The first panic can cause others as it unwinds the stack.
        static REPORT: Once = Once::new();
        REPORT.call_once(|| {
            wait(show(
                FATAL_TITLE,
                "BlueBabel ran into a problem and has to close.",
                describe(info),
            ));
        });
    }));
}

/// Reports the error that kept the app from starting, and returns once the user has
/// closed the dialog.
pub fn report_start(error: &dyn Error) {
    wait(show(FATAL_TITLE, "BlueBabel couldn't start.", error));
}

/// Brings the dialog of an instance that has failed to the front, and returns whether
/// there is one. That instance no longer answers, and it ends when the user closes the
/// dialog.
pub(crate) fn show_again() -> bool {
    bring_forward(FATAL_TITLE)
}

/// What a dialog says when the window or the popover did not open.
pub(crate) const WINDOW_FAILED: &str = "BlueBabel couldn't open its window. It's still running \
     in the notification area, and you can try again from there.";
/// What a dialog says when the About window did not open.
pub(crate) const ABOUT_FAILED: &str = "BlueBabel couldn't open the About window.";

/// Reports the error that kept a window from opening. The app goes on.
pub(crate) fn report_window(message: &'static str, error: impl Display) {
    let error = error.to_string();
    // Another window coming to the front calls into GPUI's before the change is complete,
    // so this too happens on another thread than the one that is updating the app.
    let _ = thread::Builder::new().spawn(move || {
        // Each click on the icon can fail again while the dialog is open, and the dialog
        // can be behind another window.
        if !bring_forward(TITLE) {
            show(TITLE, message, error);
        }
    });
}

/// Brings the open dialog with this title to the front, and returns whether there is one.
fn bring_forward(title: &str) -> bool {
    let (class_name, title) = (wide(DIALOG_CLASS), wide(title));
    // SAFETY: the strings end in zero, and Windows checks the handle.
    unsafe {
        let dialog = FindWindowW(class_name.as_ptr(), title.as_ptr());
        if dialog.is_null() {
            return false;
        }
        SetForegroundWindow(dialog);
    }
    true
}

/// The message of a panic, and the place in the source it names. The rest of the path
/// belongs to the machine that built the app.
fn describe(info: &PanicHookInfo<'_>) -> String {
    let message = info.payload_as_str().unwrap_or("unknown error");
    match info.location() {
        Some(location) => {
            let path = Path::new(location.file());
            let file = path.file_name().unwrap_or(path.as_os_str());
            format!("{message} ({}:{})", file.display(), location.line())
        }
        None => message.to_owned(),
    }
}

/// Shows a dialog from a thread of its own. A dialog hands the messages of its thread to
/// the other windows of that thread, and GPUI's cannot take one while the app is being
/// updated or has panicked.
fn show(title: &str, summary: &str, detail: impl Display) -> Option<JoinHandle<()>> {
    // A debug build has a console, which shows the error.
    if cfg!(debug_assertions) {
        return None;
    }
    let (title, text) = (wide(title), wide(&format!("{summary}\n\n{detail}")));
    thread::Builder::new()
        .spawn(move || {
            // SAFETY: the strings end in zero and outlive the call.
            unsafe {
                MessageBoxW(
                    ptr::null_mut(),
                    text.as_ptr(),
                    title.as_ptr(),
                    MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
                );
            }
        })
        .ok()
}

fn wait(dialog: Option<JoinHandle<()>>) {
    if let Some(dialog) = dialog {
        let _ = dialog.join();
    }
}
