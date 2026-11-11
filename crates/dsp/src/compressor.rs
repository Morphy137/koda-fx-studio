//! Feed-forward compressor with a soft knee.
//!
//! # Signal flow (per frame)
//! 1. Level: stereo-linked peak, the larger magnitude of the channels, in dBFS.
//! 2. Gain computer (log domain, [`GainComputer`]): static curve with the
//!    standard quadratic soft knee, giving the wanted gain reduction in dB.
//! 3. Smoothing: a *smooth branching peak detector* on the gain reduction (in
//!    dB). When the wanted reduction rises, the attack coefficient is used,
//!    otherwise the release coefficient, so attack and release each reach 63 %
//!    of a step after their time constant ([`PeakFollower`]).
//! 4. Gain stage: `wet = 10^(-reduction/20) * makeup`; the output is
//!    `dry * ((1 - mix) + mix * wet)` (parallel compression).
//!
//! # Knee
//! With `over = level - threshold`, `slope = 1 - 1/ratio` and knee width `W`:
//! reduction is `0` for `over <= -W/2`, `slope * (over + W/2)^2 / (2 W)` for
//! `|over| < W/2`, and `slope * over` above (`W = 0` is a hard knee).
//!
//! # Exactness
//! With `ratio = 1` (or while the level is below the knee) the reduction is
//! exactly `0`, the gain computes to exactly `1.0`, and with `0 dB` makeup the
//! output is bit-identical to the input. A reduction smaller than
//! [`REDUCTION_FLOOR_DB`] counts as zero, which is what lets the release tail
//! end in exact pass-through instead of a long denormal-prone decay.
//!
//! Makeup and mix changes glide linearly over [`PARAMETER_RAMP_SECONDS`].

use crate::envelope::{PeakFollower, linked_level};
use crate::gain::{db_to_linear, linear_to_db};
use crate::param::{AtomicF32, BoolParam, FloatParam};
use crate::processor::{AudioBuffer, ProcessSpec, Processor};
use crate::smoothing::SmoothedValue;
use std::sync::Arc;

/// Lowest threshold in dBFS.
pub const THRESHOLD_MIN_DB: f32 = -60.0;
/// Default threshold in dBFS.
pub const THRESHOLD_DEFAULT_DB: f32 = -18.0;
/// Lowest ratio (no compression).
pub const RATIO_MIN: f32 = 1.0;
/// Highest ratio.
pub const RATIO_MAX: f32 = 20.0;
/// Default ratio.
pub const RATIO_DEFAULT: f32 = 3.0;
/// Widest soft knee in dB (range `0..=24`).
pub const KNEE_MAX_DB: f32 = 24.0;
/// Default knee in dB.
pub const KNEE_DEFAULT_DB: f32 = 6.0;
/// Attack range in milliseconds (`0.1..=100`).
pub const ATTACK_MIN_MS: f32 = 0.1;
/// Upper bound of the attack in milliseconds.
pub const ATTACK_MAX_MS: f32 = 100.0;
/// Default attack in milliseconds.
pub const ATTACK_DEFAULT_MS: f32 = 10.0;
/// Release range in milliseconds (`10..=1000`).
pub const RELEASE_MIN_MS: f32 = 10.0;
/// Upper bound of the release in milliseconds.
pub const RELEASE_MAX_MS: f32 = 1_000.0;
/// Default release in milliseconds.
pub const RELEASE_DEFAULT_MS: f32 = 120.0;
/// Largest makeup gain in dB (range `0..=24`).
pub const MAKEUP_MAX_DB: f32 = 24.0;
/// Level whose gain reduction the automatic makeup compensates, in dBFS.
///
/// Typical voice peaks sit around here; compensating up to 0 dBFS would
/// over-amplify. Tune by ear if the automatic makeup is too hot or too shy.
pub const AUTO_MAKEUP_REFERENCE_DB: f32 = -6.0;
/// Time makeup and mix take to glide to a new value, in seconds.
pub const PARAMETER_RAMP_SECONDS: f32 = 0.020;
/// Gain reductions below this many dB are treated as exactly zero.
pub const REDUCTION_FLOOR_DB: f32 = 1.0e-5;

const SAMPLE_RATE_DEFAULT_HZ: f32 = 48_000.0;

