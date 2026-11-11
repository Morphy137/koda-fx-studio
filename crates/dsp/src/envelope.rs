//! Level detectors and envelope followers shared by the dynamics processors.
//!
//! Everything here is allocation-free and real-time safe. The building blocks:
//!
//! - [`time_constant_coefficient`] / [`TimeConstant`]: milliseconds to one-pole
//!   coefficient, with a cached variant that only recomputes when the time or
//!   the sample rate changes.
//! - [`PeakFollower`]: peak envelope follower with separate attack and release.
//! - [`RmsDetector`]: one-pole average of the squared signal.
//! - [`linked_level`]: stereo-linked level (maximum magnitude of the channels).
//!
//! Time-constant convention: a stage with time constant `T` reaches about 63 %
//! (`1 - 1/e`) of a step after `T` milliseconds, in both directions.

/// Magnitudes below this are flushed to zero in recursive state so that
/// envelopes decaying towards zero never reach denormal values.
pub const DENORMAL_FLOOR: f32 = 1.0e-30;

/// Largest detector input magnitude (linear); larger samples are clamped so
/// squaring never overflows.
pub const DETECTOR_INPUT_LIMIT: f32 = 1.0e6;

/// Time constants shorter than this many frames are treated as instantaneous.
const MIN_TIME_CONSTANT_FRAMES: f32 = 1.0e-3;

const MILLISECONDS_PER_SECOND: f32 = 1_000.0;

/// One-pole coefficient for a time constant of `time_ms` at `sample_rate`.
///
/// Use with [`one_pole`]: `state = one_pole(state, input, coefficient)`.
/// A time of zero (or negative, or NaN) yields `0.0`, i.e. no smoothing.
pub fn time_constant_coefficient(time_ms: f32, sample_rate: f32) -> f32 {
    let time_frames = (time_ms * sample_rate / MILLISECONDS_PER_SECOND).max(0.0);
    if time_frames < MIN_TIME_CONSTANT_FRAMES {
        return 0.0;
    }
    (-1.0 / time_frames).exp()
}

/// One step of a one-pole low-pass: moves `state` towards `input`.
///
/// `coefficient` is the fraction of the distance that remains after the step
/// (`0.0` jumps straight to the input). Written so that `state == input` is a
/// fixed point, exactly.
#[inline]
pub fn one_pole(state: f32, input: f32, coefficient: f32) -> f32 {
    input + coefficient * (state - input)
}

/// Flushes values of negligible magnitude to zero (see [`DENORMAL_FLOOR`]).
#[inline]
pub fn flush_denormal(value: f32) -> f32 {
    if value.abs() < DENORMAL_FLOOR {
        0.0
    } else {
        value
    }
}

/// Magnitude of a sample made safe for a detector: non-finite values count as
/// silence and the result is limited to [`DETECTOR_INPUT_LIMIT`].
#[inline]
pub fn detector_magnitude(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.abs().min(DETECTOR_INPUT_LIMIT)
    } else {
        0.0
    }
}

/// Stereo-linked level of one frame: the larger magnitude of the two channels.
///
/// Feeding a detector with this value makes both channels share one gain.
/// For mono audio pass `0.0` as `right`.
#[inline]
pub fn linked_level(left: f32, right: f32) -> f32 {
    detector_magnitude(left).max(detector_magnitude(right))
}

/// Gain reduction in dB (a value `>= 0`) for a linear gain factor `<= 1`.
#[inline]
pub fn gain_to_reduction_db(gain: f32) -> f32 {
    if gain >= 1.0 {
        return 0.0;
    }
    -crate::gain::linear_to_db(gain)
}

/// A time constant that caches its one-pole coefficient.
///
/// Setting an unchanged time is a single comparison, so processors can re-read
/// their parameters every block without recomputing `exp`.
#[derive(Debug, Clone, Copy)]
pub struct TimeConstant {
    time_ms: f32,
    sample_rate: f32,
    coefficient: f32,
}

impl TimeConstant {
    /// Creates a time constant of `time_ms` milliseconds at `sample_rate` Hz.
    pub fn new(time_ms: f32, sample_rate: f32) -> Self {
        Self {
            time_ms,
            sample_rate,
            coefficient: time_constant_coefficient(time_ms, sample_rate),
        }
    }

    /// Current one-pole coefficient (see [`time_constant_coefficient`]).
    #[inline]
    pub fn coefficient(&self) -> f32 {
        self.coefficient
    }

