//! RAII wrappers for COM initialisation, Win32 events, MMCSS registration and QPC time.
//!
//! Every `unsafe` block is minimal and justified by a `SAFETY` comment.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR, w};

use crate::error::{Context, ProbeError, Result};

const MMCSS_TASK_NAME: PCWSTR = w!("Pro Audio");
/// WASAPI and `GetBuffer` QPC positions use 100-nanosecond units.
pub const HUNDRED_NS_PER_SECOND: u64 = 10_000_000;

/// Keeps COM initialised (MTA) on the current thread until dropped.
pub struct ComGuard(());

impl ComGuard {
    pub fn init_mta() -> Result<Self> {
        // SAFETY: plain FFI call; the matching CoUninitialize runs in Drop on the same thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .context("CoInitializeEx")?;
        Ok(Self(()))
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: balances the successful CoInitializeEx performed in `init_mta`.
        unsafe { CoUninitialize() };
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
            unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.context("CreateEventW")?;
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
            .context("AvSetMmThreadCharacteristicsW(\"Pro Audio\")")?;
        Ok(Self(handle))
    }
}

impl Drop for MmcssRegistration {
    fn drop(&mut self) {
        // SAFETY: the handle comes from AvSetMmThreadCharacteristicsW and is reverted once.
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}

/// Converts a COM-allocated wide string to `String` and frees it with `CoTaskMemFree`.
pub fn take_co_task_string(raw: PWSTR) -> Result<String> {
    if raw.is_null() {
        return Ok(String::new());
    }
    // SAFETY: `raw` is a valid NUL-terminated UTF-16 string allocated by COM.
    let text = unsafe { raw.to_string() };
    // SAFETY: the caller transferred ownership of the COM allocation; it is freed exactly once.
    unsafe { CoTaskMemFree(Some(raw.0.cast::<c_void>().cast_const())) };
    text.map_err(|error| ProbeError::new(format!("string is not valid UTF-16: {error}")))
}

/// Reads QPC time in 100 ns units, the clock used by `GetBuffer`'s `pu64QPCPosition`.
#[derive(Debug, Clone, Copy)]
pub struct QpcClock {
    ticks_per_second: u64,
}

impl QpcClock {
    pub fn new() -> Result<Self> {
        let mut frequency = 0i64;
        // SAFETY: `frequency` is a valid out-pointer for the duration of the call.
        unsafe { QueryPerformanceFrequency(&mut frequency) }
            .context("QueryPerformanceFrequency")?;
        let ticks_per_second = u64::try_from(frequency)
            .ok()
            .filter(|&ticks| ticks > 0)
            .ok_or_else(|| ProbeError::new("QueryPerformanceFrequency returned 0"))?;
        Ok(Self { ticks_per_second })
    }

    /// Current time in 100 ns units, or `None` if QPC fails (never on Windows XP and later).
    /// Real-time safe: no allocation, no blocking.
    pub fn now_hns(self) -> Option<u64> {
        let mut counter = 0i64;
        // SAFETY: `counter` is a valid out-pointer for the duration of the call.
        unsafe { QueryPerformanceCounter(&mut counter) }.ok()?;
        let counter = u128::try_from(counter).ok()?;
        let hns = counter * u128::from(HUNDRED_NS_PER_SECOND) / u128::from(self.ticks_per_second);
        u64::try_from(hns).ok()
    }
}
