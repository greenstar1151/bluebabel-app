# Galaxy Buds

This plugin reads battery levels, charging state, placement, and noise control state from Galaxy Buds models that speak the Galaxy RFCOMM protocol, and changes noise modes on verified models. Older models that use the Bluetooth-assigned serial port service (Buds, Buds+, Buds Live, and Buds Pro) are not matched.

## Supported models

| Models | Support level | What is read | Mode changes |
| --- | --- | --- | --- |
| Galaxy Buds4 Pro (verified with firmware `R640XXU0AZD2`) | Full control | Model name, firmware, battery and charging, placement, noise mode, placement restrictions | Verified (off, noise cancelling, ambient sound, adaptive) |
| Galaxy Buds3, Buds3 Pro, Buds3 FE, Buds4 | Read only | Model name, firmware, battery and charging, placement, noise mode | None |
| Galaxy Buds2, Buds Core, Buds2 Pro, Buds FE | Read only | Model name, battery and charging, placement, noise mode | None |
| Other devices on this service | Read only | Battery and charging, placement | None |

Support for the read-only models follows publicly known protocol layouts and has not been verified on those devices, so readings may be incomplete or wrong. To raise a model to full control, contribute device evidence as described in [Contributing device evidence](../../CONTRIBUTING.md#contributing-device-evidence).

## Discovery and handshake

The `family` profile in the [manifest](plugin.toml) matches every device that offers the Galaxy RFCOMM service (`2e73a4ad-332d-41fc-90e2-16bef06523f2`) with the Bluetooth-assigned vendor ID (`0x0075`). The product ID is omitted because several models publish the same one as Buds4 Pro. The host resolves the RFCOMM channel from discovery.

The engine waits passively for the headset's first valid status (`0x60`, `0x61`), mode notification (`0x77`), or mode acknowledgement (`0x42`) and marks the session ready. If no valid report arrives within 5 seconds of the connection opening, the engine ends the session as `unresponsive`. Battery, placement, and noise readings start unknown.

## Model identification and firmware

The engine identifies the model from the extended status report (`0x61`): payload bytes 14-15 and 16-17 hold the little-endian identifiers of the left and right earbuds (one identifier per color). Both earbuds must name the same model in [`src/model.rs`](src/model.rs). Until a report names a known model, and for any model missing from that list, the engine publishes only battery and placement, with no model name, firmware, or noise state; the app then displays the paired name.

Once the model is identified, the engine publishes its name and, for Buds3, Buds3 Pro, Buds3 FE, Buds4, and Buds4 Pro, requests firmware info (`0x26`). Those models answer with the build as text, and the engine accepts only an ASCII alphanumeric build string that starts with the model's prefix. Buds2, Buds Core, Buds2 Pro, and Buds FE pack the build into three bytes with Bluetooth addresses directly behind them, so the engine neither sends `0x26` nor reads that reply for those models.

## Noise control

The noise mode is payload byte 12 of the extended status (`0x61`), byte 0 of the mode notification (`0x77`), and byte 1 of the acknowledgement (`0x42`), after the acknowledged ID `0x78`. The values are `0` for off, `1` for noise cancelling, `2` for ambient sound, and `3` for adaptive.

For Buds4 Pro, the engine offers off, noise cancelling, ambient sound, and adaptive at write level `verified`. Mode changes send `0x78` with the same values and confirm on an attributable `0x42` acknowledgement, `0x77` mode notification, or matching `0x61` transition.

For the read-only models in [`src/model.rs`](src/model.rs), the engine reports the active noise mode and the modes the model is known to have, each with write level `none` and no restriction. Any recognized mode that the earbuds report and that is missing from the model's list joins it.

## Battery and charging

The short status (`0x60`) carries the levels of the left earbud, the right earbud, and the case in payload bytes 1, 2, and 6. The extended status (`0x61`) carries them in payload bytes 2, 3, and 7. A level of 0 means the component is absent, with one exception: the extended status can report a case level of 0 while short status reports carry a non-zero level, so a 0 case level in `0x61` keeps the case level the engine already holds.

Byte 7 of the short status (`0x60`) holds the charging flags: `0x10` for the left earbud, `0x04` for the right earbud, and `0x01` for the case. The engine also accepts a 7-byte short status that ends before byte 7. Such a report carries no charging flags: the case keeps its last known charging state, and the earbuds follow the rule for reports without charging flags below.

For Buds4 Pro, byte 43 of the extended status (`0x61`) holds the same earbud flags (`0x10` and `0x04`). In either report, a flag can briefly trail the placement byte when an earbud goes into or out of the case, so its charging state can be wrong until the next reports. The extended status can set the case flag (`0x01`) too, but the engine does not take a clear flag there as a sign that the case is not charging, so the case's charging state comes from the short status alone. Case charging stays unknown until a short status with flags arrives and follows the latest short status afterwards. For the other models, byte 43 is not read and charging state comes only from the short status.

A report without charging flags keeps the charging state of an earbud whose placement is unchanged; the state of an earbud that has moved becomes unknown until the next report with flags. The mode notification (`0x77`) carries no battery fields, but a move it reports clears the charging state of that earbud in the same way.

## Placement and restrictions

Each status report and mode notification carries one placement byte with the left earbud in the high nibble and the right earbud in the low nibble. The values are `1` for worn, `2` for out of the ear (`removed`), and `3` for in the case (`in_case`). The byte is payload byte 5 of the short status (`0x60`), byte 6 of the extended status (`0x61`), and byte 1 of the mode notification (`0x77`). The engine publishes a placement reading for each earbud whose value is one of these three.

For Buds4 Pro, the earbuds turn down mode changes depending on placement, and the engine reports the affected options as restricted:

| Placement | Accepted modes | Restriction on the others |
| --- | --- | --- |
| Both earbuds worn | All four | None |
| One earbud worn, single earbud setting off | Off and ambient sound | `needs_both_worn` |
| One earbud worn, single earbud setting on | All four | None |
| No earbud worn | Off | `needs_worn` |

The single earbud setting is the earbuds' option to use noise controls with one earbud. On Buds4 Pro it is payload byte 28 of the extended status (`0x61`) and byte 3 of the mode notification (`0x77`), `0` for off and `1` for on. Until a report states this setting, a single worn earbud carries no restriction. Whenever either earbud's placement value is not 1, 2, or 3, the engine reports no restriction. For the other models, the engine neither reads this setting nor reports restrictions.

When no earbud is worn, the earbuds switch to off on their own. A request the earbuds turn down is answered with a `0x42` acknowledgement that quotes the mode in effect where it would otherwise quote the requested mode, so the request settles as `different`.

## Tests and fixtures

- [fixtures/buds4-pro-discovery.toml](fixtures/buds4-pro-discovery.toml) holds the service UUID and Device ID fields used for profile selection.
- [fixtures/buds4-pro-status.txt](fixtures/buds4-pro-status.txt) holds a reconstructed 18-byte extended status report (`0x61`) for Buds4 Pro with the status revision, battery fields, noise mode, and both earbud model identifiers.

The [Buds4 Pro tests](tests/buds4_pro.rs) check the readings from the status fixture and two mode changes confirmed by recorded mode notifications (`0x77`). Synthetic protocol tests cover short status reports, charging state, mode notifications, model identification, placement restrictions, and the read-only models.

Run the protocol tests with `cargo test --locked -p bluebabel-galaxy-buds`. Run the built-in registry and replay tests with `cargo test --locked -p bluebabel-app --bin bluebabel-app galaxy`.
