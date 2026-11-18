//! The soundboard's mix settings as they are persisted and shown to the UI.

use fs_audio_engine::PostChainConfig;
use serde::{Deserialize, Serialize};

/// Cable and monitor volume of the soundboard, soundboard monitoring and voice ducking. Ducking
/// times keep the engine's defaults.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundboardMix {
    /// Linear gain of the soundboard on the cable, `0..=4`.
    pub cable_volume: f32,
    /// Linear gain of the soundboard on the monitor, `0..=4`.
    pub monitor_volume: f32,
    /// Whether the soundboard is heard on the monitor (the headphones).
    pub monitor_enabled: bool,
    /// Whether the voice is lowered while a sound plays.
    pub duck_enabled: bool,
    /// How much the voice is lowered, in decibels, `0..=40`.
    pub duck_depth_db: f32,
}

impl Default for SoundboardMix {
    fn default() -> Self {
        Self::from_config(PostChainConfig::default())
    }
}

impl SoundboardMix {
    pub fn from_config(config: PostChainConfig) -> Self {
        Self {
            cable_volume: config.cable_gain,
            monitor_volume: config.monitor_gain,
            monitor_enabled: config.monitor_enabled,
            duck_enabled: config.duck_enabled,
            duck_depth_db: config.duck_depth_db,
        }
    }

    /// The engine configuration these settings describe, clamped to the engine's ranges.
    pub fn to_config(self) -> PostChainConfig {
        PostChainConfig {
            cable_gain: self.cable_volume,
            monitor_gain: self.monitor_volume,
            monitor_enabled: self.monitor_enabled,
            duck_enabled: self.duck_enabled,
            duck_depth_db: self.duck_depth_db,
            ..PostChainConfig::default()
        }
        .sanitised()
    }

    /// A copy with every value inside its range (a non-finite value becomes its default).
    pub fn sanitised(self) -> Self {
        Self::from_config(self.to_config())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_clamped_and_non_finite_values_reset() {
        let mix = SoundboardMix {
            cable_volume: 9.0,
            monitor_volume: f32::NAN,
            monitor_enabled: true,
            duck_enabled: true,
            duck_depth_db: -3.0,
        }
        .sanitised();
        assert_eq!(mix.cable_volume, 4.0);
        assert_eq!(mix.monitor_volume, SoundboardMix::default().monitor_volume);
        assert_eq!(mix.duck_depth_db, 0.0);
        assert!(mix.monitor_enabled && mix.duck_enabled);
    }

    #[test]
    fn missing_json_fields_take_defaults() {
        let mix: SoundboardMix = serde_json::from_str(r#"{"duck_enabled": true}"#).unwrap();
        assert!(mix.duck_enabled);
        assert_eq!(mix.cable_volume, 1.0);
    }
}
