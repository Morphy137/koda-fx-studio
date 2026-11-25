//! The single error type of the application service, serialised with a stable code for the UI.

use fs_audio_engine::EngineError;
use fs_dsp::chain::ChainError;
use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use thiserror::Error;

/// Code used when an engine error has no dedicated code (new variants, Windows failures).
const CODE_ENGINE_FAILED: &str = "audio.engine_failed";

pub(crate) const CODE_SOUND_NOT_FOUND: &str = "audio.sound_not_found";
pub(crate) const CODE_SOUND_NOT_READY: &str = "audio.sound_not_ready";
pub(crate) const CODE_SOUND_LIMIT_REACHED: &str = "audio.sound_limit_reached";
pub(crate) const CODE_SOUND_MEMORY_BUDGET: &str = "audio.sound_memory_budget";
pub(crate) const CODE_SOUND_FILE_MISSING: &str = "audio.sound_file_missing";
pub(crate) const CODE_SOUND_FILE_UNREADABLE: &str = "audio.sound_file_unreadable";
pub(crate) const CODE_SOUND_UNSUPPORTED_FORMAT: &str = "audio.sound_unsupported_format";
pub(crate) const CODE_SOUND_TOO_LONG: &str = "audio.sound_too_long";
pub(crate) const CODE_SOUND_FILE_TOO_LARGE: &str = "audio.sound_file_too_large";
pub(crate) const CODE_SOUND_EMPTY: &str = "audio.sound_empty";
pub(crate) const CODE_SOUND_LOAD_FAILED: &str = "audio.sound_load_failed";
pub(crate) const CODE_SOUND_BUSY: &str = "audio.sound_busy";

impl ServiceError {
    /// A settings or preset file operation that failed with `error`.
    pub(crate) fn io(action: &'static str, error: &std::io::Error) -> Self {
        Self::SettingsIo {
            action,
            reason: error.to_string(),
        }
    }

