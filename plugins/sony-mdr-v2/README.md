# Sony MDR V2

The WH-1000XM6 profile reports the headset's model name, firmware version, and battery level. It reads the active noise mode and can switch between off, noise cancelling, and ambient sound. The driver preserves the other noise settings in the outgoing command and confirms the result by reading the mode back from the headset.

## Host integration

Register `bluebabel_sony_mdr_v2::MANIFEST` and `create_engine` together. The [manifest](plugin.toml) matches the MDR V2 service and the model's USB vendor and product IDs. The host opens the advertised RFCOMM service on a paired device, creates a fresh engine for the matched model ID, and drives it through [the 0.1 session interface](../../spec/0.1/session.md).

## Device evidence

The [macOS recording](fixtures/wh-1000xm6-session.txt) contains 21 device-to-host frames from a WH-1000XM6 running firmware 3.1.5, with its Bluetooth address redacted. The [discovery fixture](fixtures/wh-1000xm6-discovery.toml) supplies the service UUID and PnP ID for replay. The [replay tests](tests/xm6.rs) check the reported values and the outgoing bytes expected at each step.

Two recorded mode changes produced a notification for the requested mode followed by a readback reporting off. The ambient exchange used a later manual query. In the noise-cancelling exchange, the driver sent its verification query as soon as the headset acknowledged the write. Both regressions check that the driver publishes the readback and completes the request as `different`. Synthetic exchanges also cover matching readbacks, timeouts, and disconnects.

Run the driver tests from the repository root with `cargo test -p bluebabel-sony-mdr-v2 --locked`.
