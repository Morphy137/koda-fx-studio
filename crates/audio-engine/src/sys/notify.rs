//! Device change notifications through `IMMNotificationClient`.
//!
//! The callbacks run on a system thread owned by Windows. They must stay trivial: they only call
//! the wake-up closure (which sends on a channel) and never call back into the enumerator or
//! block.

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, eConsole,
};
use windows::core::{PCWSTR, implement};

use crate::error::{Result, Step};

/// What the callbacks do when something relevant changed.
pub type WakeCallback = Box<dyn Fn() + Send + Sync>;

#[implement(IMMNotificationClient)]
struct DeviceNotifier {
    wake: WakeCallback,
}

impl IMMNotificationClient_Impl for DeviceNotifier_Impl {
    fn OnDeviceStateChanged(
        &self,
        _device_id: &PCWSTR,
        _new_state: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        (self.wake)();
        Ok(())
    }

    fn OnDeviceAdded(&self, _device_id: &PCWSTR) -> windows::core::Result<()> {
        (self.wake)();
        Ok(())
    }

    fn OnDeviceRemoved(&self, _device_id: &PCWSTR) -> windows::core::Result<()> {
        (self.wake)();
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        _flow: EDataFlow,
        role: ERole,
        _default_device_id: &PCWSTR,
    ) -> windows::core::Result<()> {
        // Windows reports each default change once per role; the engine only follows `eConsole`.
        if role == eConsole {
            (self.wake)();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _device_id: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        // Property changes (volume, names, ...) are frequent and irrelevant to device selection.
        Ok(())
    }
}

/// A registered notification client; unregisters itself on drop.
///
/// Drop it before the enumerator's COM apartment is torn down.
pub struct DeviceNotifications {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl DeviceNotifications {
    /// Registers a client on `enumerator` that calls `wake` for every relevant change.
    pub fn register(enumerator: &IMMDeviceEnumerator, wake: WakeCallback) -> Result<Self> {
        let client: IMMNotificationClient = DeviceNotifier { wake }.into();
        // SAFETY: `client` is a live COM object; the enumerator takes its own reference and the
        // registration is undone in `Drop` with the same pointer.
        unsafe { enumerator.RegisterEndpointNotificationCallback(&client) }
            .step("IMMDeviceEnumerator::RegisterEndpointNotificationCallback")?;
        Ok(Self {
            enumerator: enumerator.clone(),
            client,
        })
    }
}

impl Drop for DeviceNotifications {
    fn drop(&mut self) {
        // SAFETY: unregisters the client registered in `register`; a failure leaves nothing to
        // clean up on our side.
        let _ = unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.client)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::{ComGuard, create_enumerator};

    #[test]
    fn a_client_can_be_registered_and_unregistered() {
        let _com = ComGuard::init_mta().unwrap();
        let enumerator = create_enumerator().unwrap();
        let registration = DeviceNotifications::register(&enumerator, Box::new(|| {})).unwrap();
        drop(registration);
    }
}
