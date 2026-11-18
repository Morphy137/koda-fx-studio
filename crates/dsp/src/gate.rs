//! Noise gate / downward expander with hysteresis, hold and "learn silence".
//!
//! # Signal flow
//! The detector is an RMS average ([`DETECTOR_RMS_MS`]) of the stereo-linked
//! level (larger magnitude of the channels), so both channels always share one
//! gain.
//!
//! # State machine
//! - Closed: opens when the detector level reaches `threshold_db`.
//! - Open: while the level stays at or above `threshold_db - hysteresis_db` the
//!   hold timer is re-armed. Once the level drops below that closing level the
//!   timer counts down `hold_ms`; the gate closes when it expires.
//!
//! # Gain
//! While open the gain is exactly 1 (bit-exact pass-through once the opening
//! ramp has finished). While closed the target attenuation is
//! `range` for a hard gate (`ratio >= 100`), or for a finite ratio the
//! downward-expander slope `(threshold - level) * (ratio - 1)` dB, never more
//! than `range`. The attenuation (in dB) glides towards its target with an
//! exponential ramp: `attack_ms` when the gain rises, `release_ms` when it
//! falls, so changes never click.
//!
//! # Learn silence
//! While [`NoiseGateParams::learn`] is set the gate passes audio and builds a
//! histogram of the detector level (0.5 dB bins, -100..0 dBFS, fixed array, no
//! allocation). When the flag is cleared the 95th percentile of that histogram
//! is taken as the noise floor (the percentile ignores the odd cough or click
//! during the learning window), published through
//! [`NoiseGateParams::learned_floor_db`], and `threshold_db` is set to
//! `floor + LEARN_MARGIN_DB`. Histogram resolution makes the floor accurate to
//! about 0.25 dB.
//!
//! A new gate (and a gate after `reset`) starts closed and fully attenuated.

use crate::envelope::{RmsDetector, TimeConstant, linked_level};
use crate::gain::{db_to_linear, linear_to_db};
use crate::param::{AtomicF32, BoolParam, FloatParam};
use crate::processor::{AudioBuffer, ProcessSpec, Processor};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Lowest threshold in dBFS.
pub const THRESHOLD_MIN_DB: f32 = -80.0;
/// Highest threshold in dBFS.
pub const THRESHOLD_MAX_DB: f32 = 0.0;
/// Default threshold in dBFS.
pub const THRESHOLD_DEFAULT_DB: f32 = -45.0;
/// Largest hysteresis in dB (range `0..=12`).
pub const HYSTERESIS_MAX_DB: f32 = 12.0;
/// Default hysteresis in dB.
pub const HYSTERESIS_DEFAULT_DB: f32 = 4.0;
/// Smallest ratio (no expansion).
pub const RATIO_MIN: f32 = 1.0;
/// Ratios at or above this value make a hard gate (maximum, `1..=100`).
pub const HARD_GATE_RATIO: f32 = 100.0;
/// Lowest range (maximum attenuation) in dB.
pub const RANGE_MIN_DB: f32 = -90.0;
/// Default range in dB.
pub const RANGE_DEFAULT_DB: f32 = -60.0;
/// Attack time range in milliseconds (`0.1..=100`).
pub const ATTACK_MIN_MS: f32 = 0.1;
/// Upper bound of the attack time in milliseconds.
pub const ATTACK_MAX_MS: f32 = 100.0;
/// Default attack time in milliseconds.
pub const ATTACK_DEFAULT_MS: f32 = 2.0;
/// Upper bound of the hold time in milliseconds (range `0..=1000`).
pub const HOLD_MAX_MS: f32 = 1_000.0;
/// Default hold time in milliseconds.
pub const HOLD_DEFAULT_MS: f32 = 150.0;
/// Release time range in milliseconds (`5..=2000`).
pub const RELEASE_MIN_MS: f32 = 5.0;
/// Upper bound of the release time in milliseconds.
pub const RELEASE_MAX_MS: f32 = 2_000.0;
/// Default release time in milliseconds.
pub const RELEASE_DEFAULT_MS: f32 = 200.0;

