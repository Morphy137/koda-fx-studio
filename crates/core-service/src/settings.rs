//! User-adjustable audio settings: a plain data struct, ready to be persisted.

use fs_audio_engine::{EngineConfig, MAX_MONITOR_GAIN_DB, MIN_MONITOR_GAIN_DB};
use fs_dsp::gain::GAIN_MAX_DB;
use serde::{Deserialize, Serialize};

use crate::characters;
use crate::modules::INPUT_GAIN_PARAM_ID;
use crate::params::ParamValue;
use crate::presets::{self, DEFAULT_PRESET_ID};
use crate::registry::{ParamMap, registry};
use crate::storage::user_characters::is_user_character_id;
use crate::storage::user_presets::is_user_preset_id;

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
///
/// The voice chain lives in `chain`: a map from parameter id (see the registry) to value, the
/// single source of truth for every module setting. `input_gain_db` mirrors
/// `chain["input_gain.gain_db"]` for compatibility with older callers and is re-derived by
/// [`AudioSettings::sanitized`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub capture_device_id: Option<String>,
    pub cable_device_id: Option<String>,
    pub monitor_device_id: Option<String>,
    /// Whether monitoring is active during the current session. Not persisted in `settings.json`:
    /// the application always starts with monitoring off.
    pub monitor_enabled: bool,
    pub monitor_gain_db: f32,
    /// Whether a detected acoustic-feedback build-up cuts the monitored voice by itself until
    /// the user acknowledges the warning.
    pub feedback_auto_duck: bool,
    pub input_gain_db: f32,
    /// Parameter values of the voice chain; empty when a snapshot omits them.
    pub chain: ParamMap,
    /// The active preset (a factory id, or `user:<slug>`). Editing the chain keeps it (the service
    /// then reports it as modified); it is cleared only when the preset is deleted.
    pub preset: Option<String>,
    /// Active voice character id (or `Some("none")` by default); `None` when FX params were edited manually.
    pub character: Option<String>,
    /// Master switch for the voice-FX modules; `false` bypasses FX slots without editing `fx_*.enabled`.
    pub fx_enabled: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            capture_device_id: None,
            cable_device_id: None,
            monitor_device_id: None,
            monitor_enabled: false,
            monitor_gain_db: UNITY_GAIN_DB,
            feedback_auto_duck: true,
            input_gain_db: UNITY_GAIN_DB,
            chain: presets::initial_values(),
            preset: Some(DEFAULT_PRESET_ID.to_owned()),
            character: Some("none".to_owned()),
            fx_enabled: true,
        }
    }
}

impl AudioSettings {
    /// A copy that is valid: gains inside their ranges, the chain complete (unknown ids dropped,
    /// missing or malformed values at their defaults, floats clamped), the input gain mirror in
    /// sync with the chain and a preset/character id that is unknown forgotten.
    /// (Whether a user preset still exists is the service's business.)
    pub fn sanitized(&self) -> Self {
        let chain = registry().sanitize(&self.chain);
        let input_gain_db = chain
            .get(INPUT_GAIN_PARAM_ID)
            .and_then(ParamValue::as_float)
            .unwrap_or(UNITY_GAIN_DB);
        Self {
            monitor_gain_db: clamp_monitor_gain_db(self.monitor_gain_db),
            input_gain_db,
            chain,
            preset: self
                .preset
                .clone()
                .filter(|preset| presets::is_preset(preset) || is_user_preset_id(preset)),
            character: self.character.clone().filter(|character| {
                characters::is_character(character) || is_user_character_id(character)
            }),
            ..self.clone()
        }
    }

