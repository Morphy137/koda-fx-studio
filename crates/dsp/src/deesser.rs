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
mod tests;
