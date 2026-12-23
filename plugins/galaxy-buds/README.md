# Galaxy Buds

The `family` profile matches every device that offers the Galaxy RFCOMM service with the Bluetooth-assigned vendor ID (`0x0075`) in the [manifest](plugin.toml). The product ID cannot tell models apart because several models publish the same one as Buds4 Pro. Models that use the Bluetooth-assigned serial port service instead (Buds, Buds+, Buds Live, Buds Pro) are not matched. The host resolves the RFCOMM channel from discovery.

The engine waits passively for the headset's first valid status or mode report and marks the session ready. If no valid report arrives within 5 seconds of the connection opening, the engine ends the session. Battery, placement and noise readings start unknown.

The engine identifies the model from the extended status report (`0x61`): payload bytes 14-15 and 16-17 hold the little-endian identifiers of the left and right earbuds (one identifier per color). Both earbuds must name the same model in [`src/model.rs`](src/model.rs). Until a report names a known model, and for a model missing from that list, the engine publishes only battery and placement, with no model name, firmware, or noise state; the app then displays the paired name.

Once the model is identified, the engine publishes its name and, for Buds3, Buds3 Pro, Buds3 FE, Buds4 and Buds4 Pro, requests firmware info (`0x26`). Those models answer with the build as text, and the engine accepts only an ASCII alphanumeric build string that starts with the model's own prefix. The other listed models (Buds2, Buds Core, Buds2 Pro and Buds FE) pack the build into three bytes with Bluetooth addresses right behind them, so the engine neither asks them nor reads that reply.

## Models

Buds4 Pro is the only model with recorded sessions. Only for Buds4 Pro does the engine enable mode changes (off, noise cancelling, ambient sound and adaptive, at write level `verified`), report placement restrictions, read earbud charging flags from byte 43 of the extended status, and read the single earbud setting from byte 28 of the extended status and byte 3 of the mode notification. Mode changes send `0x78` and confirm on an attributable `0x42` acknowledgement, `0x77` mode notification, or matching `0x61` transition.

Buds2, Buds2 Pro, Buds Core, Buds FE, Buds3, Buds3 Pro, Buds3 FE and Buds4 are read-only. For these models the engine reports battery, placement, active noise mode, and the modes the model is known to have, each with write level `none` and no restriction. A recognized mode that the earbuds report and that is missing from the model's list joins it. Their charging state comes only from the short status (`0x60`). Their identifiers, mode lists and layouts are known from public implementations, not observed on a device; the plugin has no recorded session with them.

## Battery and charging

The short status (`0x60`) carries the levels of the left earbud, the right earbud and the case in payload bytes 1, 2 and 6. The extended status (`0x61`) carries them in bytes 2, 3 and 7. A zero level means the component is absent, with one exception: the extended status can report a case level of zero while short status reports state one, so its zero keeps the case level the engine already holds.

Byte 7 of the short status holds the charging flags: `0x10` for the left earbud, `0x04` for the right earbud and `0x01` for the case. The engine also accepts a short status that ends before the charging flags (7 bytes); charging then stays unknown until a report with flags arrives. For Buds4 Pro, byte 43 of the extended status holds the same earbud flags (`0x10` and `0x04`). A report without flags keeps the charging state of an earbud whose placement is unchanged; the state of an earbud that has moved is unknown until the next report with flags. Although one recorded extended status report set the case flag (`0x01`), the engine takes the case's charging state from the short status alone, so it stays unknown until a short status with flags arrives and follows the latest one afterwards. For the other models, byte 43 is not read and charging state comes only from the short status. The mode notification (`0x77`) carries nothing about the batteries.

These offsets come from sessions traced on macOS with Buds4 Pro firmware `R640XXU0AZD2` in which each earbud went into and out of the open case, alone and together. Across their extended status reports, each earbud flag followed its earbud into and out of the case, at times one report behind the placement byte, and only one report set the case flag.

## Placement and restrictions

Each status report carries one placement byte with the left earbud in the high nibble and the right earbud in the low nibble. The values are 1 for worn, 2 for out of the ear and 3 for in the case. The byte is payload byte 5 of the short status (`0x60`), byte 6 of the extended status (`0x61`) and byte 1 of the mode notification (`0x77`). The engine publishes a placement reading for each earbud whose value is one of these three.

For Buds4 Pro, the earbuds turn down mode changes depending on placement, and the engine reports the affected options as restricted:

| Placement | Accepted modes | Restriction on the others |
| --- | --- | --- |
| Both earbuds worn | All four | None |
| One earbud worn, single earbud setting off | Off and ambient sound | `needs_both_worn` |
| One earbud worn, single earbud setting on | All four | None |
| No earbud worn | Off | `needs_worn` |

The single earbud setting is the earbuds' option to use noise controls with one earbud. On Buds4 Pro it is payload byte 28 of the extended status and byte 3 of the mode notification, 0 for off and 1 for on. Until a report states it, and whenever an earbud's placement value is not one of the three above, the engine reports no restriction. For the other models, the engine neither reads this setting nor reports restrictions.

When no earbud is worn the earbuds switch to off by themselves. A request they turn down is answered with a `0x42` acknowledgement that quotes the mode in effect where it would otherwise quote the requested mode, so the request settles as `different`.

These rules come from sessions traced on macOS with Buds4 Pro firmware `R640XXU0AZD2`, with the setting off and on. Each mode was requested with one earbud out, both out, and both in the open case. The engine tests rebuild the reports of those sessions from the bytes named above.

## Replay

The [discovery fixture](fixtures/buds4-pro-discovery.toml) contains the service UUID and Device ID fields from the macOS SDP cache. The [status fixture](fixtures/buds4-pro-status.txt) reconstructs the extended status report pushed over RFCOMM on macOS by Buds4 Pro firmware `R640XXU0AZD2`. Its 18-byte payload preserves the status revision, battery fields, noise mode, and the model identifiers of both earbuds. Its expected readings are 85% left, 70% right, no case reading, and noise cancelling. Synthetic protocol tests cover short status reports, mode notifications, model identification, and the read-only models.

Run the protocol tests with `cargo test --locked -p bluebabel-galaxy-buds`. Run the built-in registry and replay tests with `cargo test --locked -p bluebabel-app --bin bluebabel-app galaxy`.
