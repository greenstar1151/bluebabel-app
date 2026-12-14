# Galaxy Buds

The Galaxy Buds4 Pro profile reads battery levels, firmware version, earbud placement, and the active noise mode, and can switch between off, noise cancelling, ambient sound, and adaptive modes over the Galaxy RFCOMM service. The host selects it by the service UUID and the Bluetooth-assigned vendor and product IDs in the [manifest](plugin.toml), then resolves the RFCOMM channel from discovery.

The engine waits passively for the headset's first valid status or mode report. On that report it publishes identity, requests firmware info (`0x26`), and marks the session ready. If no valid report arrives within 5 seconds of the connection opening, the engine ends the session. Battery and noise readings start unknown. A zero battery field means the component is absent. The extended status reader reports the earbud and case levels, the placement of each earbud and the active mode. Charging flags are decoded from short status reports. Mode changes send `0x78` and confirm on an attributable `0x42` acknowledgement, `0x77` mode notification, or matching `0x61` transition.

## Placement and restrictions

Each status report carries one placement byte with the left earbud in the high nibble and the right earbud in the low nibble. The values are 1 for worn, 2 for out of the ear and 3 for in the case. The byte is payload byte 5 of the short status (`0x60`), byte 6 of the extended status (`0x61`) and byte 1 of the mode notification (`0x77`). The engine publishes a placement reading for each earbud whose value is one of these three.

The earbuds turn down mode changes depending on placement, and the engine reports the affected options as restricted:

| Placement | Accepted modes | Restriction on the others |
| --- | --- | --- |
| Both earbuds worn | All four | None |
| One earbud worn, single earbud setting off | Off and ambient sound | `needs_both_worn` |
| One earbud worn, single earbud setting on | All four | None |
| No earbud worn | Off | `needs_worn` |

The single earbud setting is the earbuds' option to use noise controls with one earbud. It is payload byte 28 of the extended status and byte 3 of the mode notification, 0 for off and 1 for on. Until a report states it, and whenever an earbud's placement value is not one of the three above, the engine reports no restriction.

When no earbud is worn the earbuds switch to off by themselves. A request they turn down is answered with a `0x42` acknowledgement that quotes the mode in effect where it would otherwise quote the requested mode, so the request settles as `different`.

These rules come from sessions traced on macOS with Buds4 Pro firmware `R640XXU0AZD2`, with the setting off and on. Each mode was requested with one earbud out, both out, and both in the open case. The engine tests rebuild the reports of those sessions from the bytes named above.

## Replay

The [discovery fixture](fixtures/buds4-pro-discovery.toml) contains the service UUID and Device ID fields from the macOS SDP cache. The [status fixture](fixtures/buds4-pro-status.txt) reconstructs the extended status report pushed over RFCOMM on macOS by Buds4 Pro firmware `R640XXU0AZD2`. It preserves the status revision, battery fields and noise mode. Its expected readings are 85% left, 70% right, no case reading, and noise cancelling. Synthetic protocol tests cover short status reports and mode notifications.

Run the protocol tests with `cargo test --locked -p bluebabel-galaxy-buds`. Run the built-in registry and replay tests with `cargo test --locked -p bluebabel-app --bin bluebabel-app galaxy`.