    /// A copy without the chain values, which are large and fetched through the parameter API.
    pub fn without_chain(&self) -> Self {
        Self {
            chain: ParamMap::new(),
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
        assert_eq!(restored.chain, AudioSettings::default().chain);
        assert_eq!(restored.preset.as_deref(), Some(DEFAULT_PRESET_ID));
    }

    #[test]
    fn a_fresh_installation_starts_on_the_natural_preset() {
        let settings = AudioSettings::default();
        assert_eq!(settings.preset.as_deref(), Some("natural"));
        assert_eq!(settings.chain, settings.sanitized().chain);
        assert_eq!(settings.chain["limiter.enabled"], ParamValue::Bool(true));
        assert_eq!(
            settings.chain["saturation.enabled"],
            ParamValue::Bool(false)
        );
    }

    #[test]
    fn the_chain_round_trips_through_json() {
        let mut settings = AudioSettings::default();
        settings
            .chain
            .insert("gate.threshold_db".to_owned(), ParamValue::Float(-52.5));
        settings.chain.insert(
            "saturation.character".to_owned(),
            ParamValue::Choice("asymmetric".to_owned()),
        );
        settings
            .chain
            .insert("gate.enabled".to_owned(), ParamValue::Bool(true));
        settings.preset = None;
        let json = serde_json::to_string(&settings).unwrap();
        let restored: AudioSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, settings);
        assert_eq!(restored.sanitized().chain, settings.chain);
    }

    #[test]
    fn settings_saved_before_the_deesser_existed_load_with_its_defaults() {
        let json = r#"{ "chain": { "compressor.ratio": 4.0, "limiter.enabled": true } }"#;
        let loaded: AudioSettings = serde_json::from_str(json).unwrap();
        let clean = loaded.sanitized();
        let defaults = registry().defaults();
        for id in [
            "deesser.enabled",
            "deesser.frequency_hz",
            "deesser.threshold_db",
            "deesser.ratio",
            "deesser.range_db",
            "deesser.attack_ms",
            "deesser.release_ms",
            "deesser.listen",
        ] {
            assert_eq!(clean.chain[id], defaults[id], "{id}");
        }
        assert_eq!(clean.chain["compressor.ratio"], ParamValue::Float(4.0));
    }

    #[test]
    fn loading_ignores_unknown_ids_fills_missing_ones_and_clamps() {
        let json = r#"{
            "chain": {
                "gate.threshold_db": -500.0,
                "compressor.ratio": 4.0,
                "saturation.character": "fuzz",
                "limiter.enabled": "yes",
                "obsolete.thing": 1.0
            },
            "preset": "does_not_exist"
        }"#;
        let loaded: AudioSettings = serde_json::from_str(json).unwrap();
        let clean = loaded.sanitized();
        let defaults = registry().defaults();
        assert!(!clean.chain.contains_key("obsolete.thing"));
        assert_eq!(clean.chain.len(), defaults.len());
        assert_eq!(clean.chain["compressor.ratio"], ParamValue::Float(4.0));
        let threshold = registry()
            .descriptors()
            .iter()
            .find(|descriptor| descriptor.id == "gate.threshold_db")
            .unwrap();
        assert_eq!(
            clean.chain["gate.threshold_db"],
            ParamValue::Float(threshold.min)
        );
        assert_eq!(
            clean.chain["saturation.character"],
            defaults["saturation.character"]
        );
        assert_eq!(clean.chain["limiter.enabled"], defaults["limiter.enabled"]);
        assert_eq!(clean.chain["gate.hold_ms"], defaults["gate.hold_ms"]);
        assert_eq!(clean.preset, None);
    }

    #[test]
    fn the_input_gain_mirror_follows_the_chain() {
        let mut settings = AudioSettings::default();
        settings
            .chain
            .insert(INPUT_GAIN_PARAM_ID.to_owned(), ParamValue::Float(6.0));
        assert_eq!(settings.sanitized().input_gain_db, 6.0);
        settings
            .chain
            .insert(INPUT_GAIN_PARAM_ID.to_owned(), ParamValue::Float(600.0));
        assert_eq!(settings.sanitized().input_gain_db, MAX_INPUT_GAIN_DB);
    }

    #[test]
    fn snapshots_can_omit_the_chain() {
        let slim = AudioSettings::default().without_chain();
        assert!(slim.chain.is_empty());
        assert_eq!(slim.preset.as_deref(), Some("natural"));
    }

    #[test]
    fn only_device_changes_require_a_restart() {
        let base = AudioSettings::default();
        let live_changes = AudioSettings {
            monitor_enabled: true,
            monitor_gain_db: -10.0,
            input_gain_db: 6.0,
            preset: None,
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
            ..AudioSettings::default()
        };
        let clean = wild.sanitized();
        assert_eq!(clean.monitor_gain_db, MAX_MONITOR_GAIN_DB);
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
