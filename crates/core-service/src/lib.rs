//! Orchestration, presets, settings and the API consumed by the UI.

pub mod app_profiles;
pub mod app_routing;
mod autosave;
mod behavior;
mod chain;
mod chain_order;
mod characters;
pub mod communications;
pub mod diagnostics;
mod echo_reference;
mod error;
pub mod first_run;
mod impulse_response;
mod last_session;
mod listen;
pub mod locale;
mod loudness_tap;
mod meters;
pub mod mic_hardware;
pub mod mic_info;
mod modules;
mod mute_stage;
mod params;
mod presets;
pub mod recovery;
mod registry;
pub mod routing_service;
mod service;
mod settings;
mod shortcuts;
mod snapshot;
pub mod soundboard;
mod soundboard_audio;
pub mod storage;
pub mod stream_safe;
mod ui_prefs;
mod visual;
mod visual_tap;

use serde::Serialize;

pub use behavior::{BehaviorPatch, BehaviorSettings};
pub use chain::{ChainHandles, build_default_chain};
pub use chain_order::{ChainOrder, REORDERABLE_MODULES};
pub use characters::{CharacterEntry, list_characters};
pub use error::ServiceError;
pub use fs_audio_engine::PostChainConfig;
/// Package identity (MSIX / Microsoft Store build): startup task, data folders, launch kind.
pub use fs_system_setup::packaging;
pub use impulse_response::{
    IR_PARAM_ID, ImpulseResponseImporter, ImpulseResponseInfo, ImpulseResponseStatus, NO_IR_ID,
    PreparedImpulseResponse,
};
pub use last_session::{LastSession, WindowGeometry};
pub use meters::{ChainMeters, DenoiseMeter, GainReductionMeter, GateMeter, frames_to_ms};
pub use modules::{
    FX_COUNT, FX_MODULES, INPUT_GAIN_ID, INPUT_GAIN_PARAM_ID, MODULES, ModuleInfo, eq_param_id,
    is_fx_module, is_fx_param,
};
pub use mute_stage::{MUTE_RAMP_SECONDS, MuteHandle, MuteStage};
pub use params::{ParamDescriptor, ParamKind, ParamUnit, ParamValue, ParamValues};
pub use presets::{DEFAULT_PRESET_ID, PresetEntry, PresetKind, list_presets, preset_matches};
pub use recovery::RecoveryStatus;
pub use registry::ParamMap;
pub use service::{AudioService, TraySummary};
pub use settings::{
    AudioSettings, MAX_INPUT_GAIN_DB, MIN_INPUT_GAIN_DB, clamp_input_gain_db, clamp_monitor_gain_db,
};
pub use shortcuts::{
    DEFAULT_HOLD_FX_SHORTCUT, DEFAULT_NEXT_CHARACTER_SHORTCUT, DEFAULT_PREV_CHARACTER_SHORTCUT,
    DEFAULT_TOGGLE_FX_SHORTCUT, ShortcutBindings,
};
pub use snapshot::{AudioDevice, AudioEvent, AudioSnapshot};
pub use soundboard::{
    AddOutcome, CheckedSoundFile, LONG_SOUND_IDLE_RELEASE, MAX_LIBRARY_SOUNDS,
    MAX_SOUND_NAME_CHARS, MAX_SOUND_VOLUME, OVERVIEW_POINTS, PlaybackInfo, PlaybackMonitor,
    PlaybackState, RejectedSound, SOUND_COLOURS, SOUND_EXTENSIONS, SoundInfo, SoundMode,
    SoundShortcut, SoundState, SoundboardMix,
};
pub use storage::{PendingSave, StorageNotice};
pub use ui_prefs::{LOCALE_KEY, MAX_UI_PREFS_BYTES};
pub use visual::{VisualFrame, VisualLayout};
pub use visual_tap::{TapReader, VisualTap, tap_pair};

/// Static application metadata exposed to the UI.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AppInfo {
    pub version: &'static str,
}

impl AppInfo {
    pub fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_crate_version() {
        assert_eq!(AppInfo::current().version, env!("CARGO_PKG_VERSION"));
    }
}
