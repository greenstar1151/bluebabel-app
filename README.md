# BlueBabel

BlueBabel is a desktop app in development for managing Bluetooth headphones and earbuds from different brands on macOS, Windows, and Linux. The goal is to give you one place to see which headset is connected, check its battery levels, and choose a noise mode it supports.

Support for a device family comes from a plugin. A plugin’s manifest describes how to recognize compatible devices, and its engine interprets device messages and translates a choice such as noise cancellation into the command that device understands. The [device plugin specification](spec/0.2/README.md) defines this contract, the [`bluebabel-device-contract`](crates/device-contract/src/lib.rs) crate is its Rust binding, and each directory under [`plugins/`](plugins/README.md) holds one plugin. To propose a contract change or contribute device evidence, see [Contributing](CONTRIBUTING.md).

## Build from source

Install Rust with [rustup](https://rustup.rs/).

- On macOS, install the Xcode Command Line Tools.
- On Windows, install the Visual Studio C++ build tools and Windows SDK.
- On Linux, install your distribution’s packages for a C/C++ toolchain, `pkg-config`, and development files for Fontconfig, FreeType, Wayland, XCB, and libxkbcommon (including its X11 module). On Ubuntu:

  ```sh
  sudo apt-get install build-essential pkg-config libfontconfig-dev libfreetype-dev \
    libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
  ```

  To run the app, you also need a Vulkan-capable graphics driver and the Vulkan loader library (on Ubuntu, `libvulkan1`, which desktop installations normally include).

## Preview the app on macOS

On macOS, running the executable from source opens a preview that needs no headset or Bluetooth connection. It replays a recorded headset session bundled with the app: it matches the service UUID and PnP ID stored with the session against the built-in plugins, passes the recorded bytes to the selected engine, and displays the model name, battery readings, and noise mode the engine reports.

```sh
cargo run --locked
```

To connect a headset, follow the section for your system: [macOS](#connect-a-headset-on-macos), [Windows](#connect-a-headset-on-windows) or [Linux](#connect-a-headset-on-linux).

## Connect a headset on macOS

Pair your headset in System Settings, then build and open the app bundle. The build uses Python 3 from the Xcode Command Line Tools and signs the bundle for local use.

```sh
python3 scripts/bundle-macos.py
open target/BlueBabel.app
```

BlueBabel adds an icon to the menu bar. Click the icon for a popover that shows one headset’s connection, battery and noise control, with your other audio devices listed below it. Until BlueBabel has access to Bluetooth, starting it also opens its window, which asks for that access. After that it starts in the menu bar alone; to open the window, click **Open BlueBabel** in the popover or open the app again. Closing the window leaves BlueBabel running in the menu bar, and the Dock shows it only while the window is open. To quit, click **Quit** in the popover or press ⌘Q in the window.

## Connect a headset on Windows

Pair your headset in Settings, then run the app.

```sh
cargo run --locked
```

BlueBabel opens its window, which lists your paired devices, and adds an icon to the notification area of the taskbar. Windows may keep a new icon among the hidden ones, behind the arrow beside the notification area. Click the icon for a popover that shows one headset’s connection, battery and noise control, with your other audio devices listed below it. Closing the window leaves BlueBabel running in the notification area. To open the window again, click **Open BlueBabel** in the popover or in the icon’s right-click menu, or start BlueBabel again. To quit, click **Exit** in the popover or in that menu.

### Build and install an MSIX package

To install BlueBabel as an MSIX package instead of running it with Cargo, you need Python 3.11 or later in addition to the Windows SDK. Running `python scripts/package-windows.py` builds the release executable and writes an unsigned package to `target\BlueBabel.msix`.

Windows installs a package only when it is signed with a certificate the computer trusts. Passing `--certificate <thumbprint>` signs the package with a code signing certificate from your personal store and takes the package’s publisher from the certificate’s subject, because Windows requires the two to match.

For local use, create a self-signed certificate in PowerShell (it prints the thumbprint) and export its public certificate to a file outside the repository using a full path.

```powershell
New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=BlueBabel' -CertStoreLocation Cert:\CurrentUser\My
Export-Certificate -Cert Cert:\CurrentUser\My\<thumbprint> -FilePath '<full-path>\BlueBabel.cer'
```

Import that file into `Cert:\LocalMachine\TrustedPeople` in an elevated PowerShell.

```powershell
Import-Certificate -FilePath '<full-path>\BlueBabel.cer' -CertStoreLocation Cert:\LocalMachine\TrustedPeople
```

Then build and install the signed package from a normal PowerShell in the repository.

```powershell
python scripts/package-windows.py --certificate <thumbprint>
Add-AppxPackage target\BlueBabel.msix
```

Quit BlueBabel before installing an update. Because the package takes its version from `Cargo.toml`, Windows refuses a rebuilt package with the same version; remove the installed one first with `Get-AppxPackage dev.bluebabel.app | Remove-AppxPackage`. Uninstall BlueBabel from Settings like any other app.

Trusting a certificate affects the whole computer. When you no longer need it, withdraw that trust in an elevated PowerShell.

```powershell
Remove-Item Cert:\LocalMachine\TrustedPeople\<thumbprint>
```

In a normal PowerShell, delete the certificate, its private key, and the public copy `New-SelfSignedCertificate` puts in `Cert:\CurrentUser\CA`.

```powershell
Remove-Item Cert:\CurrentUser\My\<thumbprint> -DeleteKey
Remove-Item Cert:\CurrentUser\CA\<thumbprint>
```

## Connect a headset on Linux

Pair your headset in your desktop’s Bluetooth settings, then run the app.

```sh
cargo run --locked
```

BlueBabel uses BlueZ, the Bluetooth service on Linux desktops, which must be installed and running. The app does not need root privileges.

BlueBabel opens its window, which lists your paired devices. On a desktop with a tray, it also adds an icon to the tray. GNOME has a tray only with an extension (AppIndicator and KStatusNotifierItem Support); Ubuntu includes and enables it by default. With a tray, closing the window leaves BlueBabel running with the headset’s connection open; without a tray, closing the window quits BlueBabel. The headset stays connected to the computer for audio in either case. Clicking the icon opens the window; GNOME instead shows the icon’s menu on a click and opens the window on a double click. The menu has **Open BlueBabel** and **Quit**. Starting BlueBabel again brings back the window of the running app; when it is started from a terminal, GNOME may only show a notification that opens the window. To quit, click **Quit** in the icon’s menu or press Ctrl+Q in the window.

### Add BlueBabel to the app menu

`packaging/linux/share` holds a desktop entry and the app’s icon in several sizes, laid out like `~/.local/share`. Installing them adds BlueBabel to the app menu and gives its window the app’s icon in the dock and the window switcher. On Wayland and X11, GNOME takes a window’s icon only from an installed desktop entry, so without this step the window has a generic icon.

Build the release executable and install the files from the repository.

```sh
cargo build --release --locked
install -D target/release/bluebabel-app ~/.local/bin/bluebabel-app
cp -r packaging/linux/share ~/.local/
```

The desktop entry starts `bluebabel-app` from `PATH`, so `~/.local/bin` must be in the session’s `PATH`. On Ubuntu, the session includes it from the next login once the directory exists.

To remove the installed files:

```sh
rm ~/.local/bin/bluebabel-app ~/.local/share/applications/dev.bluebabel.app.desktop
find ~/.local/share/icons/hicolor -name 'dev.bluebabel.app.*' -delete
```

## Use a headset

Choose a headset from the paired-device list and click **Connect**. BlueBabel connects to a headset only when you ask. That connection stays open with the window closed as long as BlueBabel keeps running, until you disconnect or quit. BlueBabel checks for a compatible device plugin when you connect. Battery levels and the noise mode reflect what the headset reports. While a mode change is pending, BlueBabel keeps showing the last reported mode and then shows the request’s outcome.

## Record a session

To keep a trace of each connection, start the app with `--trace-sessions` and the absolute path of a directory. The option is read at launch, so quit BlueBabel first if it is running. On Linux a second launch with `--trace-sessions` ends with an error that says so; on Windows a second launch only brings the running app’s window to the front.

On macOS:

```sh
open target/BlueBabel.app --args --trace-sessions "$PWD/traces"
```

On Windows and Linux, pass the option to the executable. On Windows:

```powershell
cargo run --locked -- --trace-sessions "$PWD\traces"
```

On Linux:

```sh
cargo run --locked -- --trace-sessions "$PWD/traces"
```

Each connection that reaches a device plugin writes one JSON Lines file to that directory, named after the plugin, the model and the start time. The first line names the plugin, the model and the discovery facts that selected it. Every other line holds one input the engine received, the milliseconds elapsed since the first input, and the effects the engine returned. This is the record the specification asks for under [deterministic replay](spec/0.2/conformance.md#failure-and-replay). Delivering the same inputs to the same engine must reproduce the effects, and [`Trace::replay`](src/trace.rs) checks a trace against the registered plugins.

BlueBabel adds neither the headset's Bluetooth address nor its name to a trace. On macOS and Linux only your user account can read the file, and on Windows the file takes the access rules of its directory. A trace does hold every byte exchanged with the headset, and a headset can report identifiers such as its serial number, name or Bluetooth address in those bytes, so check a trace before you share it. If the trace file cannot be created, the connection does not start.

## License

Licensed under [Apache-2.0](LICENSE). The Pretendard font files in `assets/fonts` are licensed under the [SIL Open Font License 1.1](packaging/licenses/texts/pretendard/LICENSE).

To view the licenses of the open-source software BlueBabel contains, click the info button at the bottom of the window (or choose **About BlueBabel** from the **BlueBabel** menu on macOS), then click **Open-source licenses**. The same licenses are also in `THIRD-PARTY-LICENSES.txt`, under `Contents/Resources` in the macOS app bundle and at the root of the Windows package.
