# Sony MDR V2

This plugin reads model name, firmware version, battery levels, and the active noise mode from devices that speak the Sony MDR V2 protocol over RFCOMM. For WH-1000XM6 it also reports wear state and switches between off, noise cancelling, and ambient sound, preserving the other noise settings in the outgoing command and confirming the result by reading the mode back from the headset. Headsets of the earlier protocol generation (for example WH-1000XM4) advertise a different service UUID and are not matched.

## Host integration

Register `bluebabel_sony_mdr_v2::MANIFEST` and `create_engine` together. The [manifest](plugin.toml) defines four profiles on the MDR V2 service:

- `wh-1000xm6`: Sony's USB vendor ID (`0x054c`) and the WH-1000XM6 product ID (`0x0f8a`).
- `wh-ch520`: Sony's USB vendor ID (`0x054c`) and the WH-CH520 product ID (`0x0ead`).
- `family-usb-id`: Sony's vendor ID (`0x054c`) with source `usb` and any product ID.
- `family-bluetooth-id`: the same vendor number (`0x054c`) published with source `bluetooth`, which at least one model uses.

Under the selection rules, an exact profile (service, vendor, and product) takes precedence over a family profile (service and vendor). The vendor ID and service do not establish that a device is a headset; speakers from the same vendor that offer the service match the family profile as well and report a single battery. The host opens the advertised RFCOMM service on a paired device, creates a fresh engine for the matched model ID, and drives it through [the 0.2 session interface](../../spec/0.2/session.md).

## Models and capabilities

WH-1000XM6 is the only model with recorded sessions. It alone receives mode changes, wear state reporting, placement restrictions, and the wider set of handshake queries (including the second function table and the codec query).

The engine changes modes only through report type `0x19`. A WH-1000XM6 that does not list the function for it is read-only as well.

For every other model, the engine reads model name, firmware version, battery, and noise mode, and changes nothing (every reported noise option has write level `none` and no restriction). During the handshake it requests only firmware, model name, and the table 1 function list; it does not query the second table, the codec, or the wear state. After the handshake it asks only for functions listed in the table 1 function list, because headsets have been reported to answer queries for unlisted functions with a state that is not theirs.

The engine reads up to three battery reports, each selected by the listed function, and merges them into one battery section: one for the headset, one for both earbuds, and one for the case. An earbud at level 0 is treated as not connected and gives no reading unless it is charging; the case is treated the same way. If no battery function is listed, battery availability is reported as `unsupported`.

For noise control, the engine decodes report types `0x19`, `0x17`, and `0x15` (off, noise cancelling, and ambient sound) and `0x22` (off and ambient sound only). A headset that lists a noise function with another report type is reported as having noise control whose mode is not known. If no noise function is listed, noise control is reported as `unsupported`. After a transition report, the engine reads the listed noise type again in the same way as for WH-1000XM6. If a headset acknowledges a noise query and sends no report within 5 seconds, the engine treats the mode as unknown and asks again, up to 20 times until the next notification.

WH-CH520 has its own profile because it is reported to answer a noise query with a plausible state although it has no noise control. Under `wh-ch520`, the engine skips noise queries and reports noise control as `unsupported`.

The layouts for models other than WH-1000XM6, the Bluetooth vendor-ID source, and the WH-CH520 behavior are known from public implementations, not observed on a device. The plugin has no recorded session with these models.

## Placement and restrictions

These behaviors apply to the `wh-1000xm6` profile.

The engine asks for the wear state with `f2 00` on table 2, and the headset answers `f3 00 <state>`: `0` for worn and `4` for not worn. The engine publishes one placement reading for the headset, `worn` or `removed`. For any other value it publishes no reading and no restriction. The headset does not list the wear-state function (`f0`) on table 2; the `f2` in `f2 00` is a command byte, unrelated to function ID `f2` in table 2's function list. The engine therefore sends the query when table 1 lists playback control by wearing (`f1`) and the headset has a second table.

The headset does not push the wear state. When it is put on or taken off it pushes `f5 10` on table 1, which states whether head gesture training is available. The engine uses that push only as a sign to read the wear state again. It reads once immediately and once more after one second, and makes the same pair of reads when the session becomes ready or when an unsettled noise notification arrives.

When not worn, the headset acknowledges a change to noise cancelling or ambient sound and pushes a notification with the requested mode, then reads back as off within 0.2 seconds. The request settles as `different`. While the wear state is not worn, the engine reports `needs_worn` on noise cancelling and ambient sound. Off stays available.

With noise cancelling or ambient sound as the mode to enter or leave, putting the headset on or taking it off also pushes one noise report whose status byte is `0` (`69 19 00 ...`), with no settled report following. With off as the last mode, only the `f5 10` push arrives. That unsettled report gives no usable base for a write: the engine keeps the last mode on display with write level `none` and sends a settings read 250 ms after each unsettled report or reply until a settled reply arrives, at most 20 times; after that, the mode is unknown. When put on again, the headset returns to the mode it had before it was taken off.

These behaviors were measured on one WH-1000XM6 running firmware 3.1.5 on Windows. In six recorded wear changes, the first wear reply already held the new state. After an unsettled noise push, no settled report arrived in 39 seconds of waiting, and in the recorded changes the first read sent 250 ms after the push was already settled.

## Device evidence

The [Windows recording](fixtures/wh-1000xm6-session.txt) contains 24 device-to-host frames from a worn WH-1000XM6 running firmware 3.1.5, at 79% battery with noise control off and its Bluetooth address redacted. It includes the replies to both wear reads made when the session becomes ready. The [discovery fixture](fixtures/wh-1000xm6-discovery.toml) supplies the service UUID and PnP ID for replay. The [replay tests](tests/xm6.rs) check the reported values and the outgoing bytes expected at each step.

Two mode changes recorded on macOS and embedded in the replay tests produced a notification for the requested mode followed by a readback reporting off. The ambient exchange used a later manual query; in the noise-cancelling exchange, the driver sent its verification query as soon as the headset acknowledged the write. Their wear state was not recorded, though the outcome is the same as that of a headset that is not worn. Both tests check that the driver publishes the readback and completes the request as `different`. Synthetic exchanges also cover matching readbacks, timeouts, and disconnects. The wear changes come from separate recordings not included in the repository; the [engine tests](src/engine/tests.rs) rebuild one of them, putting the headset on with noise cancelling as the last mode, from its payloads.

The tests in [family.rs](src/engine/tests/family.rs) cover the other profiles, battery report types, and noise report types using synthetic exchanges built from layouts known from public implementations; there is no recorded session with those models.

Run the driver tests from the repository root with `cargo test -p bluebabel-sony-mdr-v2 --locked`.
