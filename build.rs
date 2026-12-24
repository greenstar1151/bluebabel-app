//! Sets `status_item` on the platforms where the app lives in an item of the menu bar or
//! the notification area, and gives the Windows executable its icon and version
//! information.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    // The platforms where the app lives in an item of the menu bar or the notification
    // area, with a popover as its main surface.
    println!("cargo::rustc-check-cfg=cfg(status_item)");
    if matches!(os.as_str(), "macos" | "windows") {
        println!("cargo::rustc-cfg=status_item");
    }
    if os == "windows" {
        embed_windows_resources();
    }
}

fn embed_windows_resources() {
    println!("cargo::rerun-if-changed=packaging/windows/bluebabel.rc");
    println!("cargo::rerun-if-changed=packaging/windows/bluebabel.ico");
    let [major, minor, patch] = ["MAJOR", "MINOR", "PATCH"].map(|part| {
        std::env::var(format!("CARGO_PKG_VERSION_{part}")).expect("Cargo sets the version")
    });
    embed_resource::compile(
        "packaging/windows/bluebabel.rc",
        [
            format!("VERSION_NUMBERS={major},{minor},{patch},0"),
            format!("VERSION_TEXT=\"{}\"", env!("CARGO_PKG_VERSION")),
        ],
    )
    .manifest_required()
    .expect("the icon and the version information must compile");
}
