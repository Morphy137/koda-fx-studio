//! 4-point, 3rd-order Hermite (Catmull-Rom) fractional resampler.
//!
//! The resampler reads one input frame at a time through a closure, so it works on top of a
//! lock-free ring without any intermediate allocation. It is generic over [`Frame`], so a stereo
//! ring is resampled with one shared read position and phase (the channels cannot drift apart).

use super::frame::Frame;

/// Number of input samples the interpolator looks at.
pub const HISTORY_LEN: usize = 4;

/// Interpolates between `history[1]` and `history[2]` at `fraction` in `[0, 1)`.
pub fn interpolate(history: &[f32; HISTORY_LEN], fraction: f32) -> f32 {
    let [before, current, next, after] = *history;
    let slope_current = 0.5 * (next - before);
    let curvature = before - 2.5 * current + 2.0 * next - 0.5 * after;
    let cubic = 0.5 * (after - before) + 1.5 * (current - next);
    ((cubic * fraction + curvature) * fraction + slope_current) * fraction + current
}

/// Variable-rate reader: produces one output sample per call while consuming `ratio` input
/// samples on average (`ratio > 1` reads faster than it writes).
#[derive(Debug, Clone)]
pub struct HermiteResampler<F: Frame = f32> {
    history: [F; HISTORY_LEN],
    phase: f64,
}

impl<F: Frame> Default for HermiteResampler<F> {
    fn default() -> Self {
        Self::new()
    }
}

impl<F: Frame> HermiteResampler<F> {
    pub fn new() -> Self {
        Self {
            history: [F::SILENCE; HISTORY_LEN],
            phase: 0.0,
        }
    }

    /// Loads the four-frame window from `pull`; returns false if the source ran dry.
    pub fn preload(&mut self, mut pull: impl FnMut() -> Option<F>) -> bool {
        for slot in &mut self.history {
            match pull() {
                Some(sample) => *slot = sample,
                None => return false,
            }
        }
        self.phase = 0.0;
        true
    }

    /// Produces the next output frame, pulling input frames as the read position advances.
    /// Returns `None` when the source cannot supply a needed frame (an underrun).
    pub fn next_sample(&mut self, ratio: f64, mut pull: impl FnMut() -> Option<F>) -> Option<F> {
        self.phase += ratio;
        while self.phase >= 1.0 {
            let sample = pull()?;
            self.history.copy_within(1.., 0);
            self.history[HISTORY_LEN - 1] = sample;
            self.phase -= 1.0;
        }
        Some(F::interpolate(&self.history, self.phase as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;
    const TONE_HZ: f32 = 1_000.0;
    const SETTLE_SAMPLES: usize = 64;

    #[test]
    fn interpolation_hits_the_two_middle_points() {
        let history = [1.0, 2.0, 5.0, -3.0];
        assert!((interpolate(&history, 0.0) - 2.0).abs() < 1e-6);
        assert!((interpolate(&history, 1.0) - 5.0).abs() < 1e-6);
    }

    #[test]
    fn interpolation_is_exact_for_a_line() {
        let history = [0.0, 1.0, 2.0, 3.0];
        for step in 0..=10 {
            let fraction = step as f32 / 10.0;
            assert!((interpolate(&history, fraction) - (1.0 + fraction)).abs() < 1e-6);
        }
    }

    #[test]
    fn unity_ratio_reproduces_the_input_with_a_fixed_delay() {
        let input: Vec<f32> = (0..200).map(|n| ((n * 7) % 13) as f32 / 13.0).collect();
        let mut source = input.iter().copied();
        let mut resampler = HermiteResampler::new();
        assert!(resampler.preload(|| source.next()));
        for expected_index in 1..100 {
            let sample = resampler.next_sample(1.0, || source.next()).unwrap();
            // preload leaves the window at input[0..4]; the first output sits at input[1] + 1.
            assert!(
                (sample - input[expected_index + 1]).abs() < 1e-5,
                "mismatch at {expected_index}"
            );
        }
    }

    #[test]
    fn running_out_of_input_is_reported() {
        let input = [0.0f32, 0.1, 0.2, 0.3, 0.4];
        let mut source = input.iter().copied();
        let mut resampler = HermiteResampler::new();
        assert!(resampler.preload(|| source.next()));
        assert!(resampler.next_sample(1.0, || source.next()).is_some());
        assert!(resampler.next_sample(1.0, || source.next()).is_none());
    }

    #[test]
    fn preload_fails_with_too_little_input() {
        let mut source = [0.0f32, 1.0].into_iter();
        assert!(!HermiteResampler::new().preload(|| source.next()));
    }

    /// Residual of a least-squares sine fit, in dB relative to the fitted amplitude.
    fn residual_db(output: &[f32], frequency_cycles_per_sample: f64) -> f64 {
        let (mut cc, mut ss, mut cs, mut yc, mut ys) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (index, &value) in output.iter().enumerate() {
            let angle = std::f64::consts::TAU * frequency_cycles_per_sample * index as f64;
            let (sin, cos) = angle.sin_cos();
            cc += cos * cos;
            ss += sin * sin;
            cs += cos * sin;
            yc += f64::from(value) * cos;
            ys += f64::from(value) * sin;
        }
        let determinant = cc * ss - cs * cs;
        let a = (yc * ss - ys * cs) / determinant;
        let b = (ys * cc - yc * cs) / determinant;
        let (mut error_energy, mut fit_energy) = (0.0, 0.0);
        for (index, &value) in output.iter().enumerate() {
            let angle = std::f64::consts::TAU * frequency_cycles_per_sample * index as f64;
            let fitted = a * angle.cos() + b * angle.sin();
            error_energy += (f64::from(value) - fitted).powi(2);
            fit_energy += fitted * fitted;
        }
        10.0 * (error_energy / fit_energy).log10()
    }

    fn resample_sine(ratio: f64) -> Vec<f32> {
        let input_len = 96_000;
        let input: Vec<f32> = (0..input_len)
            .map(|n| (std::f32::consts::TAU * TONE_HZ * n as f32 / SAMPLE_RATE).sin() * 0.8)
            .collect();
        let mut source = input.iter().copied();
        let mut resampler = HermiteResampler::new();
        assert!(resampler.preload(|| source.next()));
        let mut output = Vec::new();
        while let Some(sample) = resampler.next_sample(ratio, || source.next()) {
            output.push(sample);
        }
        output.split_off(SETTLE_SAMPLES)
    }

    #[test]
    fn a_1_khz_sine_stays_clean_at_the_extreme_ratios() {
        for ratio in [0.999, 1.001] {
            let output = resample_sine(ratio);
            let frequency = f64::from(TONE_HZ) / f64::from(SAMPLE_RATE) * ratio;
            let residual = residual_db(&output, frequency);
            assert!(
                residual < -70.0,
                "ratio {ratio}: residual {residual:.1} dB is too high"
            );
        }
    }
}