    /// Time in milliseconds.
    pub fn time_ms(&self) -> f32 {
        self.time_ms
    }

    /// Changes the time; recomputes the coefficient only if the value changed.
    #[inline]
    pub fn set_time_ms(&mut self, time_ms: f32) {
        if time_ms == self.time_ms {
            return;
        }
        self.time_ms = time_ms;
        self.coefficient = time_constant_coefficient(time_ms, self.sample_rate);
    }

    /// Changes the sample rate; recomputes the coefficient if it changed.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if sample_rate == self.sample_rate {
            return;
        }
        self.sample_rate = sample_rate;
        self.coefficient = time_constant_coefficient(self.time_ms, sample_rate);
    }
}

/// Peak envelope follower with separate attack and release times.
///
/// Branching form: while the input is above the envelope the attack
/// coefficient is used, otherwise the release coefficient. It works on any
/// non-negative level, linear amplitude or a gain reduction in dB. Non-finite
/// input counts as `0.0`.
#[derive(Debug, Clone, Copy)]
pub struct PeakFollower {
    attack: TimeConstant,
    release: TimeConstant,
    level: f32,
}

impl PeakFollower {
    /// Creates a follower at rest (level `0.0`).
    pub fn new(attack_ms: f32, release_ms: f32, sample_rate: f32) -> Self {
        Self {
            attack: TimeConstant::new(attack_ms, sample_rate),
            release: TimeConstant::new(release_ms, sample_rate),
            level: 0.0,
        }
    }

    /// Sets the attack time in milliseconds (cheap if unchanged).
    #[inline]
    pub fn set_attack_ms(&mut self, attack_ms: f32) {
        self.attack.set_time_ms(attack_ms);
    }

    /// Sets the release time in milliseconds (cheap if unchanged).
    #[inline]
    pub fn set_release_ms(&mut self, release_ms: f32) {
        self.release.set_time_ms(release_ms);
    }

    /// Changes the sample rate for both times.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.attack.set_sample_rate(sample_rate);
        self.release.set_sample_rate(sample_rate);
    }

    /// Feeds one value and returns the new envelope level.
    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        let input = if input.is_finite() { input } else { 0.0 };
        let coefficient = if input > self.level {
            self.attack.coefficient()
        } else {
            self.release.coefficient()
        };
        self.level = flush_denormal(one_pole(self.level, input, coefficient));
        self.level
    }

    /// Current envelope level.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Returns the envelope to zero.
    pub fn reset(&mut self) {
        self.level = 0.0;
    }
}

/// RMS detector: a one-pole average of the squared signal.
///
/// After a step of amplitude `a` the mean square reaches 63 % of `a²` after one
/// time constant.
#[derive(Debug, Clone, Copy)]
pub struct RmsDetector {
    time: TimeConstant,
    mean_square: f32,
}

impl RmsDetector {
    /// Creates a detector at rest (RMS `0.0`).
    pub fn new(time_ms: f32, sample_rate: f32) -> Self {
        Self {
            time: TimeConstant::new(time_ms, sample_rate),
            mean_square: 0.0,
        }
    }

    /// Changes the averaging time in milliseconds (cheap if unchanged).
    #[inline]
    pub fn set_time_ms(&mut self, time_ms: f32) {
        self.time.set_time_ms(time_ms);
    }

    /// Changes the sample rate.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.time.set_sample_rate(sample_rate);
    }

    /// Feeds one sample and returns the new RMS value (linear amplitude).
    #[inline]
    pub fn process(&mut self, sample: f32) -> f32 {
        let magnitude = detector_magnitude(sample);
        self.mean_square = flush_denormal(one_pole(
            self.mean_square,
            magnitude * magnitude,
            self.time.coefficient(),
        ));
        self.mean_square.sqrt()
    }

    /// Current mean square.
    pub fn mean_square(&self) -> f32 {
        self.mean_square
    }

    /// Returns the detector to zero.
    pub fn reset(&mut self) {
        self.mean_square = 0.0;
    }
}

/// Helpers shared by the unit tests of the dynamics processors.
#[cfg(test)]
pub(crate) mod test_support {
    use crate::processor::{AudioBuffer, ProcessSpec, Processor};
    use std::f32::consts::TAU;

    pub const SAMPLE_RATE: f32 = 48_000.0;
    pub const MAX_BLOCK_FRAMES: usize = 480;

