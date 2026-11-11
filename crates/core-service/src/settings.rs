//! User-adjustable audio settings: a plain data struct, ready to be persisted.

use fs_audio_engine::{EngineConfig, MAX_MONITOR_GAIN_DB, MIN_MONITOR_GAIN_DB};
use fs_dsp::gain::GAIN_MAX_DB;
use serde::{Deserialize, Serialize};

/// Lowest input gain offered to the user.
pub const MIN_INPUT_GAIN_DB: f32 = -24.0;
/// Highest input gain offered to the user.
pub const MAX_INPUT_GAIN_DB: f32 = GAIN_MAX_DB;
/// Neutral gain, also the replacement for non-finite requests.
pub const UNITY_GAIN_DB: f32 = 0.0;

/// Clamps an input gain to the accepted range; NaN becomes unity gain.
pub fn clamp_input_gain_db(gain_db: f32) -> f32 {
    if gain_db.is_nan() {
        return UNITY_GAIN_DB;
    }
    gain_db.clamp(MIN_INPUT_GAIN_DB, MAX_INPUT_GAIN_DB)
}

/// Clamps a monitor gain to the engine's accepted range; NaN becomes the minimum.
pub fn clamp_monitor_gain_db(gain_db: f32) -> f32 {
    if gain_db.is_nan() {
        return MIN_MONITOR_GAIN_DB;
    }
    gain_db.clamp(MIN_MONITOR_GAIN_DB, MAX_MONITOR_GAIN_DB)
}

/// Audio settings. `None` device ids mean automatic choice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub capture_device_id: Option<String>,
    pub cable_device_id: Option<String>,
    pub monitor_device_id: Option<String>,
    pub monitor_enabled: bool,
    pub monitor_gain_db: f32,
    pub input_gain_db: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            capture_device_id: None,
            cable_device_id: None,
            monitor_device_id: None,
            monitor_enabled: false,
            monitor_gain_db: UNITY_GAIN_DB,
            input_gain_db: UNITY_GAIN_DB,
        }
    }
}

impl AudioSettings {
    /// A copy with every gain inside its accepted range.
    pub fn sanitized(&self) -> Self {
        Self {
            monitor_gain_db: clamp_monitor_gain_db(self.monitor_gain_db),
            input_gain_db: clamp_input_gain_db(self.input_gain_db),
            ..self.clone()
        }
    }

    /// True when moving from `self` to `next` needs the engine to reopen its devices.
    pub fn requires_restart(&self, next: &Self) -> bool {
        self.capture_device_id != next.capture_device_id
            || self.cable_device_id != next.cable_device_id
            || self.monitor_device_id != next.monitor_device_id
    }

    /// The engine configuration these settings describe.
    pub fn to_engine_config(&self) -> EngineConfig {
        EngineConfig {
            capture_device_id: self.capture_device_id.clone(),
            cable_device_id: self.cable_device_id.clone(),
            monitor_device_id: self.monitor_device_id.clone(),
            monitor_enabled: self.monitor_enabled,
            monitor_gain_db: clamp_monitor_gain_db(self.monitor_gain_db),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_automatic_silent_and_neutral() {
        let settings = AudioSettings::default();
        assert_eq!(settings.capture_device_id, None);
        assert_eq!(settings.cable_device_id, None);
        assert_eq!(settings.monitor_device_id, None);
        assert!(!settings.monitor_enabled);
        assert_eq!(settings.monitor_gain_db, 0.0);
        assert_eq!(settings.input_gain_db, 0.0);
    }

    #[test]
    fn round_trips_through_json() {
        let settings = AudioSettings {
            capture_device_id: Some("mic".to_owned()),
            monitor_enabled: true,
            monitor_gain_db: -6.5,
            input_gain_db: 3.0,
            ..AudioSettings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let restored: AudioSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, settings);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let restored: AudioSettings = serde_json::from_str(r#"{"input_gain_db": 2.0}"#).unwrap();
        assert_eq!(restored.input_gain_db, 2.0);
        assert!(!restored.monitor_enabled);
    }

    #[test]
    fn only_device_changes_require_a_restart() {
        let base = AudioSettings::default();
        let live_changes = AudioSettings {
            monitor_enabled: true,
            monitor_gain_db: -10.0,
            input_gain_db: 6.0,
            ..base.clone()
        };
        assert!(!base.requires_restart(&live_changes));
        for changed in [
            AudioSettings {
                capture_device_id: Some("a".to_owned()),
                ..base.clone()
            },
            AudioSettings {
                cable_device_id: Some("b".to_owned()),
                ..base.clone()
            },
            AudioSettings {
                monitor_device_id: Some("c".to_owned()),
                ..base.clone()
            },
        ] {
            assert!(base.requires_restart(&changed));
        }
    }

    #[test]
    fn gains_are_clamped() {
        assert_eq!(clamp_input_gain_db(100.0), MAX_INPUT_GAIN_DB);
        assert_eq!(clamp_input_gain_db(-100.0), MIN_INPUT_GAIN_DB);
        assert_eq!(clamp_input_gain_db(f32::NAN), UNITY_GAIN_DB);
        assert_eq!(clamp_monitor_gain_db(100.0), MAX_MONITOR_GAIN_DB);
        assert_eq!(clamp_monitor_gain_db(-100.0), MIN_MONITOR_GAIN_DB);
        assert_eq!(clamp_monitor_gain_db(f32::NAN), MIN_MONITOR_GAIN_DB);
    }

    #[test]
    fn sanitized_settings_are_in_range() {
        let wild = AudioSettings {
            monitor_gain_db: 99.0,
            input_gain_db: -99.0,
            ..AudioSettings::default()
        };
        let clean = wild.sanitized();
        assert_eq!(clean.monitor_gain_db, MAX_MONITOR_GAIN_DB);
        assert_eq!(clean.input_gain_db, MIN_INPUT_GAIN_DB);
    }

    #[test]
    fn engine_config_mirrors_the_settings() {
        let settings = AudioSettings {
            capture_device_id: Some("mic".to_owned()),
            monitor_enabled: true,
            monitor_gain_db: -3.0,
            ..AudioSettings::default()
        };
        let config = settings.to_engine_config();
        assert_eq!(config.capture_device_id.as_deref(), Some("mic"));
        assert!(config.monitor_enabled);
        assert_eq!(config.monitor_gain_db, -3.0);
    }
}
