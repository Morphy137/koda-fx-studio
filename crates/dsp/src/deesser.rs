//! De-esser: frequency-selective compression of sibilance (split-band).
//!
//! # Split
//! The input is split into a **sibilance band** and its **complement**:
//!
//! ```text
//! band = bandpass(x)          (RBJ band-pass, 0 dB peak gain, Q = SIBILANCE_BAND_Q)
//! rest = x - band             (everything else; a notch around the centre)
//! ```
//!
//! The pair is the classic complementary split built from a second-order
//! all-pass `A`: `band = (x - A(x)) / 2` is exactly the band-pass and
//! `rest = (x + A(x)) / 2` is its mirror image. Gain reduction `g` (linear,
//! `<= 1`) is applied to the band only, so the output is
//!
//! ```text
//! out = rest + g * band = x - (1 - g) * band
//! ```
//!
//! The band-pass has **zero phase at its centre**, so at the centre frequency
//! the output amplitude is exactly `g` times the input: a reduction of `R` dB
//! is delivered as `R` dB (a conventional high-pass split cannot do that: its
//! high band lags in phase near the crossover, which caps the achievable
//! reduction there and dips the mid range while it works). Away from the centre
//! the band fades out smoothly (second order, about -4.5 dB one octave away at
//! `Q = 1`), so low and mid frequencies are left alone: a 300 Hz tone sees less
//! than 0.01 dB of change even at the full 24 dB of range.
//!
//! # Transparency
//! `band + rest` equals the input to within one `f32` rounding (measured worst
//! case over 10 s of full-scale noise: `6e-8`, i.e. 2^-24; asserted below `2e-7`
//! by `reconstruction_error_stays_within_two_f32_roundings`). While the reduction is zero the
//! processor writes `x - 0 * band`, which is **bit-exact**: with no sibilance
//! above the threshold, `ratio = 1` or `range_db = 0`, the output is identical
//! to the input, bit for bit.
//!
//! # Detector
//! The sidechain is the band signal itself (the same band-pass; no second
//! filter). Its stereo-linked magnitude goes through a short peak hold
//! (instant attack, 2 ms release), is converted to dBFS and run through a
//! hard-knee gain computer, `reduction = min((level - threshold) * (1 - 1/ratio),
//! range_db)`, whose result is smoothed in the dB domain by a branching
//! [`PeakFollower`] (fast attack, medium release). The smoothed reduction is
//! published in positive dB through [`DeEsserParams::gain_reduction_db`].
//! Reductions below [`REDUCTION_FLOOR_DB`] count as zero so release tails end in
//! the exact pass-through above.
//!
//! # Tuning aid
//! With [`DeEsserParams::listen`] set, the output is the detected sibilance band
//! only (no reduction applied; the meter keeps running).
//!
//! # Parameter changes
//! The centre frequency glides in the log domain over [`PARAMETER_RAMP_SECONDS`];
//! the filter is redesigned once per control period of
//! [`CONTROL_INTERVAL_FRAMES`] frames (counted across blocks, so the output does
//! not depend on the block size). All other settings are read at the same
//! boundaries; the reduction itself is smoothed by the attack/release followers.
//! Toggling `listen` switches immediately (it is a monitoring mode, not an effect
//! setting).
//!
//! The processor adds no latency.

use crate::biquad::{Biquad, BiquadCoefficients};
use crate::envelope::{PeakFollower, linked_level};
use crate::gain::{db_to_linear, linear_to_db};
use crate::param::{AtomicF32, BoolParam, FloatParam};
use crate::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use crate::smoothing::SmoothedValue;
use std::sync::Arc;

/// Lowest centre frequency of the sibilance band in hertz.
pub const FREQUENCY_MIN_HZ: f32 = 3_000.0;
/// Highest centre frequency of the sibilance band in hertz.
pub const FREQUENCY_MAX_HZ: f32 = 12_000.0;
/// Default centre frequency in hertz.
pub const FREQUENCY_DEFAULT_HZ: f32 = 6_500.0;
/// Lowest threshold in dBFS.
pub const THRESHOLD_MIN_DB: f32 = -60.0;
/// Default threshold in dBFS.
pub const THRESHOLD_DEFAULT_DB: f32 = -30.0;
/// Lowest ratio (no reduction).
pub const RATIO_MIN: f32 = 1.0;
/// Highest ratio.
pub const RATIO_MAX: f32 = 10.0;
/// Default ratio.
pub const RATIO_DEFAULT: f32 = 4.0;
/// Largest `range_db`: the cap on the gain reduction, in dB.
pub const RANGE_MAX_DB: f32 = 24.0;
/// Default range in dB.
pub const RANGE_DEFAULT_DB: f32 = 12.0;
/// Shortest attack in milliseconds.
pub const ATTACK_MIN_MS: f32 = 0.1;
/// Longest attack in milliseconds.
pub const ATTACK_MAX_MS: f32 = 20.0;
/// Default attack in milliseconds.
pub const ATTACK_DEFAULT_MS: f32 = 1.0;
/// Shortest release in milliseconds.
pub const RELEASE_MIN_MS: f32 = 10.0;
/// Longest release in milliseconds.
pub const RELEASE_MAX_MS: f32 = 500.0;
/// Default release in milliseconds.
pub const RELEASE_DEFAULT_MS: f32 = 60.0;
/// Quality factor of the sibilance band-pass: `1.0` is wide enough to cover the
/// usual 4 to 9 kHz sibilance region around a 6.5 kHz centre (about -4.5 dB one
/// octave away from the centre).
pub const SIBILANCE_BAND_Q: f32 = 1.0;
/// Frames between parameter reads and filter redesigns.
pub const CONTROL_INTERVAL_FRAMES: usize = 32;
/// Time the centre frequency takes to glide to a new value, in seconds.
pub const PARAMETER_RAMP_SECONDS: f32 = 0.020;
/// Gain reductions below this many dB are treated as exactly zero.
pub const REDUCTION_FLOOR_DB: f32 = 1.0e-5;