/// Lock-free control and metering handle of a [`Compressor`].
///
/// Cloneable; all clones share the same values.
#[derive(Debug, Clone)]
pub struct CompressorParams {
    /// Level above which compression starts, dBFS, `-60..=0`, default `-18`.
    pub threshold_db: FloatParam,
    /// Compression ratio `1..=20` (`ratio:1`), default `3`.
    pub ratio: FloatParam,
    /// Soft-knee width in dB, `0..=24`, default `6`.
    pub knee_db: FloatParam,
    /// Attack time constant, `0.1..=100` ms, default `10`.
    pub attack_ms: FloatParam,
    /// Release time constant, `10..=1000` ms, default `120`.
    pub release_ms: FloatParam,
    /// Manual makeup gain in dB, `0..=24`, default `0`.
    pub makeup_db: FloatParam,
    /// Replaces the manual makeup by [`auto_makeup_db`] when set (default off).
    pub auto_makeup: BoolParam,
    /// Dry/wet balance, `0` (dry) to `1` (fully compressed), default `1`.
    pub mix: FloatParam,
    gain_reduction_db: Arc<AtomicF32>,
}

impl CompressorParams {
    /// Creates the parameter set with the documented defaults. Allocates.
    pub fn new() -> Self {
        Self {
            threshold_db: FloatParam::new(THRESHOLD_DEFAULT_DB, THRESHOLD_MIN_DB, 0.0),
            ratio: FloatParam::new(RATIO_DEFAULT, RATIO_MIN, RATIO_MAX),
            knee_db: FloatParam::new(KNEE_DEFAULT_DB, 0.0, KNEE_MAX_DB),
            attack_ms: FloatParam::new(ATTACK_DEFAULT_MS, ATTACK_MIN_MS, ATTACK_MAX_MS),
            release_ms: FloatParam::new(RELEASE_DEFAULT_MS, RELEASE_MIN_MS, RELEASE_MAX_MS),
            makeup_db: FloatParam::new(0.0, 0.0, MAKEUP_MAX_DB),
            auto_makeup: BoolParam::new(false),
            mix: FloatParam::new(1.0, 0.0, 1.0),
            gain_reduction_db: Arc::new(AtomicF32::new(0.0)),
        }
    }

    /// Gain reduction in dB (`>= 0`; 0 means no compression), before makeup and
    /// mix. The largest value reached during the last processed block, for the
    /// UI's gain-reduction meter.
    pub fn gain_reduction_db(&self) -> f32 {
        self.gain_reduction_db.load()
    }
}

impl Default for CompressorParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Makeup gain in dB that compensates the reduction of a signal at
/// [`AUTO_MAKEUP_REFERENCE_DB`], limited to `0..=`[`MAKEUP_MAX_DB`].
pub fn auto_makeup_db(threshold_db: f32, ratio: f32) -> f32 {
    let slope = compression_slope(ratio);
    ((AUTO_MAKEUP_REFERENCE_DB - threshold_db).max(0.0) * slope).clamp(0.0, MAKEUP_MAX_DB)
}

/// `1 - 1/ratio`: dB of reduction per dB above the threshold.
fn compression_slope(ratio: f32) -> f32 {
    1.0 - 1.0 / ratio.max(RATIO_MIN)
}

/// Static soft-knee compression curve in the log domain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GainComputer {
    threshold_db: f32,
    slope: f32,
    knee_db: f32,
}

impl GainComputer {
    /// Curve for `threshold_db`, `ratio` (`>= 1`) and `knee_db` (`>= 0`).
    pub fn new(threshold_db: f32, ratio: f32, knee_db: f32) -> Self {
        Self {
            threshold_db,
            slope: compression_slope(ratio),
            knee_db: knee_db.max(0.0),
        }
    }

    /// Wanted gain reduction in dB (`>= 0`) for an input level in dBFS.
    #[inline]
    pub fn reduction_db(&self, level_db: f32) -> f32 {
        let over_db = level_db - self.threshold_db;
        let half_knee_db = 0.5 * self.knee_db;
        if over_db <= -half_knee_db {
            return 0.0;
        }
        if over_db < half_knee_db {
            let into_knee_db = over_db + half_knee_db;
            return self.slope * into_knee_db * into_knee_db / (2.0 * self.knee_db);
        }
        self.slope * over_db
    }
}

/// Feed-forward soft-knee compressor. See the module documentation.
///
/// Stereo-linked, works on 1 or 2 channels at any block size.
#[derive(Debug)]
pub struct Compressor {
    params: CompressorParams,
    follower: PeakFollower,
    makeup_gain: SmoothedValue,
    mix: SmoothedValue,
    cached_reduction_db: f32,
    cached_gain: f32,
}