/// Averaging time of the RMS level detector in milliseconds.
pub const DETECTOR_RMS_MS: f32 = 5.0;
/// Margin added to the learned noise floor to propose a threshold, in dB.
pub const LEARN_MARGIN_DB: f32 = 7.0;
/// Percentile of the learned level distribution taken as the noise floor.
pub const LEARN_PERCENTILE: f64 = 0.95;

/// Lowest level the learning histogram resolves, in dBFS.
const HISTOGRAM_MIN_DB: f32 = -100.0;
/// Width of one histogram bin in dB.
const HISTOGRAM_BIN_DB: f32 = 0.5;
/// Number of histogram bins (covers `HISTOGRAM_MIN_DB` up to 0 dBFS).
const HISTOGRAM_BINS: usize = 200;

/// Attenuation below this (dB) while the target is 0 counts as fully open.
const OPEN_SNAP_DB: f32 = 1.0e-3;
const SAMPLE_RATE_DEFAULT_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;

/// Lock-free control and metering handle of a [`NoiseGate`].
///
/// Cloneable; all clones share the same values. The `FloatParam` / `BoolParam`
/// fields are written by the UI thread and read by the audio thread, the
/// meters are the other way round.
#[derive(Debug, Clone)]
pub struct NoiseGateParams {
    /// Opening level in dBFS, `-80..=0`, default `-45`.
    pub threshold_db: FloatParam,
    /// The gate closes at `threshold_db - hysteresis_db`; `0..=12` dB, default `4`.
    pub hysteresis_db: FloatParam,
    /// Expansion ratio below the threshold, `1..=100`; `>= 100` is a hard gate
    /// (default, `100`).
    pub ratio: FloatParam,
    /// Maximum attenuation in dB, `-90..=0`, default `-60`.
    pub range_db: FloatParam,
    /// Time to open (gain rising), `0.1..=100` ms, default `2`.
    pub attack_ms: FloatParam,
    /// Time the gate stays open after the level fell below the closing level,
    /// `0..=1000` ms, default `150`.
    pub hold_ms: FloatParam,
    /// Time to close (gain falling), `5..=2000` ms, default `200`.
    pub release_ms: FloatParam,
    /// Set by the UI while the user stays silent; cleared to apply the result.
    pub learn: BoolParam,
    gain_reduction_db: Arc<AtomicF32>,
    open: Arc<AtomicBool>,
    learned_floor_db: Arc<AtomicF32>,
    level_db: Arc<AtomicF32>,
}

impl NoiseGateParams {
    /// Creates the parameter set with the documented defaults. Allocates.
    pub fn new() -> Self {
        Self {
            threshold_db: FloatParam::new(THRESHOLD_DEFAULT_DB, THRESHOLD_MIN_DB, THRESHOLD_MAX_DB),
            hysteresis_db: FloatParam::new(HYSTERESIS_DEFAULT_DB, 0.0, HYSTERESIS_MAX_DB),
            ratio: FloatParam::new(HARD_GATE_RATIO, RATIO_MIN, HARD_GATE_RATIO),
            range_db: FloatParam::new(RANGE_DEFAULT_DB, RANGE_MIN_DB, 0.0),
            attack_ms: FloatParam::new(ATTACK_DEFAULT_MS, ATTACK_MIN_MS, ATTACK_MAX_MS),
            hold_ms: FloatParam::new(HOLD_DEFAULT_MS, 0.0, HOLD_MAX_MS),
            release_ms: FloatParam::new(RELEASE_DEFAULT_MS, RELEASE_MIN_MS, RELEASE_MAX_MS),
            learn: BoolParam::new(false),
            gain_reduction_db: Arc::new(AtomicF32::new(0.0)),
            open: Arc::new(AtomicBool::new(false)),
            learned_floor_db: Arc::new(AtomicF32::new(f32::NAN)),
            level_db: Arc::new(AtomicF32::new(crate::gain::SILENCE_DB)),
        }
    }

    /// Attenuation applied by the gate in dB (`>= 0`; 0 means fully open).
    /// The largest value reached during the last processed block.
    pub fn gain_reduction_db(&self) -> f32 {
        self.gain_reduction_db.load()
    }