/// Release of the peak hold on the rectified band, in milliseconds. Without it the
/// detector would follow every zero crossing of the waveform and settle a few
/// tenths of a dB below the true peak; the attack stays instantaneous.
const LEVEL_HOLD_RELEASE_MS: f32 = 2.0;
/// Sample rate assumed until `prepare` is called, in hertz.
const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;

/// Lock-free control and metering handle of a [`DeEsser`].
///
/// Cloneable; all clones share the same values.
#[derive(Debug, Clone)]
pub struct DeEsserParams {
    /// Centre of the sibilance band, hertz, `3000..=12000`, default `6500`.
    pub frequency_hz: FloatParam,
    /// Band level above which reduction starts, dBFS, `-60..=0`, default `-30`.
    pub threshold_db: FloatParam,
    /// Reduction ratio `1..=10` (`ratio:1`), default `4`.
    pub ratio: FloatParam,
    /// Maximum gain reduction in dB, `0..=24`, default `12`.
    pub range_db: FloatParam,
    /// Attack time constant, `0.1..=20` ms, default `1`.
    pub attack_ms: FloatParam,
    /// Release time constant, `10..=500` ms, default `60`.
    pub release_ms: FloatParam,
    /// Output only the detected sibilance band, for tuning by ear (default off).
    pub listen: BoolParam,
    gain_reduction_db: Arc<AtomicF32>,
}

impl DeEsserParams {
    /// Creates the parameter set with the documented defaults. Allocates.
    pub fn new() -> Self {
        Self {
            frequency_hz: FloatParam::new(FREQUENCY_DEFAULT_HZ, FREQUENCY_MIN_HZ, FREQUENCY_MAX_HZ),
            threshold_db: FloatParam::new(THRESHOLD_DEFAULT_DB, THRESHOLD_MIN_DB, 0.0),
            ratio: FloatParam::new(RATIO_DEFAULT, RATIO_MIN, RATIO_MAX),
            range_db: FloatParam::new(RANGE_DEFAULT_DB, 0.0, RANGE_MAX_DB),
            attack_ms: FloatParam::new(ATTACK_DEFAULT_MS, ATTACK_MIN_MS, ATTACK_MAX_MS),
            release_ms: FloatParam::new(RELEASE_DEFAULT_MS, RELEASE_MIN_MS, RELEASE_MAX_MS),
            listen: BoolParam::new(false),
            gain_reduction_db: Arc::new(AtomicF32::new(0.0)),
        }
    }

    /// Gain reduction in dB (`>= 0`; 0 means no de-essing): the largest value
    /// reached during the last processed block, for the UI meter.
    pub fn gain_reduction_db(&self) -> f32 {
        self.gain_reduction_db.load()
    }
}

impl Default for DeEsserParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Static hard-knee reduction curve in the log domain.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ReductionCurve {
    threshold_db: f32,
    slope: f32,
    range_db: f32,
}

impl ReductionCurve {
    fn new(threshold_db: f32, ratio: f32, range_db: f32) -> Self {
        Self {
            threshold_db,
            slope: 1.0 - 1.0 / ratio.max(RATIO_MIN),
            range_db: range_db.max(0.0),
        }
    }

    /// Wanted reduction in dB (`0..=range_db`) for a band level in dBFS.
    #[inline]
    fn reduction_db(&self, level_db: f32) -> f32 {
        ((level_db - self.threshold_db).max(0.0) * self.slope).min(self.range_db)
    }
}

