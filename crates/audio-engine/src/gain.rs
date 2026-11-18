//! Click-free gain changes for the monitor path.

use crate::format::ENGINE_SAMPLE_RATE;

/// Time constant of the gain smoothing, in milliseconds.
const GAIN_SMOOTHING_TIME_CONSTANT_MS: f32 = 5.0;
/// When the smoothed gain is this close to its target it snaps to it (about -80 dB).
const GAIN_SNAP_THRESHOLD: f32 = 1.0e-4;
const MS_PER_SECOND: f32 = 1_000.0;

/// One-pole smoothed gain that reaches its target exactly, so a fade-out ends in true silence.
#[derive(Debug, Clone)]
pub struct SmoothedGain {
    current: f32,
    coefficient: f32,
}

impl SmoothedGain {
    /// Starts silent.
    pub fn new() -> Self {
        let time_constant_samples =
            GAIN_SMOOTHING_TIME_CONSTANT_MS / MS_PER_SECOND * ENGINE_SAMPLE_RATE as f32;
        Self {
            current: 0.0,
            coefficient: 1.0 - (-1.0 / time_constant_samples).exp(),
        }
    }

    /// Multiplies `block` by the gain while moving it towards `target`.
    #[cfg(test)]
    pub fn apply(&mut self, block: &mut [f32], target: f32) {
        for sample in block {
            *sample *= self.advance(target);
        }
    }

    /// Multiplies both channels of `block` by the gain while moving it towards `target`.
    pub fn apply_stereo(&mut self, block: &mut [[f32; 2]], target: f32) {
        for frame in block {
            let gain = self.advance(target);
            frame[0] *= gain;
            frame[1] *= gain;
        }
    }

    /// Moves the gain one sample towards `target` and returns it.
    pub fn advance(&mut self, target: f32) -> f32 {
        self.current += (target - self.current) * self.coefficient;
        if (target - self.current).abs() < GAIN_SNAP_THRESHOLD {
            self.current = target;
        }
        self.current
    }

    /// Sets the gain at once, without a ramp.
    pub fn jump_to(&mut self, value: f32) {
        self.current = value;
    }

    /// True when the gain is exactly zero.
    pub fn is_silent(&self) -> bool {
        self.current == 0.0
    }

    pub fn reset_to_silence(&mut self) {
        self.current = 0.0;
    }

    #[cfg(test)]
    pub fn current(&self) -> f32 {
        self.current
    }
}

impl Default for SmoothedGain {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_silent_and_fades_in_without_a_step() {
        let mut gain = SmoothedGain::new();
        assert!(gain.is_silent());
        let mut block = [1.0f32; 4_800];
        gain.apply(&mut block, 1.0);
        assert!(block[0] < 0.01, "first sample must start near zero");
        assert!(block.windows(2).all(|pair| pair[1] >= pair[0]));
        assert!(block[4_799] > 0.99);
    }

    #[test]
    fn largest_step_between_samples_is_small() {
        let mut gain = SmoothedGain::new();
        let mut block = [1.0f32; 2_400];
        gain.apply(&mut block, 1.0);
        let largest_step = block
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(largest_step < 0.01, "step {largest_step}");
    }

    #[test]
    fn fade_out_ends_in_exact_silence() {
        let mut gain = SmoothedGain::new();
        let mut block = [1.0f32; 4_800];
        gain.apply(&mut block, 1.0);
        let mut fading = [1.0f32; 4_800];
        gain.apply(&mut fading, 0.0);
        assert!(gain.is_silent());
        assert_eq!(fading[4_799], 0.0);
        assert!(fading.windows(2).all(|pair| pair[1] <= pair[0]));
    }

    #[test]
    fn gain_above_one_is_reached() {
        let mut gain = SmoothedGain::new();
        let mut block = [1.0f32; 4_800];
        gain.apply(&mut block, 2.0);
        assert_eq!(gain.current(), 2.0);
    }

    #[test]
    fn reset_returns_to_silence() {
        let mut gain = SmoothedGain::new();
        let mut block = [1.0f32; 4_800];
        gain.apply(&mut block, 1.0);
        gain.reset_to_silence();
        assert!(gain.is_silent());
    }
}