    /// A file operation that cannot run because the application has no data directory.
    pub(crate) fn storage_unavailable(action: &'static str) -> Self {
        Self::SettingsIo {
            action,
            reason: "the settings directory is unavailable".to_owned(),
        }
    }
}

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
    #[error("unknown character `{0}`")]
    UnknownCharacter(String),
    #[error("the audio engine is not running")]
    NotRunning,
    #[error("the noise gate is switched off")]
    GateDisabled,
    #[error("could not {action}: {reason}")]
    SettingsIo {
        action: &'static str,
        reason: String,
    },
    #[error("invalid chain order: {0}")]
    InvalidChainOrder(&'static str),
    #[error("not a valid preset file: {0}")]
    InvalidPresetFile(&'static str),
    #[error("unsupported preset file version {0}")]
    UnsupportedPresetVersion(u64),
    #[error("the preset file is larger than {limit} bytes")]
    PresetFileTooLarge { limit: u64 },
    #[error("the preset name is empty")]
    InvalidPresetName,
    #[error("a preset named `{0}` already exists")]
    PresetNameConflict(String),
    #[error("factory presets cannot be changed")]
    PresetReadOnly,
    #[error("the clean voice cannot be changed")]
    CharacterReadOnly,
    #[error("the UI preferences must be a JSON object of at most {limit} bytes")]
    InvalidUiPrefs { limit: usize },
    #[error("invalid shortcut binding: {0}")]
    InvalidShortcut(&'static str),
    #[error("the shortcut `{shortcut}` is already used by {owner}")]
    ShortcutConflict { shortcut: String, owner: String },
    #[error("sound `{0}` does not exist")]
    SoundNotFound(String),
    #[error("the sound is still loading or unavailable")]
    SoundNotReady,
    #[error("the library already holds the maximum of {limit} sounds")]
    SoundLimitReached { limit: usize },
    #[error("the loaded sounds would exceed the memory budget")]
    SoundMemoryBudget,
    #[error("the sound file was not found")]
    SoundFileMissing,
    #[error("the sound file could not be read")]
    SoundFileUnreadable,
    #[error("the sound file is not a supported audio format")]
    SoundUnsupportedFormat,
    #[error("the sound is longer than the allowed {seconds} seconds")]
    SoundTooLong { seconds: u32 },
    #[error("the sound file is larger than the allowed size")]
    SoundFileTooLarge,
    #[error("the sound file contains no audio")]
    SoundEmpty,
    #[error("the sound could not be loaded")]
    SoundLoadFailed,
    #[error("the sound player is busy, try again")]
    SoundBusy,
    #[error("invalid sound setting: {0}")]
    InvalidSoundSettings(&'static str),
    #[error("the order must list every sound of the library exactly once")]
    InvalidSoundOrder,
    #[error("impulse response `{0}` does not exist")]
    IrNotFound(String),
    #[error("the impulse response file was not found")]
    IrFileMissing,
    #[error("the impulse response file could not be read")]
    IrFileUnreadable,
    #[error("the impulse response file is not a supported audio format")]
    IrUnsupportedFormat,
    #[error("the impulse response file is larger than the allowed size")]
    IrFileTooLarge,
    #[error("the impulse response file contains no usable audio")]
    IrEmpty,
    #[error("per-app output routing is unavailable: {0}")]
    RouteUnsupported(String),
    #[error("this application's output cannot be changed")]
    RouteNotRoutable,
    #[error("output device `{0}` is not an active output")]
    RouteUnknownDevice(String),
    #[error("the application has no audio stream in Windows: {0}")]
    RouteProcessUnavailable(String),
    #[error(transparent)]
    Setup(#[from] fs_system_setup::SetupError),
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
            Self::UnknownCharacter(_) => "audio.unknown_character",
            Self::NotRunning => "audio.not_running",
            Self::GateDisabled => "audio.gate_disabled",
            Self::SettingsIo { .. } => "audio.settings_io",
            Self::InvalidChainOrder(_) => "audio.invalid_chain_order",
            Self::InvalidPresetFile(_) => "audio.invalid_preset_file",
            Self::UnsupportedPresetVersion(_) => "audio.unsupported_preset_version",
            Self::PresetFileTooLarge { .. } => "audio.preset_file_too_large",
            Self::InvalidPresetName => "audio.invalid_preset_name",
            Self::PresetNameConflict(_) => "audio.preset_name_conflict",
            Self::PresetReadOnly => "audio.preset_read_only",
            Self::CharacterReadOnly => "audio.character_read_only",
            Self::InvalidUiPrefs { .. } => "audio.invalid_ui_prefs",
            Self::InvalidShortcut(_) => "audio.invalid_shortcut",
            Self::ShortcutConflict { .. } => "audio.shortcut_conflict",
            Self::SoundNotFound(_) => CODE_SOUND_NOT_FOUND,
            Self::SoundNotReady => CODE_SOUND_NOT_READY,
            Self::SoundLimitReached { .. } => CODE_SOUND_LIMIT_REACHED,
            Self::SoundMemoryBudget => CODE_SOUND_MEMORY_BUDGET,
            Self::SoundFileMissing => CODE_SOUND_FILE_MISSING,
            Self::SoundFileUnreadable => CODE_SOUND_FILE_UNREADABLE,
            Self::SoundUnsupportedFormat => CODE_SOUND_UNSUPPORTED_FORMAT,
            Self::SoundTooLong { .. } => CODE_SOUND_TOO_LONG,
            Self::SoundFileTooLarge => CODE_SOUND_FILE_TOO_LARGE,
            Self::SoundEmpty => CODE_SOUND_EMPTY,
            Self::SoundLoadFailed => CODE_SOUND_LOAD_FAILED,
            Self::SoundBusy => CODE_SOUND_BUSY,
            Self::InvalidSoundSettings(_) => "audio.invalid_sound_settings",
            Self::InvalidSoundOrder => "audio.invalid_sound_order",
            Self::IrNotFound(_) => "audio.ir_not_found",
            Self::IrFileMissing => "audio.ir_file_missing",
            Self::IrFileUnreadable => "audio.ir_file_unreadable",
            Self::IrUnsupportedFormat => "audio.ir_unsupported_format",
            Self::IrFileTooLarge => "audio.ir_file_too_large",
            Self::IrEmpty => "audio.ir_empty",
            Self::RouteUnsupported(_) => "audio.route_unsupported",
            Self::RouteNotRoutable => "audio.route_not_routable",
            Self::RouteUnknownDevice(_) => "audio.route_unknown_device",
            Self::RouteProcessUnavailable(_) => "audio.route_process_unavailable",
            Self::Setup(error) => error.code(),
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
            (
                ServiceError::SettingsIo {
                    action: "save",
                    reason: "disk full".to_owned(),
                },
                "audio.settings_io",
            ),
            (
                ServiceError::InvalidChainOrder("duplicate"),
                "audio.invalid_chain_order",
            ),
            (
                ServiceError::InvalidPresetFile("bad"),
                "audio.invalid_preset_file",
            ),
            (
                ServiceError::UnsupportedPresetVersion(9),
                "audio.unsupported_preset_version",
            ),
            (
                ServiceError::PresetFileTooLarge { limit: 1 },
                "audio.preset_file_too_large",
            ),
            (ServiceError::InvalidPresetName, "audio.invalid_preset_name"),
            (
                ServiceError::PresetNameConflict("x".to_owned()),
                "audio.preset_name_conflict",
            ),
            (ServiceError::PresetReadOnly, "audio.preset_read_only"),
            (ServiceError::CharacterReadOnly, "audio.character_read_only"),
            (
                ServiceError::InvalidUiPrefs { limit: 1 },
                "audio.invalid_ui_prefs",
            ),
            (
                ServiceError::IrNotFound("big_hall".to_owned()),
                "audio.ir_not_found",
            ),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code);
            assert!(!error.to_string().is_empty());
        }
    }
}
