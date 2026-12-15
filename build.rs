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
}
