fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }

    for file in [
        "native/channel.m",
        "native/discovery.h",
        "native/discovery.m",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    cc::Build::new()
        .files(["native/channel.m", "native/discovery.m"])
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .compile("bluebabel_rfcomm_native");
    println!("cargo:rustc-link-lib=framework=CoreBluetooth");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=IOBluetooth");
    println!("cargo:rustc-link-lib=objc");
}
