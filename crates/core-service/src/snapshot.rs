//! Serialisable views of the audio service for the UI.

use fs_audio_engine::{DeviceInfo, EngineEvent, EngineStatus};
use serde::Serialize;

use crate::meters::ChainMeters;
use crate::recovery::RecoveryStatus;
use crate::settings::AudioSettings;

/// An audio endpoint, as listed to the UI.
pub type AudioDevice = DeviceInfo;

/// An event raised by the engine, forwarded as it is.
pub type AudioEvent = EngineEvent;

/// Everything the UI needs to draw the audio panel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AudioSnapshot {
    /// True while an engine exists, including after a stream failure (until `stop`).
    pub running: bool,
    /// Engine status; `None` when no engine exists.
    pub engine: Option<EngineStatus>,
    /// The device and monitor settings; the chain values are omitted (see `param_values`).
    pub settings: AudioSettings,
    /// Voice chain meters; `None` when no engine exists.
    pub meters: Option<ChainMeters>,
    /// The software mute (never persisted: the application always starts unmuted).
    pub muted: bool,
    /// Whether the session-only Stream Mode monitoring overlay is active.
    pub stream_mode_active: bool,
    /// The order of the seven reorderable modules, first to last.
    pub chain_order: Vec<String>,
    /// Whether the UI has the visualiser switched on (see `AudioService::set_visualizer_enabled`).
    pub visualizer: bool,
    /// Set while a dead engine waits to be rebuilt (then `running` is false).
    pub recovery: Option<RecoveryStatus>,
}
