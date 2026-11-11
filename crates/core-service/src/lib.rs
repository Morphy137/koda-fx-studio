//! Orchestration, presets, settings and the API consumed by the UI.

mod chain;
mod error;
mod service;
mod settings;
mod snapshot;

use serde::Serialize;

pub use chain::{ChainHandles, INPUT_GAIN_ID, build_default_chain};
pub use error::ServiceError;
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