/// Split-band de-esser. See the module documentation.
///
/// Stereo-linked, works on 1 or 2 channels at any block size.
#[derive(Debug)]
pub struct DeEsser {
    params: DeEsserParams,
    sample_rate: f32,
    bands: [Biquad; MAX_CHANNELS],
    /// Natural logarithm of the centre frequency in hertz.
    log_frequency: SmoothedValue,
    /// Rectified-band peak hold: bridges the gaps between waveform peaks.
    level_hold: PeakFollower,
    follower: PeakFollower,
    curve: ReductionCurve,
    listen: bool,
    control_position: usize,
    cached_reduction_db: f32,
    cached_band_share: f32,
}

impl DeEsser {
    /// Creates a de-esser with default parameters, prepared for 48 kHz.
    /// Allocates.
    pub fn new() -> Self {
        Self::with_params(DeEsserParams::new())
    }

    /// Creates a de-esser controlled by an existing parameter set.
    pub fn with_params(params: DeEsserParams) -> Self {
        let mut de_esser = Self {
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            bands: [Biquad::default(); MAX_CHANNELS],
            log_frequency: SmoothedValue::new(
                params.frequency_hz.get().ln(),
                PARAMETER_RAMP_SECONDS,
            ),
            level_hold: PeakFollower::new(0.0, LEVEL_HOLD_RELEASE_MS, DEFAULT_SAMPLE_RATE_HZ),
            follower: PeakFollower::new(
                params.attack_ms.get(),
                params.release_ms.get(),
                DEFAULT_SAMPLE_RATE_HZ,
            ),
            curve: ReductionCurve::new(
                params.threshold_db.get(),
                params.ratio.get(),
                params.range_db.get(),
            ),
            listen: params.listen.get(),
            control_position: 0,
            cached_reduction_db: 0.0,
            cached_band_share: 0.0,
            params,
        };
        de_esser.snap_band_filters();
        de_esser
    }

    /// Handle to the parameters and the gain-reduction meter.
    pub fn params(&self) -> DeEsserParams {
        self.params.clone()
    }

    fn design_band(&self) -> BiquadCoefficients {
        BiquadCoefficients::band_pass(
            self.sample_rate,
            self.log_frequency.current().exp(),
            SIBILANCE_BAND_Q,
        )
    }

    fn apply_band_design(&mut self) {
        let coefficients = self.design_band();
        for band in &mut self.bands {
            band.set_coefficients(coefficients);
        }
    }

    /// Jumps to the current parameter values (used by `prepare`).
    fn snap_band_filters(&mut self) {
        self.log_frequency
            .set_target(self.params.frequency_hz.get().ln());
        self.log_frequency.snap_to_target();
        self.apply_band_design();
    }

    /// Reads every parameter; advances the frequency glide and redesigns the
    /// band-pass while it moves. Called once per control period.
    fn begin_control_period(&mut self) {
        let params = &self.params;
        self.curve = ReductionCurve::new(
            params.threshold_db.get(),
            params.ratio.get(),
            params.range_db.get(),
        );
        self.follower.set_attack_ms(params.attack_ms.get());
        self.follower.set_release_ms(params.release_ms.get());
        self.listen = params.listen.get();
        self.log_frequency
            .set_target(params.frequency_hz.get().ln());
        if self.log_frequency.is_smoothing() {
            self.log_frequency.skip(CONTROL_INTERVAL_FRAMES);
            self.apply_band_design();
        }
    }

    /// Share of the band that is removed for a reduction in dB: `1 - g`.
    #[inline]
    fn band_share_removed(&mut self, reduction_db: f32) -> f32 {
        if reduction_db <= 0.0 {
            return 0.0;
        }
        if reduction_db != self.cached_reduction_db {
            self.cached_reduction_db = reduction_db;
            self.cached_band_share = 1.0 - db_to_linear(-reduction_db);
        }
        self.cached_band_share
    }

    /// Runs `frames` frames starting at `start`; returns the largest reduction.
    fn process_run(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        start: usize,
        frames: usize,
    ) -> f32 {
        let mut max_reduction_db = 0.0_f32;
        for index in start..start + frames {
            let Some(left_sample) = left.get_mut(index) else {
                break;
            };
            let left_band = self.bands[0].process_sample(finite_or_zero(*left_sample));
            let right_sample = right.get_mut(index);
            let right_input = right_sample.as_ref().map(|sample| **sample);
            let right_band = right_input.map_or(0.0, |input| {
                self.bands[1].process_sample(finite_or_zero(input))
            });
            let held_level = self.level_hold.process(linked_level(left_band, right_band));
            let level_db = linear_to_db(held_level);
            let smoothed_db = self.follower.process(self.curve.reduction_db(level_db));
            let reduction_db = if smoothed_db < REDUCTION_FLOOR_DB {
                0.0
            } else {
                smoothed_db
            };
            max_reduction_db = max_reduction_db.max(reduction_db);
            let removed = self.band_share_removed(reduction_db);
            *left_sample = self.output_sample(*left_sample, left_band, removed);
            if let (Some(sample), Some(input)) = (right_sample, right_input) {
                *sample = self.output_sample(input, right_band, removed);
            }
        }
        max_reduction_db
    }