impl Compressor {
    /// Creates a compressor with default parameters, prepared for 48 kHz.
    /// Allocates.
    pub fn new() -> Self {
        Self::with_params(CompressorParams::new())
    }

    /// Creates a compressor controlled by an existing parameter set.
    pub fn with_params(params: CompressorParams) -> Self {
        let makeup = db_to_linear(effective_makeup_db(&params));
        let mix = params.mix.get();
        let mut compressor = Self {
            follower: PeakFollower::new(
                params.attack_ms.get(),
                params.release_ms.get(),
                SAMPLE_RATE_DEFAULT_HZ,
            ),
            makeup_gain: SmoothedValue::new(makeup, PARAMETER_RAMP_SECONDS),
            mix: SmoothedValue::new(mix, PARAMETER_RAMP_SECONDS),
            cached_reduction_db: 0.0,
            cached_gain: 1.0,
            params,
        };
        compressor.reset();
        compressor
    }

    /// Handle to the parameters and the gain-reduction meter.
    pub fn params(&self) -> CompressorParams {
        self.params.clone()
    }

    /// Reads the parameters; returns the gain computer for this block.
    fn refresh_settings(&mut self) -> GainComputer {
        let params = &self.params;
        self.follower.set_attack_ms(params.attack_ms.get());
        self.follower.set_release_ms(params.release_ms.get());
        self.makeup_gain
            .set_target(db_to_linear(effective_makeup_db(params)));
        self.mix.set_target(params.mix.get());
        GainComputer::new(
            params.threshold_db.get(),
            params.ratio.get(),
            params.knee_db.get(),
        )
    }

    fn reduction_gain(&mut self, reduction_db: f32) -> f32 {
        if reduction_db <= 0.0 {
            return 1.0;
        }
        if reduction_db != self.cached_reduction_db {
            self.cached_reduction_db = reduction_db;
            self.cached_gain = db_to_linear(-reduction_db);
        }
        self.cached_gain
    }
}

impl Default for Compressor {
    fn default() -> Self {
        Self::new()
    }
}

fn effective_makeup_db(params: &CompressorParams) -> f32 {
    if params.auto_makeup.get() {
        auto_makeup_db(params.threshold_db.get(), params.ratio.get())
    } else {
        params.makeup_db.get()
    }
}

