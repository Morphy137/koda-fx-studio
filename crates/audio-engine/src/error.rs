//! The single error type of the engine.

use thiserror::Error;

use crate::status::StreamRole;

/// E_FAIL: the generic failure code recorded when something failed without an HRESULT of its
/// own (a thread that ended unexpectedly, a wait or an activation that never completed).
pub const E_FAIL_BITS: u32 = 0x8000_4005;

/// Everything that can go wrong while configuring, starting or listing devices.
#[derive(Debug, Error)]
pub enum EngineError {
    /// A Windows API call failed; carries the failed step and the raw HRESULT.
    #[error("{step} failed: {message} (HRESULT 0x{hresult:08X})")]
    Windows {
        step: String,
        hresult: u32,
        message: String,
    },
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
    #[error("no capture device is available")]
    NoCaptureDevice,
    #[error("no virtual cable render device (\"CABLE Input\") is available")]
    NoCableDevice,
    #[error("no render device is available for monitoring")]
    NoMonitorDevice,
    #[error("device not found: {0}")]
    DeviceNotFound(String),
    #[error("the monitor device must not be the cable device")]
    MonitorIsCable,
    #[error("the {role} device rejected every exclusive-mode format: {details}")]
    NoExclusiveFormat { role: StreamRole, details: String },
    #[error("the {role} thread did not finish its setup in time")]
    SetupTimeout { role: StreamRole },
    #[error("the {role} thread ended before reporting its setup result")]
    ThreadEnded { role: StreamRole },
    #[error("cannot start the {role} thread: {reason}")]
    ThreadSpawn { role: StreamRole, reason: String },
}

impl EngineError {
    /// Builds a [`EngineError::Windows`] from a COM error and the step that produced it.
    pub fn from_windows(step: &str, error: &windows::core::Error) -> Self {
        Self::Windows {
            step: step.to_owned(),
            hresult: hresult_bits(error),
            message: describe_hresult(hresult_bits(error)),
        }
    }

    /// The HRESULT behind this error, when it came from a Windows call.
    pub fn hresult(&self) -> Option<u32> {
        match self {
            Self::Windows { hresult, .. } => Some(*hresult),
            _ => None,
        }
    }

    /// Prefixes the failed step of a Windows error with a broader description.
    pub fn with_context(self, context: &str) -> Self {
        match self {
            Self::Windows {
                step,
                hresult,
                message,
            } => Self::Windows {
                step: format!("{context}: {step}"),
                hresult,
                message,
            },
            other => other,
        }
    }
}

/// HRESULT bits of a COM error as the conventional unsigned hexadecimal code.
pub fn hresult_bits(error: &windows::core::Error) -> u32 {
    // Reinterprets the signed HRESULT as its unsigned bit pattern.
    error.code().0 as u32
}

/// Names and explanations of the WASAPI error codes the engine meets, which have no Windows
/// system message.
const AUDCLNT_DESCRIPTIONS: [(u32, &str); 8] = [
    (0x8889_0001, "AUDCLNT_E_NOT_INITIALIZED"),
    (
        0x8889_0004,
        "AUDCLNT_E_DEVICE_INVALIDATED: the device was removed, disabled or taken over",
    ),
    (
        0x8889_0008,
        "AUDCLNT_E_UNSUPPORTED_FORMAT: the device does not accept this format",
    ),
    (
        0x8889_000A,
        "AUDCLNT_E_DEVICE_IN_USE: another client holds the device exclusively",
    ),
    (0x8889_000F, "AUDCLNT_E_ENDPOINT_CREATE_FAILED"),
    (
        0x8889_000E,
        "AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED: exclusive mode is disabled for the device",
    ),
    (0x8889_0019, "AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED"),
    (0x8889_0020, "AUDCLNT_E_INVALID_DEVICE_PERIOD"),
];

/// A readable description of an HRESULT: the WASAPI name or Windows' own message.
pub fn describe_hresult(hresult: u32) -> String {
    if let Some((_, text)) = AUDCLNT_DESCRIPTIONS
        .iter()
        .find(|(code, _)| *code == hresult)
    {
        return (*text).to_owned();
    }
    // Reinterprets the unsigned bit pattern as the signed HRESULT type.
    let error = windows::core::Error::from(windows::core::HRESULT(hresult as i32));
    let message = error.message().trim().to_owned();
    if message.is_empty() {
        format!("HRESULT 0x{hresult:08X}")
    } else {
        message
    }
}

pub type Result<T> = std::result::Result<T, EngineError>;

/// Attaches the failed step to a Windows result.
pub trait Step<T> {
    fn step(self, step: &str) -> Result<T>;
}

impl<T> Step<T> for windows::core::Result<T> {
    fn step(self, step: &str) -> Result<T> {
        self.map_err(|error| EngineError::from_windows(step, &error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_errors_carry_hresult_and_step() {
        let error = windows::core::Error::from(windows::core::HRESULT(0x8889000Au32 as i32));
        let engine_error = EngineError::from_windows("IAudioClient::Initialize", &error);
        assert_eq!(engine_error.hresult(), Some(0x8889_000A));
        let text = engine_error.to_string();
        assert!(text.contains("IAudioClient::Initialize"));
        assert!(text.contains("0x8889000A"));
    }

    #[test]
    fn context_prefixes_the_step() {
        let error = windows::core::Error::from(windows::core::HRESULT(0x8000_4005u32 as i32));
        let engine_error = EngineError::from_windows("GetBuffer", &error).with_context("cable");
        assert!(
            engine_error
                .to_string()
                .starts_with("cable: GetBuffer failed")
        );
    }

    #[test]
    fn non_windows_errors_have_no_hresult() {
        assert_eq!(EngineError::NoCaptureDevice.hresult(), None);
    }
}