    /// True if the gate was open at the end of the last processed block.
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }

    /// Noise floor measured by the last "learn silence" run, in dBFS, if any.
    pub fn learned_floor_db(&self) -> Option<f32> {
        let floor = self.learned_floor_db.load();
        if floor.is_nan() { None } else { Some(floor) }
    }

    /// Detector level (RMS, dBFS) at the end of the last processed block.
    pub fn level_db(&self) -> f32 {
        self.level_db.load()
    }
}

impl Default for NoiseGateParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Parameter values converted for the audio loop, computed once per block.
#[derive(Debug, Clone, Copy)]
struct GateSettings {
    open_linear: f32,
    close_linear: f32,
    threshold_db: f32,
    expansion_slope: f32,
    hard_gate: bool,
    max_reduction_db: f32,
    hold_frames: usize,
}

/// Noise gate / downward expander. See the module documentation.
///
/// Stereo-linked, works on 1 or 2 channels at any block size.
#[derive(Debug)]
pub struct NoiseGate {
    params: NoiseGateParams,
    sample_rate: f32,
    detector: RmsDetector,
    attack: TimeConstant,
    release: TimeConstant,
    settings: GateSettings,
    open: bool,
    hold_remaining: usize,
    reduction_db: f32,
    cached_reduction_db: f32,
    cached_gain: f32,
    learning: bool,
    histogram: [u32; HISTOGRAM_BINS],
    histogram_total: u64,
}

impl NoiseGate {
    /// Creates a gate with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(NoiseGateParams::new())
    }

    /// Creates a gate controlled by an existing parameter set.
    pub fn with_params(params: NoiseGateParams) -> Self {
        let settings = read_settings(&params, SAMPLE_RATE_DEFAULT_HZ);
        let mut gate = Self {
            sample_rate: SAMPLE_RATE_DEFAULT_HZ,
            detector: RmsDetector::new(DETECTOR_RMS_MS, SAMPLE_RATE_DEFAULT_HZ),
            attack: TimeConstant::new(params.attack_ms.get(), SAMPLE_RATE_DEFAULT_HZ),
            release: TimeConstant::new(params.release_ms.get(), SAMPLE_RATE_DEFAULT_HZ),
            settings,
            open: false,
            hold_remaining: 0,
            reduction_db: 0.0,
            cached_reduction_db: 0.0,
            cached_gain: 1.0,
            learning: false,
            histogram: [0; HISTOGRAM_BINS],
            histogram_total: 0,
            params,
        };
        gate.reset();
        gate
    }

    /// Handle to the parameters and meters for the control thread.
    pub fn params(&self) -> NoiseGateParams {
        self.params.clone()
    }

    fn refresh_settings(&mut self) {
        self.update_learning();
        self.settings = read_settings(&self.params, self.sample_rate);
        self.attack.set_time_ms(self.params.attack_ms.get());
        self.release.set_time_ms(self.params.release_ms.get());
    }

    fn update_learning(&mut self) {
        let requested = self.params.learn.get();
        if requested == self.learning {
            return;
        }
        self.learning = requested;
        if requested {
            self.histogram = [0; HISTOGRAM_BINS];
            self.histogram_total = 0;
        } else {
            self.apply_learned_threshold();
        }
    }

    fn apply_learned_threshold(&mut self) {
        let Some(floor_db) = percentile_level_db(&self.histogram, self.histogram_total) else {
            return;
        };
        self.params.learned_floor_db.store(floor_db);
        self.params.threshold_db.set(floor_db + LEARN_MARGIN_DB);
    }

    fn record_level(&mut self, rms: f32) {
        let bin = ((linear_to_db(rms) - HISTOGRAM_MIN_DB) / HISTOGRAM_BIN_DB) as usize;
        if let Some(count) = self.histogram.get_mut(bin.min(HISTOGRAM_BINS - 1)) {
            *count = count.saturating_add(1);
        }
        self.histogram_total = self.histogram_total.saturating_add(1);
    }

    fn update_state(&mut self, rms: f32) {
        let settings = self.settings;
        if self.learning || rms >= settings.open_linear {
            self.open = true;
            self.hold_remaining = settings.hold_frames;
        } else if self.open {
            if rms >= settings.close_linear {
                self.hold_remaining = settings.hold_frames;
            } else if self.hold_remaining > 0 {
                self.hold_remaining -= 1;
            } else {
                self.open = false;
            }
        }
    }

    fn target_reduction_db(&self, rms: f32) -> f32 {
        let settings = &self.settings;
        if self.open || settings.max_reduction_db <= 0.0 {
            return 0.0;
        }
        if settings.hard_gate {
            return settings.max_reduction_db;
        }
        if rms >= settings.open_linear {
            return 0.0;
        }
        let below_threshold_db = settings.threshold_db - linear_to_db(rms);
        (below_threshold_db * settings.expansion_slope).clamp(0.0, settings.max_reduction_db)
    }

    fn advance_reduction(&mut self, target_db: f32) {
        let coefficient = if target_db < self.reduction_db {
            self.attack.coefficient()
        } else {
            self.release.coefficient()
        };
        self.reduction_db = target_db + coefficient * (self.reduction_db - target_db);
        if target_db <= 0.0 && self.reduction_db < OPEN_SNAP_DB {
            self.reduction_db = 0.0;
        }
    }

    fn current_gain(&mut self) -> f32 {
        if self.reduction_db <= 0.0 {
            return 1.0;
        }
        if self.reduction_db != self.cached_reduction_db {
            self.cached_reduction_db = self.reduction_db;
            self.cached_gain = db_to_linear(-self.reduction_db);
        }
        self.cached_gain
    }

    fn publish(&self, block_max_reduction_db: f32, rms: f32) {
        self.params.gain_reduction_db.store(block_max_reduction_db);
        self.params.open.store(self.open, Ordering::Relaxed);
        self.params.level_db.store(linear_to_db(rms));
    }
}

