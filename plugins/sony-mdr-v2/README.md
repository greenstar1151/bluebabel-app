# Sony MDR V2

This plugin reads model name, firmware version, battery levels, and noise control state from devices that speak the Sony MDR V2 protocol over RFCOMM, and changes noise modes on verified models. Headsets of the earlier protocol generation (for example WH-1000XM4) advertise a different service UUID and are not matched.

## Supported models

| Model or profile | Support level | What is read | Mode changes |
| --- | --- | --- | --- |
| WH-1000XM6 (`wh-1000xm6`, verified with firmware `3.1.5`) | Full control | Model name, firmware, battery, wear state, noise mode, placement restrictions | Verified (off, noise cancelling, ambient sound via report type `0x19`) |
| WH-CH520 (`wh-ch520`) | Read only | Model name, firmware, battery (noise control reported as `unsupported`) | None |
| Other Sony MDR V2 devices (`family-usb-id`, `family-bluetooth-id`) | Read only | Model name, firmware, battery, noise mode | None |

Support for the read-only profiles follows publicly known protocol layouts and has not been verified on those devices, so readings may be incomplete or wrong. To raise a model to full control, contribute device evidence as described in [Contributing device evidence](../../CONTRIBUTING.md#contributing-device-evidence).

## Host integration and profiles

Register `bluebabel_sony_mdr_v2::MANIFEST` and `create_engine` together. The host opens the advertised RFCOMM service (`956c7b26-d49a-4ba8-b03f-b17d393cb6e2`) on a paired device, creates a fresh engine for the matched model ID, and drives it through [the 0.2 session interface](../../spec/0.2/session.md).

The [manifest](plugin.toml) defines four profiles on that service:

- `wh-1000xm6`: Sony's USB vendor ID (`0x054c`) and the WH-1000XM6 product ID (`0x0f8a`).
- `wh-ch520`: Sony's USB vendor ID (`0x054c`) and the WH-CH520 product ID (`0x0ead`).
- `family-usb-id`: Sony's vendor ID (`0x054c`) with source `usb` and any product ID.
- `family-bluetooth-id`: the same vendor number (`0x054c`) with source `bluetooth` and any product ID, for models that are reported to publish Sony's USB vendor number under the Bluetooth authority.

Under the selection rules, an exact profile (service, vendor, and product) takes precedence over a family profile (service and vendor). Because the vendor ID and service do not establish that a device is a headset, speakers from the same vendor that offer the service match a family profile as well and report a single battery.

## Handshake and feature discovery

For every profile, the handshake requests protocol support, firmware, model name, and the table 1 function list. After the handshake, the engine reads the battery and the noise mode only through functions in that list, because headsets are reported to answer queries for unlisted functions with a state that is not theirs.

For `wh-1000xm6`, the handshake also sends `02 00`, whose reply carries the headset's Bluetooth address, and `04 03`, and it requests the table 2 function list if the headset reports a second table. After the handshake, the engine also requests the wear state and, if table 1 lists function `12`, the codec (`12 02`). It does not decode the codec reply. Wear state reporting, placement restrictions, and mode changes are enabled for this profile alone.

WH-CH520 has its own profile because it is reported to answer a noise query with a plausible state although it has no noise control. Under `wh-ch520`, the engine skips noise queries and reports noise control as `unsupported`.

## Battery

The engine reads up to three battery reports, each selected by the listed function in table 1, and merges them into one battery section: one for the headset, one for both earbuds, and one for the case. An earbud at level 0 is treated as not connected and gives no reading unless it is charging; the case is treated the same way. A headset at level 0 is still reported. If no battery function is listed, battery availability is reported as `unsupported`.

## Noise control

The engine decodes report types `0x19`, `0x17`, and `0x15` (off, noise cancelling, and ambient sound) and `0x22` (off and ambient sound only). If a headset lists several of these, the engine uses the first in the order above. If it lists only noise functions with other report types, the engine reports noise control as `available` with an unknown mode. If no noise function is listed, noise control is reported as `unsupported`.

Mode changes are enabled only under `wh-1000xm6` and only through report type `0x19`. The outgoing command preserves the other noise settings from the last settled report, and the engine confirms the result by reading the mode back from the headset. A WH-1000XM6 that does not list the function for `0x19` is read-only as well. For all other profiles, every reported noise option has write level `none` and no restriction.

A noise report is unsettled if its status byte is `0` (a transition) or if the engine does not recognize its length or values. An unsettled report gives no usable base for a write. The engine keeps the last settled mode on display with write level `none` and reads the listed noise type again 250 ms after each unsettled report or reply until a settled report arrives, at most 20 times; after that, the mode is unknown. While the engine verifies a mode change, it repeats the read at the same interval until the request expires.

On read-only profiles, if a headset acknowledges a noise query and sends no report within 5 seconds, the engine treats the mode as unknown and asks again after 250 ms, up to 20 times. A settled report or any noise notification restarts the count.

## Placement and restrictions

These behaviors apply to the `wh-1000xm6` profile.

The engine asks for the wear state with `f2 00` on table 2, and the headset answers `f3 00 <state>`: `0` for worn and `4` for not worn. The engine publishes one placement reading for the headset, `worn` or `removed`. For any other value it publishes no reading and no restriction. The headset does not list the wear-state function (`f0`) on table 2; the `f2` in `f2 00` is a command byte, unrelated to function ID `f2` in table 2's function list. The engine therefore sends the query when table 1 lists playback control by wearing (`f1`) and the headset has a second table.

The headset does not push the wear state. When it is put on or taken off it pushes `f5 10` on table 1, which states whether head gesture training is available. The engine uses that push only as a trigger to read the wear state again: once immediately and once more after 1 second. It makes the same pair of reads when the session becomes ready or when an unsettled noise notification arrives.

When not worn, the headset acknowledges a change to noise cancelling or ambient sound, pushes a notification with the requested mode, and then reads back as off; the request settles as `different`. While the wear state is not worn, the engine reports `needs_worn` on noise cancelling and ambient sound, while off stays available.

With noise cancelling or ambient sound as the mode to enter or leave, putting the headset on or taking it off also pushes one unsettled noise report whose status byte is `0` (`69 19 00 ...`), with no settled report following. With off as the last mode, only the `f5 10` push arrives. Because the headset sends no settled report after the transition, the engine re-reads the settings using the 250 ms retry rule above until a settled report arrives. When put on again, the headset returns to the mode it had before it was taken off.

## Tests and fixtures

- [fixtures/wh-1000xm6-discovery.toml](fixtures/wh-1000xm6-discovery.toml) holds the service UUID and PnP ID used for profile selection.
- [fixtures/wh-1000xm6-session.txt](fixtures/wh-1000xm6-session.txt) holds device-to-host frames from a WH-1000XM6 session without mode changes, including replies to both wear-state reads on readiness, with the headset's Bluetooth address replaced by a placeholder and the frame checksum recomputed.

The [replay tests](tests/xm6.rs) check the reported values and outgoing frames for that session, two recorded mode changes whose readback reports off and which settle as `different`, and synthetic exchanges for matching readbacks, timeouts, and disconnects. Synthetic engine tests in [tests.rs](src/engine/tests.rs) and [family.rs](src/engine/tests/family.rs) cover acknowledgement retries, handshake failures, unsettled transitions, wear-state changes and restrictions, the other manifest profiles, and the supported battery and noise report types.

Run the plugin tests from the repository root with `cargo test -p bluebabel-sony-mdr-v2 --locked`.
