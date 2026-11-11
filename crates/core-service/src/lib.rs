//! Orchestration, presets, settings and the API consumed by the UI.

mod chain;
mod error;
mod loudness_tap;
mod meters;
mod modules;
mod params;
mod presets;
mod registry;
mod service;
mod settings;
mod snapshot;

use serde::Serialize;

pub use chain::{ChainHandles, build_default_chain};
pub use error::ServiceError;
pub use meters::{ChainMeters, DenoiseMeter, GainReductionMeter, GateMeter, frames_to_ms};
pub use modules::{INPUT_GAIN_ID, INPUT_GAIN_PARAM_ID, MODULES, ModuleInfo, eq_param_id};
pub use params::{ParamDescriptor, ParamKind, ParamUnit, ParamValue, ParamValues};
pub use presets::{DEFAULT_PRESET_ID, list_presets};
pub use registry::ParamMap;
pub use service::AudioService;
pub use settings::{
    AudioSettings, MAX_INPUT_GAIN_DB, MIN_INPUT_GAIN_DB, clamp_input_gain_db, clamp_monitor_gain_db,
};
pub use snapshot::{AudioDevice, AudioEvent, AudioSnapshot};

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
