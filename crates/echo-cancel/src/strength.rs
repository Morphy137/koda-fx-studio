//! User-facing strength levels and the AEC3 tunings they map to.
//!
//! Strength only changes the residual echo suppressor; the linear adaptive filter and the delay
//! estimator are the same at every level. The suppressor compares the estimated echo with the
//! near-end signal per band (the "ENR"): below `enr_transparent` it lets the band through, above
//! `enr_suppress` it suppresses it. Scaling those masks moves the balance between leaving
//! residual echo (low) and ducking the user's own voice during double talk (high).
//! `ep_strength.default_gain` scales the residual echo estimate itself.

use sonora::config::EchoCanceller3Config;

/// How hard the residual echo suppressor works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Strength {
    /// More transparent double talk; may leave faint echo with loud speakers.
    Low,
    /// WebRTC's default tuning.
    #[default]
    Normal,
    /// For speakers close to the microphone; ducks the voice more while both talk.
    High,
}

impl Strength {
    /// Stable ids, in index order.
    pub const IDS: [&'static str; 3] = ["low", "normal", "high"];
    const ALL: [Self; 3] = [Self::Low, Self::Normal, Self::High];

    /// The level at `index` in [`Self::IDS`].
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// Position in [`Self::IDS`].
    pub fn index(self) -> usize {
        match self {
            Self::Low => 0,
            Self::Normal => 1,
            Self::High => 2,
        }
    }

    /// The AEC3 configuration for this level.
    pub fn config(self) -> EchoCanceller3Config {
        let mut config = EchoCanceller3Config::default();
        let (mask_scale, echo_gain) = match self {
            Self::Low => (2.0, 0.75),
            Self::Normal => return config,
            Self::High => (0.5, 1.5),
        };
        for tuning in [
            &mut config.suppressor.normal_tuning,
            &mut config.suppressor.nearend_tuning,
        ] {
            for mask in [&mut tuning.mask_lf, &mut tuning.mask_hf] {
                mask.enr_transparent *= mask_scale;
                mask.enr_suppress *= mask_scale;
            }
        }
        config.ep_strength.default_gain = echo_gain;
        config
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_indices_round_trip() {
        for (index, id) in Strength::IDS.iter().enumerate() {
            let strength = Strength::from_index(index).expect(id);
            assert_eq!(strength.index(), index);
        }
        assert_eq!(Strength::from_index(3), None);
    }

    #[test]
    fn higher_levels_suppress_earlier() {
        let low = Strength::Low.config().suppressor.normal_tuning.mask_lf;
        let normal = Strength::Normal.config().suppressor.normal_tuning.mask_lf;
        let high = Strength::High.config().suppressor.normal_tuning.mask_lf;
        assert!(low.enr_suppress > normal.enr_suppress);
        assert!(high.enr_suppress < normal.enr_suppress);
        assert!(high.enr_transparent < high.enr_suppress);
    }
}
