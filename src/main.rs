#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod builtins;

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    #[cfg(target_os = "windows")]
    bluebabel_app::failure::report_panics();
    let result = start();
    #[cfg(target_os = "windows")]
    if let Err(error) = &result {
        bluebabel_app::failure::report_start(error.as_ref());
    }
    result
}

fn start() -> Result<(), Box<dyn Error>> {
    let options = bluebabel_app::Options::from_args(std::env::args_os().skip(1))?;
    bluebabel_app::run(builtins::PLUGINS, builtins::RECORDING, options)
}
