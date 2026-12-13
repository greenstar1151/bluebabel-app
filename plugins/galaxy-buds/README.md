# Galaxy Buds

The Galaxy Buds4 Pro profile reads battery levels and the active noise mode from status reports on the Galaxy RFCOMM service. The plugin is read-only. The host selects it by the service UUID and the Bluetooth-assigned vendor and product IDs in the [manifest](plugin.toml), then resolves the RFCOMM channel from discovery.

The engine waits passively for the headset's first valid status or mode report before publishing identity and marking the session ready. Battery and noise readings start unknown. A zero battery field means the component is absent. The extended status reader reports the earbud and case levels and the active mode. Charging flags are decoded from short status reports.

## Replay

The [discovery fixture](fixtures/buds4-pro-discovery.toml) contains the service UUID and Device ID fields from the macOS SDP cache. The [status fixture](fixtures/buds4-pro-status.txt) reconstructs the extended status report pushed over RFCOMM on macOS by Buds4 Pro firmware `R640XXU0AZD2`. It preserves the status revision, battery fields and noise mode. Its expected readings are 85% left, 70% right, no case reading, and noise cancelling. Synthetic protocol tests cover short status reports and mode notifications.

Run the protocol tests with `cargo test --locked -p bluebabel-galaxy-buds`. Run the built-in registry and replay tests with `cargo test --locked -p bluebabel-app --bin bluebabel-app galaxy`.
