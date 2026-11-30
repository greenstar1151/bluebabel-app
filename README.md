# BlueBabel

BlueBabel is a desktop app in development for managing Bluetooth headphones and earbuds from different brands on macOS, Windows, and Linux. The goal is to give you one place to see which headset is connected, check its battery levels, and choose a noise mode it supports.

BlueBabel is designed around external device plugins. Each plugin would describe a headset’s features and translate a choice such as noise cancellation into the command that device understands. Someone adding support for their own headset could then share the plugin with other owners.

## Run the desktop preview

To build from source, install Rust with [rustup](https://rustup.rs/). On macOS, install the Xcode Command Line Tools. On Windows, install the Visual Studio C++ build tools and Windows SDK. On Ubuntu, install the [build dependencies listed in CI](.github/workflows/ci.yml#L27).

```sh
cargo run --locked
```
