#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod builtins;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = bluebabel_app::Options::from_args(std::env::args_os().skip(1))?;
    bluebabel_app::run(builtins::PLUGINS, builtins::RECORDING, options)
}