impl Default for NoiseGate {
    fn default() -> Self {
        Self::new()
    }
}

/// Converts the parameters to the values the audio loop uses.
fn read_settings(params: &NoiseGateParams, sample_rate: f32) -> GateSettings {
    let threshold_db = params.threshold_db.get();
    let close_db = threshold_db - params.hysteresis_db.get();
    let ratio = params.ratio.get();
    GateSettings {
        open_linear: db_to_linear(threshold_db),
        close_linear: db_to_linear(close_db),
        threshold_db,
        expansion_slope: ratio - 1.0,
        hard_gate: ratio >= HARD_GATE_RATIO,
        max_reduction_db: -params.range_db.get(),
        hold_frames: (params.hold_ms.get() * sample_rate / MILLISECONDS_PER_SECOND).round()
            as usize,
    }
}

/// Level (dBFS) below which `LEARN_PERCENTILE` of the observations fall.
fn percentile_level_db(histogram: &[u32; HISTOGRAM_BINS], total: u64) -> Option<f32> {
    if total == 0 {
        return None;
    }
    let target = (total as f64 * LEARN_PERCENTILE).ceil().max(1.0) as u64;
    let mut cumulative = 0_u64;
    for (bin, &count) in histogram.iter().enumerate() {
        cumulative += u64::from(count);
        if cumulative >= target {
            return Some(HISTOGRAM_MIN_DB + (bin as f32 + 0.5) * HISTOGRAM_BIN_DB);
        }
    }
    None
}

