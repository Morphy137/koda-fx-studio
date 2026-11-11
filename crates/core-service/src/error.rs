//! The single error type of the application service, serialised with a stable code for the UI.

use fs_audio_engine::EngineError;
use fs_dsp::chain::ChainError;
use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use thiserror::Error;

/// Code used when an engine error has no dedicated code (new variants, Windows failures).
const CODE_ENGINE_FAILED: &str = "audio.engine_failed";

/// Everything the audio service can fail with.
#[derive(Debug, Error)]
pub enum ServiceError {
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error("processor chain error: {0}")]
    Chain(#[from] ChainError),
    #[error("unknown parameter `{0}`")]
    UnknownParam(String),
    #[error("invalid value for parameter `{id}`: {reason}")]
    InvalidParamValue { id: String, reason: &'static str },
    #[error("unknown preset `{0}`")]
    UnknownPreset(String),
    #[error("the audio engine is not running")]
    NotRunning,
    #[error("the noise gate is switched off")]
    GateDisabled,
}

impl ServiceError {
    /// Stable machine-readable code; the UI localises messages by this value.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Engine(error) => engine_error_code(error),
            Self::Chain(_) => "audio.chain_failed",
            Self::UnknownParam(_) => "audio.unknown_param",
            Self::InvalidParamValue { .. } => "audio.invalid_param_value",
            Self::UnknownPreset(_) => "audio.unknown_preset",
            Self::NotRunning => "audio.not_running",
            Self::GateDisabled => "audio.gate_disabled",
        }
    }
}

fn engine_error_code(error: &EngineError) -> &'static str {
    match error {
        EngineError::InvalidConfig(_) => "audio.invalid_config",
        EngineError::NoCaptureDevice => "audio.no_capture_device",
        EngineError::NoCableDevice => "audio.no_cable_device",
        EngineError::NoMonitorDevice => "audio.no_monitor_device",
        EngineError::DeviceNotFound(_) => "audio.device_not_found",
        EngineError::MonitorIsCable => "audio.monitor_is_cable",
        EngineError::NoExclusiveFormat { .. } => "audio.no_exclusive_format",
        EngineError::SetupTimeout { .. } => "audio.setup_timeout",
        _ => CODE_ENGINE_FAILED,
    }
}

impl Serialize for ServiceError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("ServiceError", 2)?;
        state.serialize_field("code", self.code())?;
        state.serialize_field("message", &self.to_string())?;
        state.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialises_as_code_and_message() {
        let error = ServiceError::from(EngineError::NoCableDevice);
        let value = serde_json::to_value(&error).unwrap();
        assert_eq!(value["code"], "audio.no_cable_device");
        assert!(!value["message"].as_str().unwrap().is_empty());
    }

    #[test]
    fn unmapped_engine_errors_use_the_generic_code() {
        let error = ServiceError::from(EngineError::ThreadEnded {
            role: fs_audio_engine::StreamRole::Cable,
        });
        assert_eq!(error.code(), CODE_ENGINE_FAILED);
    }

    #[test]
    fn chain_errors_have_their_own_code() {
        let error = ServiceError::from(ChainError::QueueFull);
        assert_eq!(error.code(), "audio.chain_failed");
    }

    #[test]
    fn parameter_and_preset_errors_have_stable_codes() {
        let cases = [
            (
                ServiceError::UnknownParam("a.b".to_owned()),
                "audio.unknown_param",
            ),
            (
                ServiceError::InvalidParamValue {
                    id: "a.b".to_owned(),
                    reason: "wrong type",
                },
                "audio.invalid_param_value",
            ),
            (
                ServiceError::UnknownPreset("x".to_owned()),
                "audio.unknown_preset",
            ),
            (ServiceError::NotRunning, "audio.not_running"),
            (ServiceError::GateDisabled, "audio.gate_disabled"),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code);
            assert!(!error.to_string().is_empty());
        }
    }
}
