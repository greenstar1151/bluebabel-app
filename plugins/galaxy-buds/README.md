# Galaxy Buds

The Galaxy Buds4 Pro profile reads battery levels, firmware version, and the active noise mode, and can switch between off, noise cancelling, ambient sound, and adaptive modes over the Galaxy RFCOMM service. The host selects it by the service UUID and the Bluetooth-assigned vendor and product IDs in the [manifest](plugin.toml), then resolves the RFCOMM channel from discovery.

The engine arms a 5-second handshake timer and waits passively for the headset's first valid status or mode report before cancelling the timer, publishing identity, requesting firmware info (`0x26`), and marking the session ready; if the timer elapses first, it ends the session. Battery and noise readings start unknown. A zero battery field means the component is absent. The extended status reader reports the earbud and case levels and the active mode. Charging flags are decoded from short status reports. Mode changes send `0x78` and confirm on an attributable `0x42` acknowledgement, `0x77` mode notification, or matching `0x61` transition.

## Replay

The [discovery fixture](fixtures/buds4-pro-discovery.toml) contains the service UUID and Device ID fields from the macOS SDP cache. The [status fixture](fixtures/buds4-pro-status.txt) reconstructs the extended status report pushed over RFCOMM on macOS by Buds4 Pro firmware `R640XXU0AZD2`. It preserves the status revision, battery fields and noise mode. Its expected readings are 85% left, 70% right, no case reading, and noise cancelling. Synthetic protocol tests cover short status reports and mode notifications.

Run the protocol tests with `cargo test --locked -p bluebabel-galaxy-buds`. Run the built-in registry and replay tests with `cargo test --locked -p bluebabel-app --bin bluebabel-app galaxy`.