impl Processor for NoiseGate {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = spec.sample_rate;
        self.detector.set_sample_rate(spec.sample_rate);
        self.attack.set_sample_rate(spec.sample_rate);
        self.release.set_sample_rate(spec.sample_rate);
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.refresh_settings();
        let (left, right) = buffer.split_stereo_mut();
        let mut block_max_reduction_db = 0.0_f32;
        let mut rms = 0.0_f32;
        for (index, left_sample) in left.iter_mut().enumerate() {
            let right_input = right.get(index).copied().unwrap_or(0.0);
            rms = self
                .detector
                .process(linked_level(*left_sample, right_input));
            if self.learning {
                self.record_level(rms);
            }
            self.update_state(rms);
            let target_db = self.target_reduction_db(rms);
            self.advance_reduction(target_db);
            block_max_reduction_db = block_max_reduction_db.max(self.reduction_db);
            let gain = self.current_gain();
            if gain != 1.0 {
                *left_sample *= gain;
                if let Some(right_sample) = right.get_mut(index) {
                    *right_sample *= gain;
                }
            }
        }
        self.publish(block_max_reduction_db, rms);
    }

    fn reset(&mut self) {
        self.detector.reset();
        self.open = false;
        self.hold_remaining = 0;
        self.learning = false;
        self.histogram = [0; HISTOGRAM_BINS];
        self.histogram_total = 0;
        self.settings = read_settings(&self.params, self.sample_rate);
        self.reduction_db = self.settings.max_reduction_db.max(0.0);
        self.params.gain_reduction_db.store(self.reduction_db);
        self.params.open.store(false, Ordering::Relaxed);
        self.params.level_db.store(crate::gain::SILENCE_DB);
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
    const TOLERANCE_DB: f32 = 0.2;

    fn gate(channels: usize) -> NoiseGate {
        let mut gate = NoiseGate::new();
        gate.prepare(&spec(channels, SAMPLE_RATE));
        gate
    }

    fn constant(level_db: f32, frames: usize) -> Vec<f32> {
        vec![db_to_linear(level_db); frames]
    }

    fn mono(samples: Vec<f32>) -> Vec<Vec<f32>> {
        vec![samples]
    }

    #[test]
    fn defaults_and_ranges_follow_the_documentation() {
        let params = NoiseGateParams::new();
        assert_eq!(params.threshold_db.get(), -45.0);
        assert_eq!(params.hysteresis_db.get(), 4.0);
        assert_eq!(params.ratio.get(), 100.0);
        assert_eq!(params.range_db.get(), -60.0);
        assert_eq!(params.attack_ms.get(), 2.0);
        assert_eq!(params.hold_ms.get(), 150.0);
        assert_eq!(params.release_ms.get(), 200.0);
        assert!(!params.learn.get());
        assert!(params.learned_floor_db().is_none());
        params.threshold_db.set(10.0);
        params.hysteresis_db.set(50.0);
        params.ratio.set(1_000.0);
        params.range_db.set(-500.0);
        assert_eq!(params.threshold_db.get(), 0.0);
        assert_eq!(params.hysteresis_db.get(), 12.0);
        assert_eq!(params.ratio.get(), 100.0);
        assert_eq!(params.range_db.get(), -90.0);
    }

    #[test]
    fn opens_above_threshold_and_then_passes_bit_exact() {
        let mut gate = gate(1);
        let input = mono(sine(ONE_SECOND, 0.5, 440.0, SAMPLE_RATE));
        let output = run_blocks(&mut gate, &input, BLOCK);
        assert!(gate.params().is_open());
        assert_eq!(gate.params().gain_reduction_db(), 0.0);
        let settled = ONE_SECOND / 2;
        assert!(
            output[0][settled..]
                .iter()
                .zip(&input[0][settled..])
                .all(|(out, inp)| out.to_bits() == inp.to_bits())
        );
    }

    #[test]
    fn stays_closed_below_threshold_and_attenuates_by_the_range() {
        let mut gate = gate(1);
        let input = mono(constant(-60.0, ONE_SECOND));
        let output = run_blocks(&mut gate, &input, BLOCK);
        assert!(!gate.params().is_open());
        assert!((gate.params().gain_reduction_db() - 60.0).abs() < TOLERANCE_DB);
        let last = *output[0].last().expect("output is not empty");
        assert!((linear_to_db(last) - (-120.0)).abs() < TOLERANCE_DB);
    }

    #[test]
    fn range_limits_the_attenuation() {
        let mut gate = gate(1);
        gate.params().range_db.set(-20.0);
        run_blocks(&mut gate, &mono(constant(-70.0, ONE_SECOND)), BLOCK);
        let reduction = gate.params().gain_reduction_db();
        assert!(reduction <= 20.0 + 1.0e-4);
        assert!(reduction > 19.8);
    }

    #[test]
    fn zero_range_never_attenuates() {
        let mut gate = gate(1);
        gate.params().range_db.set(0.0);
        gate.reset();
        let input = mono(constant(-70.0, ONE_SECOND / 4));
        let output = run_blocks(&mut gate, &input, BLOCK);
        assert_eq!(output, input);
        assert_eq!(gate.params().gain_reduction_db(), 0.0);
    }

    #[test]
    fn opens_at_threshold_and_closes_only_below_threshold_minus_hysteresis() {
        let mut gate = gate(1);
        let params = gate.params();
        params.threshold_db.set(-30.0);
        params.hysteresis_db.set(6.0);
        params.hold_ms.set(20.0);

        run_blocks(&mut gate, &mono(constant(-33.0, ONE_SECOND / 2)), BLOCK);
        assert!(!params.is_open(), "-33 dB is below the opening level");

        run_blocks(&mut gate, &mono(constant(-20.0, ONE_SECOND / 2)), BLOCK);
        assert!(params.is_open());

        run_blocks(&mut gate, &mono(constant(-33.0, ONE_SECOND)), BLOCK);
        assert!(params.is_open(), "-33 dB is inside the hysteresis band");

        run_blocks(&mut gate, &mono(constant(-40.0, ONE_SECOND)), BLOCK);
        assert!(!params.is_open(), "-40 dB is below the closing level");
    }

    #[test]
    fn hold_keeps_the_gate_open_after_the_signal_stops() {
        let mut gate = gate(1);
        let params = gate.params();
        params.threshold_db.set(-30.0);
        params.hold_ms.set(100.0);
        run_blocks(&mut gate, &mono(constant(-20.0, ONE_SECOND / 2)), BLOCK);
        assert!(params.is_open());

        let fifty_ms = ONE_SECOND / 20;
        run_blocks(&mut gate, &mono(vec![0.0; fifty_ms]), BLOCK);
        assert!(params.is_open(), "still inside the hold time");

        run_blocks(&mut gate, &mono(vec![0.0; ONE_SECOND / 4]), BLOCK);
        assert!(!params.is_open(), "hold has expired");
    }

    #[test]
    fn zero_hold_closes_as_soon_as_the_level_falls() {
        let mut gate = gate(1);
        let params = gate.params();
        params.threshold_db.set(-30.0);
        params.hold_ms.set(0.0);
        run_blocks(&mut gate, &mono(constant(-20.0, ONE_SECOND / 2)), BLOCK);
        run_blocks(&mut gate, &mono(vec![0.0; ONE_SECOND / 10]), BLOCK);
        assert!(!params.is_open());
    }

    #[test]
    fn expander_follows_the_ratio_slope_below_the_threshold() {
        for (ratio, level_db, expected_reduction) in
            [(2.0, -50.0, 10.0), (2.0, -60.0, 20.0), (4.0, -50.0, 30.0)]
        {
            let mut gate = gate(1);
            let params = gate.params();
            params.threshold_db.set(-40.0);
            params.ratio.set(ratio);
            params.range_db.set(-90.0);
            run_blocks(&mut gate, &mono(constant(level_db, ONE_SECOND)), BLOCK);
            let reduction = params.gain_reduction_db();
            assert!(
                (reduction - expected_reduction).abs() < 0.3,
                "ratio {ratio} at {level_db} dB: {reduction} dB"
            );
        }
    }

    #[test]
    fn expander_never_exceeds_the_range() {
        let mut gate = gate(1);
        let params = gate.params();
        params.ratio.set(10.0);
        params.range_db.set(-12.0);
        run_blocks(&mut gate, &mono(constant(-80.0, ONE_SECOND)), BLOCK);
        assert!(params.gain_reduction_db() <= 12.0 + 1.0e-4);
    }

    #[test]
    fn opening_and_closing_on_a_sine_has_bounded_sample_steps() {
        let amplitude = 0.5;
        let frequency_hz = 1_000.0;
        let natural_step = amplitude * std::f32::consts::TAU * frequency_hz / SAMPLE_RATE;
        let mut gate = gate(1);
        let params = gate.params();
        let tone = mono(sine(ONE_SECOND / 2, amplitude, frequency_hz, SAMPLE_RATE));

        // Opens from the fully closed state.
        let opening = run_blocks(&mut gate, &tone, BLOCK);
        let opening_step = max_step(&opening[0]);
        assert!(params.is_open());

        // Closes when the threshold is raised above the tone (-6 dB).
        params.threshold_db.set(0.0);
        params.hysteresis_db.set(0.0);
        let long_tone = mono(sine(2 * ONE_SECOND, amplitude, frequency_hz, SAMPLE_RATE));
        let closing = run_blocks(&mut gate, &long_tone, BLOCK);
        let closing_step = max_step(&closing[0]);
        assert!(!params.is_open());

        let bound = natural_step * 1.2;
        assert!(
            opening_step <= bound,
            "opening step {opening_step} > {bound}"
        );
        assert!(
            closing_step <= bound,
            "closing step {closing_step} > {bound}"
        );
    }

    fn max_step(samples: &[f32]) -> f32 {
        samples
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn learn_mode_passes_audio_and_proposes_a_threshold_above_the_noise_floor() {
        let noise_amplitude = 0.005;
        let expected_rms_db = linear_to_db(noise_amplitude / 3.0_f32.sqrt());
        let mut gate = gate(1);
        let params = gate.params();
        params.learn.set(true);
        let noise = mono(Noise::new(7).samples(ONE_SECOND, noise_amplitude));
        let output = run_blocks(&mut gate, &noise, BLOCK);
        assert!(
            output[0][ONE_SECOND - BLOCK..]
                .iter()
                .zip(&noise[0][ONE_SECOND - BLOCK..])
                .all(|(out, inp)| out.to_bits() == inp.to_bits()),
            "audio passes while learning"
        );
        assert_eq!(params.threshold_db.get(), THRESHOLD_DEFAULT_DB);

        params.learn.set(false);
        run_blocks(&mut gate, &mono(vec![0.0; BLOCK]), BLOCK);

        let floor = params.learned_floor_db().expect("floor is published");
        assert!(
            (floor - expected_rms_db).abs() < 2.5,
            "floor {floor} dB vs expected {expected_rms_db} dB"
        );
        let threshold = params.threshold_db.get();
        assert!((threshold - (floor + LEARN_MARGIN_DB)).abs() < 1.0e-3);
        assert!(threshold > expected_rms_db + 5.0 && threshold < expected_rms_db + 11.0);
    }

    #[test]
    fn learn_mode_without_audio_changes_nothing() {
        let mut gate = gate(1);
        let params = gate.params();
        params.learn.set(true);
        params.learn.set(false);
        run_blocks(&mut gate, &mono(vec![0.0; BLOCK]), BLOCK);
        assert!(params.learned_floor_db().is_none());
        assert_eq!(params.threshold_db.get(), THRESHOLD_DEFAULT_DB);
    }

    #[test]
    fn learned_threshold_keeps_the_noise_out_and_lets_speech_through() {
        let mut gate = gate(1);
        let params = gate.params();
        params.learn.set(true);
        let noise = Noise::new(11).samples(ONE_SECOND, 0.004);
        run_blocks(&mut gate, &mono(noise.clone()), BLOCK);
        params.learn.set(false);
        run_blocks(&mut gate, &mono(noise.clone()), BLOCK);
        run_blocks(&mut gate, &mono(noise), BLOCK);
        assert!(!params.is_open(), "noise alone must not open the gate");
        run_blocks(
            &mut gate,
            &mono(sine(ONE_SECOND / 4, 0.3, 300.0, SAMPLE_RATE)),
            BLOCK,
        );
        assert!(params.is_open());
    }

    #[test]
    fn stereo_channels_share_one_gain() {
        let mut gate = gate(2);
        let tone = sine(ONE_SECOND / 2, 0.5, 440.0, SAMPLE_RATE);
        let quiet = constant(-70.0, ONE_SECOND / 2);
        let output = run_blocks(&mut gate, &[tone.clone(), quiet.clone()], BLOCK);
        let tail = ONE_SECOND / 4;
        assert_eq!(
            output[1][tail..],
            quiet[tail..],
            "quiet right passes untouched"
        );
        assert_eq!(output[0][tail..], tone[tail..]);

        let mut gate = self::gate(2);
        let output = run_blocks(&mut gate, &[quiet.clone(), quiet.clone()], BLOCK);
        assert_eq!(output[0], output[1]);
    }

    #[test]
    fn mono_and_stereo_produce_the_same_channel_output() {
        let tone = sine(ONE_SECOND / 2, 0.2, 220.0, SAMPLE_RATE);
        let mono_out = run_blocks(&mut gate(1), &mono(tone.clone()), BLOCK);
        let stereo_out = run_blocks(&mut gate(2), &[tone.clone(), tone], BLOCK);
        assert_eq!(mono_out[0], stereo_out[0]);
    }

    #[test]
    fn output_is_independent_of_block_size() {
        let mut noise = Noise::new(3);
        let mut input = noise.samples(ONE_SECOND / 4, 0.002);
        input.extend(sine(ONE_SECOND / 4, 0.3, 500.0, SAMPLE_RATE));
        input.extend(noise.samples(ONE_SECOND / 2, 0.002));
        let input = mono(input);
        let reference = run_blocks(&mut gate(1), &input, MAX_BLOCK_FRAMES);
        for block in [1, 7, 64, 480] {
            let output = run_blocks(&mut gate(1), &input, block);
            assert!(
                max_difference(&reference[0], &output[0]) < 1.0e-6,
                "block {block}"
            );
        }
    }

    #[test]
    fn extreme_input_gives_finite_output() {
        let mut gate = gate(2);
        let mut noise = Noise::new(5);
        let loud: Vec<f32> = (0..ONE_SECOND / 4)
            .map(|_| 1.0e6 * noise.next_unit())
            .collect();
        let output = run_blocks(&mut gate, &[loud.clone(), loud], BLOCK);
        assert!(output.iter().flatten().all(|sample| sample.is_finite()));
    }

    #[test]
    fn long_silence_leaves_no_denormal_state() {
        let mut gate = gate(1);
        run_blocks(
            &mut gate,
            &mono(sine(ONE_SECOND / 4, 0.5, 440.0, SAMPLE_RATE)),
            BLOCK,
        );
        let silence = mono(vec![0.0; BLOCK]);
        for _ in 0..(5 * ONE_SECOND / BLOCK) {
            let output = run_blocks(&mut gate, &silence, BLOCK);
            assert!(output[0].iter().all(|sample| *sample == 0.0));
        }
        let mean_square = gate.detector.mean_square();
        assert!(mean_square == 0.0 || mean_square.is_normal());
        assert!(gate.reduction_db == 0.0 || gate.reduction_db.is_normal());
    }

    #[test]
    fn reset_closes_the_gate_and_clears_learning() {
        let mut gate = gate(1);
        let params = gate.params();
        run_blocks(
            &mut gate,
            &mono(sine(ONE_SECOND / 2, 0.5, 440.0, SAMPLE_RATE)),
            BLOCK,
        );
        assert!(params.is_open());
        gate.reset();
        assert!(!params.is_open());
        assert_eq!(params.gain_reduction_db(), 60.0);
        let output = run_blocks(&mut gate, &mono(constant(-70.0, BLOCK)), BLOCK);
        assert!(output[0].iter().all(|sample| sample.abs() < 1.0e-6));
        assert!(gate.detector.mean_square() > 0.0);
    }

    #[test]
    fn works_at_other_sample_rates() {
        for sample_rate in [44_100.0, 96_000.0] {
            let mut gate = NoiseGate::new();
            gate.prepare(&spec(1, sample_rate));
            let tone = mono(sine(sample_rate as usize, 0.5, 440.0, sample_rate));
            let output = run_blocks(&mut gate, &tone, BLOCK);
            assert!(gate.params().is_open());
            assert!(output[0].iter().all(|sample| sample.is_finite()));
        }
    }

    #[test]
    fn published_level_tracks_the_input() {
        let mut gate = gate(1);
        run_blocks(&mut gate, &mono(constant(-30.0, ONE_SECOND / 4)), BLOCK);
        assert!((gate.params().level_db() - (-30.0)).abs() < TOLERANCE_DB);
    }
}
