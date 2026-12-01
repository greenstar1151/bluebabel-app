# BlueBabel

BlueBabel is a desktop app in development for managing Bluetooth headphones and earbuds from different brands on macOS, Windows, and Linux. The goal is to give you one place to see which headset is connected, check its battery levels, and choose a noise mode it supports.

Support for a device family comes from a plugin. A plugin’s manifest describes how to recognize compatible devices, and its engine interprets device messages and translates a choice such as noise cancellation into the command that device understands. The [device plugin specification](spec/0.1/README.md) defines this contract, the [`bluebabel-device-contract`](crates/device-contract/src/lib.rs) crate is its Rust binding, and each directory under [`plugins/`](plugins/README.md) holds one plugin. To propose a contract change or contribute device evidence, see [Contributing](CONTRIBUTING.md).

## Run the desktop preview

The preview runs without a headset or a Bluetooth connection. It matches the recorded device's service UUID and PnP ID against the built-in plugins, replays the captured bytes through the selected engine, and displays the model name, battery readings, and noise mode the engine reports.

To build from source, install Rust with [rustup](https://rustup.rs/).

- On macOS, install the Xcode Command Line Tools.
- On Windows, install the Visual Studio C++ build tools and Windows SDK.
- On Linux, install your distribution’s packages for a C/C++ toolchain, `pkg-config`, and development files for Fontconfig, FreeType, Wayland, XCB, and libxkbcommon (including its X11 module).

```sh
cargo run --locked
```

## License

Licensed under [Apache-2.0](LICENSE).
