//! COM lifetime, wait events and MMCSS registration.

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, RPC_E_CHANGED_MODE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, w};

use crate::error::{Result, Step};

const MMCSS_TASK_NAME: PCWSTR = w!("Pro Audio");

/// Keeps COM initialised on the current thread until dropped.
///
/// If the thread already initialised COM in another apartment mode (for example the UI thread of
/// a desktop app), COM stays usable and this guard does not uninitialise it.
pub struct ComGuard {
    owns_initialisation: bool,
}

impl ComGuard {
    /// Initialises COM in the multithreaded apartment.
    pub fn init_mta() -> Result<Self> {
        // SAFETY: plain FFI call; the matching CoUninitialize runs in Drop on the same thread
        // when this call succeeded.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self {
                owns_initialisation: false,
            });
        }
        result.ok().step("CoInitializeEx")?;
        Ok(Self {
            owns_initialisation: true,
        })
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.owns_initialisation {
            // SAFETY: balances the successful CoInitializeEx performed in `init_mta`.
            unsafe { CoUninitialize() };
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitOutcome {
    Signaled,
    TimedOut,
    Failed,
}

/// Auto-reset Win32 event used as the WASAPI buffer-ready notification.
pub struct EventHandle(HANDLE);

impl EventHandle {
    pub fn create() -> Result<Self> {
        // SAFETY: no security attributes and no name are passed; the handle is owned by `Self`.
        let handle =
            unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.step("CreateEventW")?;
        Ok(Self(handle))
    }

    pub fn handle(&self) -> HANDLE {
        self.0
    }

    pub fn wait(&self, timeout_ms: u32) -> WaitOutcome {
        // SAFETY: `self.0` is a valid event handle for the whole lifetime of `self`.
        let result = unsafe { WaitForSingleObject(self.0, timeout_ms) };
        match result {
            WAIT_OBJECT_0 => WaitOutcome::Signaled,
            WAIT_TIMEOUT => WaitOutcome::TimedOut,
            _ => WaitOutcome::Failed,
        }
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was created by `create` and is closed exactly once here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Registration of the current thread with MMCSS as "Pro Audio", reverted on drop.
pub struct MmcssRegistration(HANDLE);

impl MmcssRegistration {
    pub fn register_pro_audio() -> Result<Self> {
        let mut task_index = 0u32;
        // SAFETY: the task name is a static NUL-terminated string and `task_index` outlives the call.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(MMCSS_TASK_NAME, &mut task_index) }
            .step("AvSetMmThreadCharacteristicsW(\"Pro Audio\")")?;
        Ok(Self(handle))
    }
}

impl Drop for MmcssRegistration {
    fn drop(&mut self) {
        // SAFETY: the handle comes from AvSetMmThreadCharacteristicsW and is reverted once.
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_times_out_when_not_signaled() {
        let event = EventHandle::create().unwrap();
        assert_eq!(event.wait(1), WaitOutcome::TimedOut);
    }

    #[test]
    fn com_guard_can_be_created_twice_on_one_thread() {
        let first = ComGuard::init_mta().unwrap();
        let second = ComGuard::init_mta().unwrap();
        drop(second);
        drop(first);
    }
}