    pub fn spec(channels: usize, sample_rate: f32) -> ProcessSpec {
        ProcessSpec {
            sample_rate,
            max_block_frames: MAX_BLOCK_FRAMES,
            channels,
        }
    }

    pub fn sine(frames: usize, amplitude: f32, frequency_hz: f32, sample_rate: f32) -> Vec<f32> {
        (0..frames)
            .map(|n| amplitude * (TAU * frequency_hz * n as f32 / sample_rate).sin())
            .collect()
    }

    /// Deterministic white noise in `[-1, 1)` (xorshift32).
    pub struct Noise {
        state: u32,
    }

    impl Noise {
        pub fn new(seed: u32) -> Self {
            Self { state: seed.max(1) }
        }

        pub fn next_unit(&mut self) -> f32 {
            self.state ^= self.state << 13;
            self.state ^= self.state >> 17;
            self.state ^= self.state << 5;
            self.state as f32 / u32::MAX as f32 * 2.0 - 1.0
        }

        pub fn samples(&mut self, frames: usize, amplitude: f32) -> Vec<f32> {
            (0..frames).map(|_| amplitude * self.next_unit()).collect()
        }
    }

    /// Runs `input` (one `Vec` per channel) through `processor` in blocks of
    /// `block_frames` and returns the concatenated output.
    pub fn run_blocks<P: Processor>(
        processor: &mut P,
        input: &[Vec<f32>],
        block_frames: usize,
    ) -> Vec<Vec<f32>> {
        let block_frames = block_frames.max(1);
        let total = input.first().map_or(0, Vec::len);
        let mut buffer = AudioBuffer::new(input.len(), block_frames);
        let mut output: Vec<Vec<f32>> = vec![Vec::with_capacity(total); input.len()];
        for start in (0..total).step_by(block_frames) {
            let end = (start + block_frames).min(total);
            buffer.set_frames(end - start);
            for (channel, samples) in input.iter().enumerate() {
                buffer
                    .channel_mut(channel)
                    .copy_from_slice(&samples[start..end]);
            }
            processor.process(&mut buffer);
            for (channel, out) in output.iter_mut().enumerate() {
                out.extend_from_slice(buffer.channel(channel));
            }
        }
        output
    }

