//! The paired devices and the live session with one of them.
//!
//! This state belongs to the app, not to a window: a session stays open while no window
//! shows it, and every window that shows it reads the same state.

use std::time::{Duration, Instant};

use bluebabel_device_contract::WriteOutcome;
use bluebabel_macos_rfcomm::{
    BluetoothAuthorization, PairedDevice, bluetooth_authorization, paired_devices,
};
use gpui_kit::{Context, Task};

use crate::live::{Live, Phase, Trigger};
use crate::session::{RequestError, RequestOutcome};

/// How long a confirmed mode change stays marked before the mark clears.
const CONFIRMED_MARK: Duration = Duration::from_millis(1_600);

pub(crate) struct Devices {
    live: Live,
    authorization: BluetoothAuthorization,
    /// `None` until the user asks for the list. Listing can prompt for Bluetooth access.
    paired: Option<Result<Vec<PairedDevice>, String>>,
    wait_task: Option<Task<()>>,
    confirm_fade_task: Option<Task<()>>,
}

impl Devices {
    pub(crate) fn new(live: Live, authorization: BluetoothAuthorization) -> Self {
        Self {
            live,
            authorization,
            paired: None,
            wait_task: None,
            confirm_fade_task: None,
        }
    }

    pub(crate) fn live(&self) -> &Live {
        &self.live
    }

    pub(crate) fn is_authorization_blocked(&self) -> bool {
        is_blocked(self.authorization)
    }

    pub(crate) fn paired(&self) -> Option<&Result<Vec<PairedDevice>, String>> {
        self.paired.as_ref()
    }

    /// Reads the devices paired with this computer. It opens no connection.
    pub(crate) fn load_paired(&mut self, cx: &mut Context<Self>) {
        self.authorization = bluetooth_authorization();
        if is_blocked(self.authorization) {
            self.paired = None;
            self.schedule(cx);
            return;
        }
        let devices = paired_devices()
            .map(|mut devices| {
                devices.sort_by_cached_key(|device| {
                    (device.name.trim().to_lowercase(), device.address.clone())
                });
                devices
            })
            .map_err(|error| error.to_string());
        // Listing is what prompts for access, so the answer is read again afterwards.
        self.authorization = bluetooth_authorization();
        self.paired = (!is_blocked(self.authorization)).then_some(devices);
        self.schedule(cx);
    }

    pub(crate) fn connect(&mut self, device: &PairedDevice, cx: &mut Context<Self>) {
        self.live.connect(device);
        self.schedule(cx);
    }

    pub(crate) fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.live.disconnect();
        self.schedule(cx);
    }

    /// Stops a connection attempt and says whether there was one. An established
    /// session stays open.
    pub(crate) fn cancel_connecting(&mut self, cx: &mut Context<Self>) -> bool {
        let connecting = matches!(
            self.live.phase(),
            Phase::Discovering | Phase::Opening | Phase::Initializing
        );
        if connecting {
            self.disconnect(cx);
        }
        connecting
    }

    pub(crate) fn set_mode(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), RequestError> {
        let result = self.live.set_mode(id);
        self.schedule(cx);
        result
    }

    /// Waits for whatever the session needs next, and tells observers that it changed.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        self.sync_confirm_fade(cx);
        self.wait_task = self.live.next_wait().map(|wait| {
            cx.spawn(async move |devices, cx| {
                let activity = async {
                    let _ = wait.activity.recv().await;
                    Trigger::Activity
                };
                let trigger = if let Some(deadline) = wait.deadline {
                    let delay = deadline.saturating_duration_since(Instant::now());
                    if delay.is_zero() {
                        Trigger::Timer
                    } else {
                        let timer = cx.background_executor().timer(delay);
                        futures_lite::future::or(
                            async {
                                timer.await;
                                Trigger::Timer
                            },
                            activity,
                        )
                        .await
                    }
                } else {
                    activity.await
                };
                let _ = devices.update(cx, |devices, cx| {
                    if devices.live.drive(wait.ticket, trigger) {
                        devices.schedule(cx);
                    }
                });
            })
        });
        cx.notify();
    }

    fn sync_confirm_fade(&mut self, cx: &mut Context<Self>) {
        let confirmed = RequestOutcome::Engine(WriteOutcome::Confirmed);
        if self.live.mode_outcome() != Some(confirmed) {
            self.confirm_fade_task = None;
        } else if self.confirm_fade_task.is_none() {
            self.confirm_fade_task = Some(cx.spawn(async move |devices, cx| {
                cx.background_executor().timer(CONFIRMED_MARK).await;
                let _ = devices.update(cx, |devices, cx| {
                    devices.confirm_fade_task = None;
                    if devices.live.mode_outcome() == Some(confirmed) {
                        devices.live.clear_mode_outcome();
                        cx.notify();
                    }
                });
            }));
        }
    }

    #[cfg(test)]
    pub(crate) fn set_paired(&mut self, paired: Vec<PairedDevice>, cx: &mut Context<Self>) {
        self.paired = Some(Ok(paired));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_authorization(
        &mut self,
        authorization: BluetoothAuthorization,
        cx: &mut Context<Self>,
    ) {
        self.authorization = authorization;
        cx.notify();
    }
}

fn is_blocked(authorization: BluetoothAuthorization) -> bool {
    matches!(
        authorization,
        BluetoothAuthorization::Denied | BluetoothAuthorization::Restricted
    )
}