impl Processor for Compressor {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.follower.set_sample_rate(spec.sample_rate);
        self.makeup_gain.prepare(spec.sample_rate);
        self.mix.prepare(spec.sample_rate);
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        let computer = self.refresh_settings();
        let (left, right) = buffer.split_stereo_mut();
        let mut block_max_reduction_db = 0.0_f32;
        for (index, left_sample) in left.iter_mut().enumerate() {
            let right_input = right.get(index).copied().unwrap_or(0.0);
            let level_db = linear_to_db(linked_level(*left_sample, right_input));
            let smoothed_db = self.follower.process(computer.reduction_db(level_db));
            let reduction_db = if smoothed_db < REDUCTION_FLOOR_DB {
                0.0
            } else {
                smoothed_db
            };
            block_max_reduction_db = block_max_reduction_db.max(reduction_db);
            let wet_gain = self.reduction_gain(reduction_db) * self.makeup_gain.next();
            let mix = self.mix.next();
            let gain = (1.0 - mix) + mix * wet_gain;
            *left_sample *= gain;
            if let Some(right_sample) = right.get_mut(index) {
                *right_sample *= gain;
            }
        }
        self.params.gain_reduction_db.store(block_max_reduction_db);
    }

    fn reset(&mut self) {
        self.follower.reset();
        self.makeup_gain
            .set_target(db_to_linear(effective_makeup_db(&self.params)));
        self.makeup_gain.snap_to_target();
        self.mix.set_target(self.params.mix.get());
        self.mix.snap_to_target();
        self.cached_reduction_db = 0.0;
        self.cached_gain = 1.0;
        self.params.gain_reduction_db.store(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::test_support::{
        MAX_BLOCK_FRAMES, Noise, SAMPLE_RATE, max_difference, run_blocks, sine, spec,
    };

    const BLOCK: usize = 480;
    const ONE_SECOND: usize = SAMPLE_RATE as usize;
    const TOLERANCE_DB: f32 = 0.01;

    fn compressor(channels: usize) -> Compressor {
        let mut compressor = Compressor::new();
        compressor.prepare(&spec(channels, SAMPLE_RATE));
        compressor
    }

    fn mono(samples: Vec<f32>) -> Vec<Vec<f32>> {
        vec![samples]
    }

    fn constant(level_db: f32, frames: usize) -> Vec<Vec<f32>> {
        mono(vec![db_to_linear(level_db); frames])
    }

    /// Independent transcription of the textbook soft-knee output curve.
    fn expected_output_db(level: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
        let over = level - threshold;
        if 2.0 * over < -knee {
            level
        } else if 2.0 * over.abs() <= knee {
            level + (1.0 / ratio - 1.0) * (over + knee / 2.0).powi(2) / (2.0 * knee)
        } else {
            threshold + over / ratio
        }
    }

    #[test]
    fn defaults_and_ranges_follow_the_documentation() {
        let params = CompressorParams::new();
        assert_eq!(params.threshold_db.get(), -18.0);
        assert_eq!(params.ratio.get(), 3.0);
        assert_eq!(params.knee_db.get(), 6.0);
        assert_eq!(params.attack_ms.get(), 10.0);
        assert_eq!(params.release_ms.get(), 120.0);
        assert_eq!(params.makeup_db.get(), 0.0);
        assert!(!params.auto_makeup.get());
        assert_eq!(params.mix.get(), 1.0);
        params.threshold_db.set(5.0);
        params.ratio.set(100.0);
        params.knee_db.set(100.0);
        params.attack_ms.set(0.0);
        params.release_ms.set(1.0e6);
        params.makeup_db.set(60.0);
        params.mix.set(2.0);
        assert_eq!(params.threshold_db.get(), 0.0);
        assert_eq!(params.ratio.get(), 20.0);
        assert_eq!(params.knee_db.get(), 24.0);
        assert_eq!(params.attack_ms.get(), 0.1);
        assert_eq!(params.release_ms.get(), 1_000.0);
        assert_eq!(params.makeup_db.get(), 24.0);
        assert_eq!(params.mix.get(), 1.0);
    }

    #[test]
    fn gain_computer_matches_the_textbook_curve() {
        let (threshold, ratio, knee) = (-20.0, 4.0, 6.0);
        let computer = GainComputer::new(threshold, ratio, knee);
        for level in [
            -60.0, -30.0, -23.5, -23.0, -22.0, -20.0, -18.5, -17.0, -16.0, -5.0, 0.0,
        ] {
            let reduction = computer.reduction_db(level);
            let expected = level - expected_output_db(level, threshold, ratio, knee);
            assert!((reduction - expected).abs() < 1.0e-4, "level {level}");
        }
    }

    #[test]
    fn hard_knee_has_no_division_by_zero() {
        let computer = GainComputer::new(-20.0, 4.0, 0.0);
        assert_eq!(computer.reduction_db(-20.0), 0.0);
        assert!((computer.reduction_db(-10.0) - 7.5).abs() < 1.0e-5);
        assert!(computer.reduction_db(-20.000_001).is_finite());
    }

    #[test]
    fn static_curve_is_reproduced_by_the_processor() {
        let (threshold, ratio, knee) = (-20.0, 4.0, 6.0);
        for level in [-40.0, -22.0, -20.0, -17.5, -10.0, -3.0] {
            let mut compressor = compressor(1);
            let params = compressor.params();
            params.threshold_db.set(threshold);
            params.ratio.set(ratio);
            params.knee_db.set(knee);
            let output = run_blocks(&mut compressor, &constant(level, ONE_SECOND), BLOCK);
            let measured = *output[0].last().expect("output is not empty");
            let expected_db = expected_output_db(level, threshold, ratio, knee);
            assert!(
                (linear_to_db(measured) - expected_db).abs() < TOLERANCE_DB,
                "level {level} dB"
            );
        }
    }

    #[test]
    fn reported_gain_reduction_matches_the_applied_gain() {
        let mut compressor = compressor(1);
        let params = compressor.params();
        let input = constant(-6.0, ONE_SECOND);
        let output = run_blocks(&mut compressor, &input, BLOCK);
        let applied_db = linear_to_db(output[0][ONE_SECOND - 1] / input[0][0]);
        assert!(params.gain_reduction_db() > 3.0);
        assert!((params.gain_reduction_db() + applied_db).abs() < TOLERANCE_DB);
    }

    #[test]
    fn attack_reaches_63_percent_in_one_time_constant() {
        let mut compressor = compressor(1);
        let params = compressor.params();
        params.knee_db.set(0.0);
        params.attack_ms.set(10.0);
        let target_reduction = (-8.0 - params.threshold_db.get()) * compression_slope(3.0);
        run_blocks(&mut compressor, &constant(-8.0, 480), 480);
        let expected = target_reduction * (1.0 - (-1.0_f32).exp());
        assert!((params.gain_reduction_db() - expected).abs() < 0.01 * target_reduction);
    }

    #[test]
    fn release_falls_to_37_percent_in_one_time_constant() {
        let mut compressor = compressor(1);
        let params = compressor.params();
        params.knee_db.set(0.0);
        params.release_ms.set(120.0);
        run_blocks(&mut compressor, &constant(-8.0, 2 * ONE_SECOND), BLOCK);
        let steady = params.gain_reduction_db();
        let release_frames = 5_760;
        run_blocks(
            &mut compressor,
            &mono(vec![0.0; release_frames - 1]),
            release_frames,
        );
        run_blocks(&mut compressor, &mono(vec![0.0]), 1);
        let expected = steady * (-1.0_f32).exp();
        assert!((params.gain_reduction_db() - expected).abs() < 0.01 * steady);
    }

    #[test]
    fn manual_makeup_adds_gain() {
        let mut compressor = compressor(1);
        let params = compressor.params();
        params.makeup_db.set(6.0);
        let input = constant(-50.0, ONE_SECOND);
        let output = run_blocks(&mut compressor, &input, BLOCK);
        let gain_db = linear_to_db(output[0][ONE_SECOND - 1] / input[0][0]);
        assert!((gain_db - 6.0).abs() < TOLERANCE_DB);
    }

    #[test]
    fn auto_makeup_estimates_from_threshold_and_ratio() {
        assert!((auto_makeup_db(-18.0, 3.0) - 8.0).abs() < 1.0e-5);
        assert_eq!(auto_makeup_db(0.0, 20.0), 0.0);
        assert_eq!(auto_makeup_db(-18.0, 1.0), 0.0);
        assert_eq!(auto_makeup_db(-60.0, 20.0), MAKEUP_MAX_DB);

        let mut compressor = compressor(1);
        let params = compressor.params();
        params.auto_makeup.set(true);
        params.makeup_db.set(3.0);
        let input = constant(-50.0, ONE_SECOND);
        let output = run_blocks(&mut compressor, &input, BLOCK);
        let gain_db = linear_to_db(output[0][ONE_SECOND - 1] / input[0][0]);
        assert!(
            (gain_db - 8.0).abs() < TOLERANCE_DB,
            "manual value is ignored"
        );
    }

    #[test]
    fn mix_zero_is_the_dry_signal_and_half_mixes_linearly() {
        let tone = mono(sine(ONE_SECOND / 2, 0.8, 330.0, SAMPLE_RATE));
        let mut dry = compressor(1);
        dry.params().mix.set(0.0);
        dry.params().ratio.set(10.0);
        dry.reset();
        let dry_out = run_blocks(&mut dry, &tone, BLOCK);
        assert_eq!(dry_out, tone);
        assert!(dry.params().gain_reduction_db() > 3.0, "still metered");

        let input = constant(-6.0, ONE_SECOND);
        let mut wet = compressor(1);
        let wet_out = run_blocks(&mut wet, &input, BLOCK);
        let mut half = compressor(1);
        half.params().mix.set(0.5);
        half.reset();
        let half_out = run_blocks(&mut half, &input, BLOCK);
        let last = ONE_SECOND - 1;
        let expected = 0.5 * (input[0][last] + wet_out[0][last]);
        assert!((half_out[0][last] - expected).abs() < 1.0e-5);
    }

    #[test]
    fn ratio_one_is_bit_exact_pass_through() {
        let mut compressor = compressor(2);
        let params = compressor.params();
        params.ratio.set(1.0);
        params.threshold_db.set(-60.0);
        let mut noise = Noise::new(9);
        let input = vec![
            noise.samples(ONE_SECOND / 2, 0.9),
            noise.samples(ONE_SECOND / 2, 0.9),
        ];
        let output = run_blocks(&mut compressor, &input, BLOCK);
        assert_eq!(output, input);
        assert_eq!(params.gain_reduction_db(), 0.0);
    }

    #[test]
    fn signal_below_the_knee_is_bit_exact_pass_through() {
        let mut compressor = compressor(1);
        let input = mono(sine(ONE_SECOND / 2, 0.01, 440.0, SAMPLE_RATE));
        let output = run_blocks(&mut compressor, &input, BLOCK);
        assert_eq!(output, input);
    }

    #[test]
    fn stereo_channels_share_one_gain() {
        let mut compressor = compressor(2);
        let loud = sine(ONE_SECOND / 2, 0.9, 200.0, SAMPLE_RATE);
        let quiet: Vec<f32> = loud.iter().map(|sample| sample * 0.1).collect();
        let output = run_blocks(&mut compressor, &[loud.clone(), quiet.clone()], BLOCK);
        for index in (ONE_SECOND / 4..ONE_SECOND / 2).step_by(97) {
            if loud[index].abs() > 0.1 {
                let left_gain = output[0][index] / loud[index];
                let right_gain = output[1][index] / quiet[index];
                assert!((left_gain - right_gain).abs() < 1.0e-4);
                assert!(left_gain < 1.0);
            }
        }
    }

    #[test]
    fn mono_and_stereo_produce_the_same_channel_output() {
        let tone = sine(ONE_SECOND / 2, 0.8, 220.0, SAMPLE_RATE);
        let mono_out = run_blocks(&mut compressor(1), &mono(tone.clone()), BLOCK);
        let stereo_out = run_blocks(&mut compressor(2), &[tone.clone(), tone], BLOCK);
        assert_eq!(mono_out[0], stereo_out[0]);
        assert_eq!(stereo_out[0], stereo_out[1]);
    }

    #[test]
    fn output_is_independent_of_block_size() {
        let mut noise = Noise::new(21);
        let mut input = sine(ONE_SECOND / 4, 0.9, 300.0, SAMPLE_RATE);
        input.extend(noise.samples(ONE_SECOND / 4, 0.05));
        input.extend(noise.samples(ONE_SECOND / 4, 0.7));
        let input = mono(input);
        let reference = run_blocks(&mut compressor(1), &input, MAX_BLOCK_FRAMES);
        for block in [1, 7, 64, 480] {
            let output = run_blocks(&mut compressor(1), &input, block);
            assert!(
                max_difference(&reference[0], &output[0]) < 1.0e-6,
                "block {block}"
            );
        }
    }

    #[test]
    fn extreme_input_gives_finite_output() {
        let mut compressor = compressor(2);
        compressor.params().makeup_db.set(24.0);
        let mut noise = Noise::new(5);
        let loud: Vec<f32> = (0..ONE_SECOND / 4)
            .map(|_| 1.0e6 * noise.next_unit())
            .collect();
        let output = run_blocks(&mut compressor, &[loud.clone(), loud], BLOCK);
        assert!(output.iter().flatten().all(|sample| sample.is_finite()));
    }

    #[test]
    fn long_silence_leaves_no_denormal_state_and_exact_pass_through() {
        let mut compressor = compressor(1);
        run_blocks(&mut compressor, &constant(-3.0, ONE_SECOND / 4), BLOCK);
        let silence = mono(vec![0.0; BLOCK]);
        for _ in 0..(5 * ONE_SECOND / BLOCK) {
            run_blocks(&mut compressor, &silence, BLOCK);
        }
        let level = compressor.follower.level();
        assert!(level == 0.0 || level.is_normal());
        assert_eq!(compressor.params().gain_reduction_db(), 0.0);
        let tone = mono(sine(BLOCK, 0.005, 440.0, SAMPLE_RATE));
        assert_eq!(run_blocks(&mut compressor, &tone, BLOCK), tone);
    }

    #[test]
    fn reset_clears_the_envelope() {
        let mut compressor = compressor(1);
        run_blocks(&mut compressor, &constant(-3.0, ONE_SECOND / 4), BLOCK);
        assert!(compressor.follower.level() > 1.0);
        compressor.reset();
        assert_eq!(compressor.follower.level(), 0.0);
        assert_eq!(compressor.params().gain_reduction_db(), 0.0);
        let quiet = constant(-50.0, BLOCK);
        assert_eq!(run_blocks(&mut compressor, &quiet, BLOCK), quiet);
    }

    #[test]
    fn works_at_other_sample_rates() {
        for sample_rate in [44_100.0, 96_000.0] {
            let mut compressor = Compressor::new();
            compressor.prepare(&spec(1, sample_rate));
            let tone = mono(sine(sample_rate as usize, 0.9, 440.0, sample_rate));
            let output = run_blocks(&mut compressor, &tone, BLOCK);
            assert!(compressor.params().gain_reduction_db() > 3.0);
            assert!(output[0].iter().all(|sample| sample.is_finite()));
        }
    }
}