    #[inline]
    fn output_sample(&self, input: f32, band: f32, removed: f32) -> f32 {
        if self.listen {
            band
        } else {
            input - removed * band
        }
    }
}

impl Default for DeEsser {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
fn finite_or_zero(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

impl Processor for DeEsser {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = spec.sample_rate;
        self.level_hold.set_sample_rate(spec.sample_rate);
        self.follower.set_sample_rate(spec.sample_rate);
        self.log_frequency.prepare(spec.sample_rate);
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        let frames = buffer.frames();
        let (left, right) = buffer.split_stereo_mut();
        let mut done = 0;
        let mut max_reduction_db = 0.0_f32;
        while done < frames {
            if self.control_position == 0 {
                self.begin_control_period();
            }
            let run = (CONTROL_INTERVAL_FRAMES - self.control_position).min(frames - done);
            max_reduction_db = max_reduction_db.max(self.process_run(left, right, done, run));
            self.control_position = (self.control_position + run) % CONTROL_INTERVAL_FRAMES;
            done += run;
        }
        self.params.gain_reduction_db.store(max_reduction_db);
    }

    fn reset(&mut self) {
        for band in &mut self.bands {
            band.reset();
        }
        self.level_hold.reset();
        self.follower.reset();
        self.control_position = 0;
        self.cached_reduction_db = 0.0;
        self.cached_band_share = 0.0;
        self.curve = ReductionCurve::new(
            self.params.threshold_db.get(),
            self.params.ratio.get(),
            self.params.range_db.get(),
        );
        self.listen = self.params.listen.get();
        self.snap_band_filters();
        self.params.gain_reduction_db.store(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::test_support::{
        MAX_BLOCK_FRAMES, Noise, SAMPLE_RATE, max_difference, run_blocks, sine, spec,
    };
    use std::f32::consts::TAU;

    const SECOND: usize = SAMPLE_RATE as usize;
    /// Frames averaged for steady-state measurements (whole cycles of every test tone).
    const MEASURE_FRAMES: usize = 4_800;
    const SIBILANT_HZ: f32 = 7_000.0;
    const LOW_HZ: f32 = 300.0;
    const TONE_AMPLITUDE: f32 = 0.1;
    const TOLERANCE_DB: f32 = 0.3;

    fn prepared(channels: usize, sample_rate: f32) -> DeEsser {
        let mut de_esser = DeEsser::new();
        de_esser.params().frequency_hz.set(SIBILANT_HZ);
        de_esser.prepare(&spec(channels, sample_rate));
        de_esser
    }

    fn mono(samples: Vec<f32>) -> Vec<Vec<f32>> {
        vec![samples]
    }

    fn rms(signal: &[f32]) -> f32 {
        let power: f64 = signal.iter().map(|s| f64::from(*s).powi(2)).sum();
        (power / signal.len() as f64).sqrt() as f32
    }

    fn to_db(ratio: f32) -> f32 {
        20.0 * ratio.max(1e-12).log10()
    }

    /// Amplitude of the component at `frequency_hz` over `signal` (whole cycles).
    fn component_amplitude(signal: &[f32], frequency_hz: f32, sample_rate: f32) -> f32 {
        let (mut sin_sum, mut cos_sum) = (0.0_f64, 0.0_f64);
        for (n, sample) in signal.iter().enumerate() {
            let phase =
                f64::from(TAU) * f64::from(frequency_hz) * n as f64 / f64::from(sample_rate);
            sin_sum += f64::from(*sample) * phase.sin();
            cos_sum += f64::from(*sample) * phase.cos();
        }
        (2.0 * (sin_sum.powi(2) + cos_sum.powi(2)).sqrt() / signal.len() as f64) as f32
    }

    /// Level change in dB of the last [`MEASURE_FRAMES`] of `output` against `input`.
    fn settled_change_db(input: &[f32], output: &[f32]) -> f32 {
        let tail = input.len() - MEASURE_FRAMES;
        to_db(rms(&output[tail..]) / rms(&input[tail..]))
    }

    fn steady_tone_change_db(frequency_hz: f32, amplitude: f32, de_esser: &mut DeEsser) -> f32 {
        let input = sine(SECOND / 2, amplitude, frequency_hz, SAMPLE_RATE);
        let output = run_blocks(de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
        settled_change_db(&input, &output[0])
    }

    #[test]
    fn defaults_and_ranges_match_the_documentation() {
        let params = DeEsserParams::new();
        assert_eq!(params.frequency_hz.get(), 6_500.0);
        assert_eq!(params.threshold_db.get(), -30.0);
        assert_eq!(params.ratio.get(), 4.0);
        assert_eq!(params.range_db.get(), 12.0);
        assert_eq!(params.attack_ms.get(), 1.0);
        assert_eq!(params.release_ms.get(), 60.0);
        assert!(!params.listen.get());
        params.frequency_hz.set(100_000.0);
        params.threshold_db.set(-100.0);
        params.ratio.set(0.1);
        params.range_db.set(99.0);
        assert_eq!(params.frequency_hz.get(), 12_000.0);
        assert_eq!(params.threshold_db.get(), -60.0);
        assert_eq!(params.ratio.get(), 1.0);
        assert_eq!(params.range_db.get(), 24.0);
        assert_eq!(DeEsser::new().latency_frames(), 0);
    }

    #[test]
    fn a_sibilant_tone_is_reduced_by_the_expected_amount() {
        // -20 dBFS peak against a -30 dB threshold at ratio 4:1: the band passes
        // the centre frequency at 0 dB, so the reduction is 10 * (1 - 1/4) = 7.5 dB.
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let change = steady_tone_change_db(SIBILANT_HZ, TONE_AMPLITUDE, &mut de_esser);
        assert!(
            (change + 7.5).abs() < TOLERANCE_DB,
            "changed by {change} dB"
        );
        let published = de_esser.params().gain_reduction_db();
        assert!((published - 7.5).abs() < TOLERANCE_DB, "meter {published}");
    }

    #[test]
    fn a_low_tone_at_the_same_level_is_left_untouched() {
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let input = sine(SECOND / 2, TONE_AMPLITUDE, LOW_HZ, SAMPLE_RATE);
        let output = run_blocks(&mut de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
        assert_eq!(max_difference(&input, &output[0]), 0.0);
        assert_eq!(de_esser.params().gain_reduction_db(), 0.0);
    }

    #[test]
    fn low_frequencies_are_unchanged_while_sibilance_is_being_reduced() {
        const LOW_AMPLITUDE: f32 = 0.3;
        let mut de_esser = prepared(1, SAMPLE_RATE);
        de_esser.params().range_db.set(RANGE_MAX_DB);
        let input: Vec<f32> = sine(SECOND / 2, LOW_AMPLITUDE, LOW_HZ, SAMPLE_RATE)
            .iter()
            .zip(sine(SECOND / 2, 0.3, SIBILANT_HZ, SAMPLE_RATE))
            .map(|(low, high)| low + high)
            .collect();
        let output = run_blocks(&mut de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
        let tail = input.len() - MEASURE_FRAMES;
        let low_change = to_db(
            component_amplitude(&output[0][tail..], LOW_HZ, SAMPLE_RATE)
                / component_amplitude(&input[tail..], LOW_HZ, SAMPLE_RATE),
        );
        let high_change = to_db(
            component_amplitude(&output[0][tail..], SIBILANT_HZ, SAMPLE_RATE)
                / component_amplitude(&input[tail..], SIBILANT_HZ, SAMPLE_RATE),
        );
        assert!(low_change.abs() < 0.01, "300 Hz changed by {low_change} dB");
        assert!(high_change < -10.0, "7 kHz changed by {high_change} dB");
    }

    #[test]
    fn reduction_is_capped_by_the_range() {
        for range_db in [3.0, 6.0, 12.0] {
            let mut de_esser = prepared(1, SAMPLE_RATE);
            let params = de_esser.params();
            params.threshold_db.set(THRESHOLD_MIN_DB);
            params.ratio.set(RATIO_MAX);
            params.range_db.set(range_db);
            let change = steady_tone_change_db(SIBILANT_HZ, 0.5, &mut de_esser);
            assert!(
                (change + range_db).abs() < TOLERANCE_DB,
                "range {range_db}: changed by {change} dB"
            );
            assert!(params.gain_reduction_db() <= range_db + 1.0e-3);
        }
    }

    #[test]
    fn zero_range_or_unity_ratio_is_bit_exact() {
        let loud = sine(SECOND / 4, 0.5, SIBILANT_HZ, SAMPLE_RATE);
        for configure in [
            (|params: &DeEsserParams| params.range_db.set(0.0)) as fn(&DeEsserParams),
            |params| params.ratio.set(RATIO_MIN),
            |params| params.threshold_db.set(0.0),
        ] {
            let mut de_esser = prepared(1, SAMPLE_RATE);
            configure(&de_esser.params());
            let output = run_blocks(&mut de_esser, &mono(loud.clone()), MAX_BLOCK_FRAMES);
            assert!(
                loud.iter()
                    .zip(&output[0])
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            );
        }
    }

    #[test]
    fn idle_path_below_the_threshold_is_bit_exact() {
        let mut de_esser = prepared(2, SAMPLE_RATE);
        let mut noise = Noise::new(7);
        let input = vec![
            noise.samples(SECOND / 2, 0.01),
            noise.samples(SECOND / 2, 0.01),
        ];
        let output = run_blocks(&mut de_esser, &input, MAX_BLOCK_FRAMES);
        for (channel, samples) in input.iter().enumerate() {
            assert!(
                samples
                    .iter()
                    .zip(&output[channel])
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "channel {channel} changed"
            );
        }
    }

    #[test]
    fn reconstruction_error_stays_within_two_f32_roundings() {
        let mut band_filter = Biquad::new(BiquadCoefficients::band_pass(
            SAMPLE_RATE,
            FREQUENCY_DEFAULT_HZ,
            SIBILANCE_BAND_Q,
        ));
        let input = Noise::new(11).samples(SECOND, 1.0);
        let worst = input
            .iter()
            .map(|&sample| {
                let band = band_filter.process_sample(sample);
                ((sample - band) + band - sample).abs()
            })
            .fold(0.0_f32, f32::max);
        assert!(worst < 2.0e-7, "worst reconstruction error {worst}");
    }

    #[test]
    fn attack_follows_the_attack_time_constant() {
        const ATTACK_MS: f32 = 5.0;
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let params = de_esser.params();
        params.attack_ms.set(ATTACK_MS);
        let input = sine(SECOND / 4, TONE_AMPLITUDE, SIBILANT_HZ, SAMPLE_RATE);
        let mut buffer = AudioBuffer::new(1, 1);
        let mut reduction_at_attack_time = 0.0;
        let attack_frames = (ATTACK_MS * SAMPLE_RATE / 1_000.0) as usize;
        for (index, sample) in input.iter().enumerate() {
            buffer.channel_mut(0)[0] = *sample;
            de_esser.process(&mut buffer);
            if index + 1 == attack_frames {
                reduction_at_attack_time = params.gain_reduction_db();
            }
        }
        let settled = params.gain_reduction_db();
        let fraction = reduction_at_attack_time / settled;
        assert!(
            (0.5..=0.75).contains(&fraction),
            "reached {fraction} of the final reduction after one time constant"
        );
    }

    #[test]
    fn release_follows_the_release_time_constant() {
        const RELEASE_MS: f32 = 60.0;
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let params = de_esser.params();
        params.release_ms.set(RELEASE_MS);
        let tone = sine(SECOND / 4, TONE_AMPLITUDE, SIBILANT_HZ, SAMPLE_RATE);
        run_blocks(&mut de_esser, &mono(tone), MAX_BLOCK_FRAMES);
        let settled = params.gain_reduction_db();
        let release_frames = (RELEASE_MS * SAMPLE_RATE / 1_000.0) as usize;
        let mut buffer = AudioBuffer::new(1, 1);
        let mut reduction_at_release_time = 0.0;
        for index in 0..release_frames {
            buffer.channel_mut(0)[0] = 0.0;
            de_esser.process(&mut buffer);
            if index + 1 == release_frames {
                reduction_at_release_time = params.gain_reduction_db();
            }
        }
        let fraction = reduction_at_release_time / settled;
        assert!(
            (0.25..=0.5).contains(&fraction),
            "fell to {fraction} of the reduction after one release time"
        );
    }

    #[test]
    fn listen_outputs_only_the_sibilance_band_and_keeps_metering() {
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let params = de_esser.params();
        params.listen.set(true);
        let low_change = steady_tone_change_db(LOW_HZ, 0.3, &mut de_esser);
        assert!(
            low_change < -25.0,
            "300 Hz leaked through at {low_change} dB"
        );
        let mut de_esser = self::prepared(1, SAMPLE_RATE);
        let params = de_esser.params();
        params.listen.set(true);
        let high_change = steady_tone_change_db(SIBILANT_HZ, TONE_AMPLITUDE, &mut de_esser);
        assert!(
            high_change.abs() < 0.1,
            "band changed the level by {high_change} dB"
        );
        assert!(
            params.gain_reduction_db() > 5.0,
            "meter stopped in listen mode"
        );
    }

    #[test]
    fn band_is_centred_on_the_frequency_parameter() {
        let response = |centre: f32, probe: f32| {
            BiquadCoefficients::band_pass(SAMPLE_RATE, centre, SIBILANCE_BAND_Q)
                .magnitude_db(probe, SAMPLE_RATE)
        };
        for centre in [FREQUENCY_MIN_HZ, FREQUENCY_DEFAULT_HZ, FREQUENCY_MAX_HZ] {
            assert!(response(centre, centre).abs() < 0.01);
            assert!(response(centre, centre * 2.0) < -3.0);
            assert!(response(centre, centre / 2.0) < -3.0);
        }
    }

    #[test]
    fn frequency_parameter_moves_the_sensitive_band() {
        let mut de_esser = prepared(1, SAMPLE_RATE);
        de_esser.params().frequency_hz.set(4_000.0);
        // Let the glide finish: the first control period after the change starts it.
        run_blocks(
            &mut de_esser,
            &mono(vec![0.0; SECOND / 4]),
            MAX_BLOCK_FRAMES,
        );
        let at_old_centre = steady_tone_change_db(SIBILANT_HZ, TONE_AMPLITUDE, &mut de_esser);
        let at_new_centre = steady_tone_change_db(4_000.0, TONE_AMPLITUDE, &mut de_esser);
        assert!(
            at_new_centre < at_old_centre - 1.0,
            "{at_new_centre} vs {at_old_centre}"
        );
        assert!(
            (at_new_centre + 7.5).abs() < TOLERANCE_DB,
            "{at_new_centre}"
        );
    }

    #[test]
    fn frequency_sweeps_do_not_click() {
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let params = de_esser.params();
        let input = sine(SECOND, 0.2, 5_000.0, SAMPLE_RATE);
        let mut buffer = AudioBuffer::new(1, MAX_BLOCK_FRAMES);
        let mut previous = 0.0_f32;
        let mut largest_step = 0.0_f32;
        for (block_index, chunk) in input.chunks(MAX_BLOCK_FRAMES).enumerate() {
            params.frequency_hz.set(if block_index % 8 < 4 {
                3_500.0
            } else {
                11_000.0
            });
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            de_esser.process(&mut buffer);
            for sample in buffer.channel(0) {
                largest_step = largest_step.max((sample - previous).abs());
                previous = *sample;
            }
        }
        // The input itself steps by at most 0.2 * 2 pi * 5 kHz / 48 kHz = 0.13.
        assert!(largest_step < 0.2, "largest step {largest_step}");
    }

    #[test]
    fn stereo_channels_share_one_reduction() {
        let mut de_esser = prepared(2, SAMPLE_RATE);
        let loud = sine(SECOND / 2, 0.3, SIBILANT_HZ, SAMPLE_RATE);
        let quiet = sine(SECOND / 2, 0.01, SIBILANT_HZ, SAMPLE_RATE);
        let output = run_blocks(
            &mut de_esser,
            &[loud.clone(), quiet.clone()],
            MAX_BLOCK_FRAMES,
        );
        let loud_change = settled_change_db(&loud, &output[0]);
        let quiet_change = settled_change_db(&quiet, &output[1]);
        assert!(
            (loud_change - quiet_change).abs() < 0.05,
            "{loud_change} vs {quiet_change}"
        );
        assert!(quiet_change < -10.0);
    }

    #[test]
    fn identical_channels_match_mono_exactly() {
        let mut noise = Noise::new(3);
        let signal: Vec<f32> = noise
            .samples(SECOND / 2, 0.4)
            .iter()
            .zip(sine(SECOND / 2, 0.3, SIBILANT_HZ, SAMPLE_RATE))
            .map(|(a, b)| a + b)
            .collect();
        let mono_output = run_blocks(&mut prepared(1, SAMPLE_RATE), &mono(signal.clone()), 480);
        let stereo_output = run_blocks(
            &mut prepared(2, SAMPLE_RATE),
            &[signal.clone(), signal],
            480,
        );
        assert_eq!(mono_output[0], stereo_output[0]);
        assert_eq!(mono_output[0], stereo_output[1]);
    }

    #[test]
    fn output_is_independent_of_block_size() {
        let mut noise = Noise::new(5);
        let signal: Vec<f32> = noise
            .samples(SECOND, 0.2)
            .iter()
            .zip(sine(SECOND, 0.3, SIBILANT_HZ, SAMPLE_RATE))
            .enumerate()
            .map(|(n, (a, b))| a + if (n / 4_800) % 2 == 0 { b } else { 0.0 })
            .collect();
        let reference = run_blocks(&mut prepared(1, SAMPLE_RATE), &mono(signal.clone()), 480);
        for block in [1, 7, 33, 64, 480] {
            let output = run_blocks(&mut prepared(1, SAMPLE_RATE), &mono(signal.clone()), block);
            assert_eq!(
                max_difference(&reference[0], &output[0]),
                0.0,
                "block {block}"
            );
        }
    }

    #[test]
    fn other_sample_rates_reduce_by_the_same_amount() {
        for sample_rate in [44_100.0_f32, 96_000.0] {
            let mut de_esser = prepared(1, sample_rate);
            let frames = (sample_rate / 2.0) as usize;
            let input = sine(frames, TONE_AMPLITUDE, SIBILANT_HZ, sample_rate);
            let output = run_blocks(&mut de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
            let tail = frames - (sample_rate / 10.0) as usize;
            let change = to_db(rms(&output[0][tail..]) / rms(&input[tail..]));
            assert!(
                (change + 7.5).abs() < TOLERANCE_DB,
                "{sample_rate} Hz: {change} dB"
            );
        }
    }

    #[test]
    fn long_silence_leaves_no_denormals_and_exact_pass_through() {
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let burst = sine(SECOND / 4, 0.8, SIBILANT_HZ, SAMPLE_RATE);
        run_blocks(&mut de_esser, &mono(burst), MAX_BLOCK_FRAMES);
        let silence = vec![0.0_f32; 5 * SECOND];
        let output = run_blocks(&mut de_esser, &mono(silence), MAX_BLOCK_FRAMES);
        assert!(output[0].iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(output[0][4 * SECOND..].iter().all(|s| *s == 0.0));
        assert_eq!(de_esser.params().gain_reduction_db(), 0.0);
    }

    #[test]
    fn output_stays_finite_and_recovers_after_hostile_input() {
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let mut input = Noise::new(9).samples(4_096, 0.5);
        input[10] = f32::NAN;
        input[500] = f32::INFINITY;
        input[900] = f32::NEG_INFINITY;
        input[1_200] = 1.0e9;
        let output = run_blocks(&mut de_esser, &mono(input), MAX_BLOCK_FRAMES);
        let calm = Noise::new(10).samples(4_096, 0.1);
        let calm_output = run_blocks(&mut de_esser, &mono(calm), MAX_BLOCK_FRAMES);
        assert!(output[0][1_300..].iter().all(|s| s.is_finite()));
        assert!(calm_output[0].iter().all(|s| s.is_finite()));
    }

    #[test]
    fn extreme_settings_keep_the_output_finite() {
        let mut de_esser = prepared(2, SAMPLE_RATE);
        let params = de_esser.params();
        params.threshold_db.set(THRESHOLD_MIN_DB);
        params.ratio.set(RATIO_MAX);
        params.range_db.set(RANGE_MAX_DB);
        params.attack_ms.set(ATTACK_MIN_MS);
        params.release_ms.set(RELEASE_MIN_MS);
        let mut noise = Noise::new(13);
        let input = vec![
            noise.samples(SECOND / 2, 1.0),
            noise.samples(SECOND / 2, 1.0),
        ];
        let output = run_blocks(&mut de_esser, &input, MAX_BLOCK_FRAMES);
        assert!(output.iter().flatten().all(|s| s.is_finite()));
    }

    #[test]
    fn reset_restores_the_initial_behaviour_exactly() {
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let input = sine(SECOND / 4, 0.3, SIBILANT_HZ, SAMPLE_RATE);
        let first = run_blocks(&mut de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
        run_blocks(
            &mut de_esser,
            &mono(Noise::new(1).samples(SECOND / 4, 0.5)),
            100,
        );
        de_esser.reset();
        let second = run_blocks(&mut de_esser, &mono(input), MAX_BLOCK_FRAMES);
        assert_eq!(first, second);
    }

    #[test]
    fn oversized_and_empty_blocks_never_panic() {
        let mut de_esser = prepared(2, SAMPLE_RATE);
        let mut buffer = AudioBuffer::new(2, 2_000);
        for frames in [0, 1, 31, 32, 33, 2_000] {
            buffer.set_frames(frames);
            buffer.channel_mut(0).fill(0.2);
            buffer.channel_mut(1).fill(0.2);
            de_esser.process(&mut buffer);
        }
    }

    /// Prints measured figures; run with `--ignored --nocapture`.
    #[test]
    #[ignore = "prints figures for the report"]
    fn print_measured_figures() {
        let mut band_filter = Biquad::new(BiquadCoefficients::band_pass(
            SAMPLE_RATE,
            FREQUENCY_DEFAULT_HZ,
            SIBILANCE_BAND_Q,
        ));
        let input = Noise::new(11).samples(10 * SECOND, 1.0);
        let worst = input
            .iter()
            .map(|&sample| {
                let band = band_filter.process_sample(sample);
                ((sample - band) + band - sample).abs()
            })
            .fold(0.0_f32, f32::max);
        eprintln!("worst band + rest reconstruction error: {worst:e}");
        for range_db in [12.0, 24.0] {
            let mut de_esser = prepared(1, SAMPLE_RATE);
            let params = de_esser.params();
            params.range_db.set(range_db);
            params.threshold_db.set(THRESHOLD_MIN_DB);
            params.ratio.set(RATIO_MAX);
            let input: Vec<f32> = sine(SECOND / 2, 0.3, LOW_HZ, SAMPLE_RATE)
                .iter()
                .zip(sine(SECOND / 2, 0.3, SIBILANT_HZ, SAMPLE_RATE))
                .map(|(low, high)| low + high)
                .collect();
            let output = run_blocks(&mut de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
            let tail = input.len() - MEASURE_FRAMES;
            eprintln!(
                "range {range_db} dB: 300 Hz {:+.4} dB, 7 kHz {:+.2} dB",
                to_db(
                    component_amplitude(&output[0][tail..], LOW_HZ, SAMPLE_RATE)
                        / component_amplitude(&input[tail..], LOW_HZ, SAMPLE_RATE)
                ),
                to_db(
                    component_amplitude(&output[0][tail..], SIBILANT_HZ, SAMPLE_RATE)
                        / component_amplitude(&input[tail..], SIBILANT_HZ, SAMPLE_RATE)
                ),
            );
        }
    }
}