    /// Largest difference between corresponding samples.
    pub fn max_difference(a: &[f32], b: &[f32]) -> f32 {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;
    const TIME_MS: f32 = 10.0;
    const TIME_FRAMES: usize = 480;
    const ONE_TIME_CONSTANT_RISE: f32 = 0.632_120_6;
    const TOLERANCE: f32 = 1.0e-3;

    #[test]
    fn coefficient_matches_the_analytic_formula() {
        let coefficient = time_constant_coefficient(TIME_MS, SAMPLE_RATE);
        assert!((coefficient - (-1.0 / TIME_FRAMES as f32).exp()).abs() < 1.0e-7);
    }

    #[test]
    fn zero_or_invalid_time_means_no_smoothing() {
        assert_eq!(time_constant_coefficient(0.0, SAMPLE_RATE), 0.0);
        assert_eq!(time_constant_coefficient(-5.0, SAMPLE_RATE), 0.0);
        assert_eq!(time_constant_coefficient(f32::NAN, SAMPLE_RATE), 0.0);
    }

    #[test]
    fn time_constant_recomputes_only_on_change() {
        let mut time = TimeConstant::new(TIME_MS, SAMPLE_RATE);
        let before = time.coefficient();
        time.set_time_ms(TIME_MS);
        assert_eq!(time.coefficient(), before);
        time.set_time_ms(2.0 * TIME_MS);
        assert!(time.coefficient() > before);
        time.set_sample_rate(2.0 * SAMPLE_RATE);
        assert!(time.coefficient() > before);
        assert_eq!(time.time_ms(), 2.0 * TIME_MS);
    }

    #[test]
    fn one_pole_fixed_point_is_exact() {
        assert_eq!(one_pole(0.3, 0.3, 0.99), 0.3);
        assert_eq!(one_pole(0.0, 1.0, 0.0), 1.0);
    }

    #[test]
    fn peak_follower_attack_reaches_63_percent_in_one_time_constant() {
        let mut follower = PeakFollower::new(TIME_MS, 1_000.0, SAMPLE_RATE);
        let mut level = 0.0;
        for _ in 0..TIME_FRAMES {
            level = follower.process(1.0);
        }
        assert!((level - ONE_TIME_CONSTANT_RISE).abs() < TOLERANCE);
    }

    #[test]
    fn peak_follower_release_falls_to_37_percent_in_one_time_constant() {
        let mut follower = PeakFollower::new(0.0, TIME_MS, SAMPLE_RATE);
        assert_eq!(follower.process(1.0), 1.0);
        let mut level = 1.0;
        for _ in 0..TIME_FRAMES {
            level = follower.process(0.0);
        }
        assert!((level - (1.0 - ONE_TIME_CONSTANT_RISE)).abs() < TOLERANCE);
    }

    #[test]
    fn peak_follower_ignores_non_finite_input_and_resets() {
        let mut follower = PeakFollower::new(1.0, 1.0, SAMPLE_RATE);
        follower.process(0.5);
        assert!(follower.process(f32::NAN).is_finite());
        assert!(follower.process(f32::INFINITY).is_finite());
        follower.reset();
        assert_eq!(follower.level(), 0.0);
    }

    #[test]
    fn peak_follower_decays_without_denormals() {
        let mut follower = PeakFollower::new(1.0, 5.0, SAMPLE_RATE);
        follower.process(1.0);
        for _ in 0..SAMPLE_RATE as usize * 5 {
            follower.process(0.0);
        }
        assert_eq!(follower.level(), 0.0);
    }

    #[test]
    fn peak_follower_setters_change_the_times() {
        let mut follower = PeakFollower::new(TIME_MS, TIME_MS, SAMPLE_RATE);
        follower.set_attack_ms(0.0);
        follower.set_release_ms(0.0);
        assert_eq!(follower.process(0.7), 0.7);
        assert_eq!(follower.process(0.2), 0.2);
        follower.set_sample_rate(SAMPLE_RATE / 2.0);
    }

    #[test]
    fn rms_detector_of_a_step_follows_the_mean_square() {
        let mut detector = RmsDetector::new(TIME_MS, SAMPLE_RATE);
        let mut rms = 0.0;
        for _ in 0..TIME_FRAMES {
            rms = detector.process(1.0);
        }
        assert!((detector.mean_square() - ONE_TIME_CONSTANT_RISE).abs() < TOLERANCE);
        assert!((rms - ONE_TIME_CONSTANT_RISE.sqrt()).abs() < TOLERANCE);
    }

    #[test]
    fn rms_detector_of_a_sine_settles_at_amplitude_over_root_two() {
        let mut detector = RmsDetector::new(TIME_MS, SAMPLE_RATE);
        let sine = test_support::sine(SAMPLE_RATE as usize, 1.0, 1_000.0, SAMPLE_RATE);
        let mut rms = 0.0;
        for sample in sine {
            rms = detector.process(sample);
        }
        assert!((rms - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01);
    }

    #[test]
    fn rms_detector_survives_extreme_input_and_decays_cleanly() {
        let mut detector = RmsDetector::new(2.0, SAMPLE_RATE);
        assert!(detector.process(f32::MAX).is_finite());
        assert!(detector.process(f32::NAN).is_finite());
        detector.set_time_ms(1.0);
        detector.set_sample_rate(SAMPLE_RATE);
        for _ in 0..SAMPLE_RATE as usize {
            detector.process(0.0);
        }
        assert_eq!(detector.mean_square(), 0.0);
        detector.process(1.0);
        detector.reset();
        assert_eq!(detector.mean_square(), 0.0);
    }

    #[test]
    fn linked_level_is_the_larger_channel_magnitude() {
        assert_eq!(linked_level(0.2, -0.5), 0.5);
        assert_eq!(linked_level(-0.9, 0.1), 0.9);
        assert_eq!(linked_level(-0.3, 0.0), 0.3);
        assert_eq!(linked_level(f32::NAN, 0.1), 0.1);
    }

    #[test]
    fn gain_to_reduction_is_positive_for_attenuation_only() {
        assert_eq!(gain_to_reduction_db(1.0), 0.0);
        assert_eq!(gain_to_reduction_db(2.0), 0.0);
        assert!((gain_to_reduction_db(0.5) - 6.0206).abs() < 1.0e-3);
    }

    #[test]
    fn flush_denormal_zeroes_tiny_values_only() {
        assert_eq!(flush_denormal(1.0e-35), 0.0);
        assert_eq!(flush_denormal(-1.0e-35), 0.0);
        assert_eq!(flush_denormal(1.0e-6), 1.0e-6);
    }
}
