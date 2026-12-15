//! Names the parts of the app that only some platforms have.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // The platforms on which `bluebabel-rfcomm` reaches a headset. The app lists and
    // connects devices there, and previews a recorded session everywhere else.
    println!("cargo::rustc-check-cfg=cfg(bluetooth)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if matches!(os.as_str(), "macos" | "windows") {
        println!("cargo::rustc-cfg=bluetooth");
    }
    // The platforms where the app lives in an item of the menu bar or the notification
    // area, with a popover as its main surface.
    println!("cargo::rustc-check-cfg=cfg(status_item)");
    if matches!(os.as_str(), "macos" | "windows") {
        println!("cargo::rustc-cfg=status_item");
    }
}
