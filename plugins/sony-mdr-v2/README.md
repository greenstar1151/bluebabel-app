# Sony MDR V2

The WH-1000XM6 profile reports the headset's model name, firmware version, battery level, and whether the headset is worn. It reads the active noise mode and can switch between off, noise cancelling, and ambient sound. The driver preserves the other noise settings in the outgoing command and confirms the result by reading the mode back from the headset.

## Host integration

Register `bluebabel_sony_mdr_v2::MANIFEST` and `create_engine` together. The [manifest](plugin.toml) matches the MDR V2 service and the model's USB vendor and product IDs. The host opens the advertised RFCOMM service on a paired device, creates a fresh engine for the matched model ID, and drives it through [the 0.2 session interface](../../spec/0.2/session.md).

## Placement and restrictions

The engine asks for the wear state with `f2 00` on table 2, and the headset answers `f3 00 <state>`: `0` for worn and `4` for not worn. The engine publishes one placement reading for the headset, `worn` or `removed`. For any other value it publishes no reading and no restriction. The headset does not list the wear-state function (`f0`) on table 2; the `f2` in `f2 00` is a command byte, unrelated to function ID `f2` in table 2's function list. The engine therefore sends the query when table 1 lists playback control by wearing (`f1`) and the headset has a second table.

The headset does not push the wear state. When it is put on or taken off it pushes `f5 10` on table 1, which states whether head gesture training is available. The engine uses that push only as a sign to read the wear state again. It reads once immediately and once more after one second, and makes the same pair of reads when the session becomes ready or when an unsettled noise notification arrives.

When not worn, the headset acknowledges a change to noise cancelling or ambient sound and pushes a notification with the requested mode, then reads back as off within 0.2 seconds. The request settles as `different`. While the wear state is not worn, the engine reports `needs_worn` on noise cancelling and ambient sound. Off stays available.

With noise cancelling or ambient sound as the mode to enter or leave, putting the headset on or taking it off also pushes one noise report whose status byte is `0` (`69 19 00 ...`), with no settled report following. With off as the last mode, only the `f5 10` push arrives. That unsettled report gives no usable base for a write: the engine keeps the last mode on display with write level `none` and sends a settings read 250 ms after each unsettled report or reply until a settled reply arrives, at most 20 times; after that, the mode is unknown. When put on again, the headset returns to the mode it had before it was taken off.

These behaviors were measured on one WH-1000XM6 running firmware 3.1.5 on Windows. In six recorded wear changes, the first wear reply already held the new state. After an unsettled noise push, no settled report arrived in 39 seconds of waiting, and in the recorded changes the first read sent 250 ms after the push was already settled.

## Device evidence

The [Windows recording](fixtures/wh-1000xm6-session.txt) contains 24 device-to-host frames from a worn WH-1000XM6 running firmware 3.1.5, at 79% battery with noise control off and its Bluetooth address redacted. It includes the replies to both wear reads made when the session becomes ready. The [discovery fixture](fixtures/wh-1000xm6-discovery.toml) supplies the service UUID and PnP ID for replay. The [replay tests](tests/xm6.rs) check the reported values and the outgoing bytes expected at each step.

Two mode changes recorded on macOS and embedded in the replay tests produced a notification for the requested mode followed by a readback reporting off. The ambient exchange used a later manual query; in the noise-cancelling exchange, the driver sent its verification query as soon as the headset acknowledged the write. Their wear state was not recorded, though the outcome is the same as that of a headset that is not worn. Both tests check that the driver publishes the readback and completes the request as `different`. Synthetic exchanges also cover matching readbacks, timeouts, and disconnects. The wear changes come from separate recordings not included in the repository; the [engine tests](src/engine/tests.rs) rebuild one of them, putting the headset on with noise cancelling as the last mode, from its payloads.

Run the driver tests from the repository root with `cargo test -p bluebabel-sony-mdr-v2 --locked`.
