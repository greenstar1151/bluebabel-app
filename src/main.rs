#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod builtins;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    bluebabel_app::run(builtins::PLUGINS, builtins::RECORDING)
}
