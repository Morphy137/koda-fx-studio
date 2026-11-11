//! Parametric equaliser built from biquad sections.
//!
//! [`ParametricEq`] has [`EQ_BAND_COUNT`] bands. Every band exposes lock-free
//! parameters ([`EqBandParams`]) that the UI thread writes and the audio thread
//! reads.
//!
//! # Click-free changes
//! The audio thread works in control periods of [`CONTROL_INTERVAL_FRAMES`]
//! frames, counted across blocks so the output does not depend on the block
//! size. At the start of each period it reads the parameters; while anything is
//! ramping (frequency in the log domain, gain in dB, Q, all over
//! [`PARAM_RAMP_SECONDS`]) it advances the ramps and redesigns the
//! coefficients once per period. A band at rest does no coefficient work.
//!
//! Enabling or disabling a band ramps its gain to 0 dB (bell and shelves, which
//! then become an exact identity) or cross-fades the filtered signal with the
//! dry signal (gain-less kinds such as the high-pass). A band that is fully off
//! is skipped and its state is cleared. Changing a band's *kind* while it is
//! active is a discrete edit: the coefficients switch at the next period and
//! the filter memory is kept.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::biquad::{Biquad, BiquadCoefficients, BiquadFilterKind};
use crate::param::{BoolParam, FloatParam};
use crate::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use crate::smoothing::SmoothedValue;

/// Number of bands in [`ParametricEq`].
pub const EQ_BAND_COUNT: usize = 8;
/// Lowest band frequency, in hertz.
pub const EQ_MIN_FREQUENCY_HZ: f32 = 20.0;
/// Highest band frequency, in hertz.
pub const EQ_MAX_FREQUENCY_HZ: f32 = 20_000.0;
/// Largest absolute band gain, in dB.
pub const EQ_MAX_GAIN_DB: f32 = 24.0;
/// Lowest band quality factor.
pub const EQ_MIN_Q: f32 = 0.1;
/// Highest band quality factor.
pub const EQ_MAX_Q: f32 = 18.0;
/// Frames between parameter reads and coefficient updates.
pub const CONTROL_INTERVAL_FRAMES: usize = 32;
/// Time parameters take to glide to a new value, in seconds.
pub const PARAM_RAMP_SECONDS: f32 = 0.020;

/// Quality factor of a maximally flat second-order section.
const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Default Q of the peaking bands.
const DEFAULT_PEAKING_Q: f32 = 1.0;
/// Default corner of the voice high-pass, in hertz.
const DEFAULT_HIGH_PASS_HZ: f32 = 80.0;
/// Default frequencies of bands 2..=7 (peaking), in hertz.
const DEFAULT_PEAKING_FREQUENCIES_HZ: [f32; EQ_BAND_COUNT - 2] =
    [150.0, 350.0, 800.0, 1_800.0, 3_800.0, 7_000.0];
/// Default corner of the high shelf (band 8), in hertz.
const DEFAULT_HIGH_SHELF_HZ: f32 = 10_000.0;
/// Sample rate assumed until `prepare` is called, in hertz.
const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
/// Mix value meaning "fully filtered".
const FULLY_WET: f32 = 1.0;
/// Mix value meaning "dry signal only".
const FULLY_DRY: f32 = 0.0;

/// A [`BiquadFilterKind`] shared lock-free between threads.
#[derive(Debug, Clone)]
pub struct KindParam {
    code: Arc<AtomicU8>,
}

impl KindParam {
    /// Creates a parameter holding `initial`. Allocates.
    pub fn new(initial: BiquadFilterKind) -> Self {
        let param = Self {
            code: Arc::new(AtomicU8::new(0)),
        };
        param.set(initial);
        param
    }

    /// Current kind. Real-time safe.
    #[inline]
    pub fn get(&self) -> BiquadFilterKind {
        let code = usize::from(self.code.load(Ordering::Relaxed));
        BiquadFilterKind::ALL
            .get(code)
            .copied()
            .unwrap_or(BiquadFilterKind::Peaking)
    }

    /// Stores `kind`. Real-time safe.
    #[inline]
    pub fn set(&self, kind: BiquadFilterKind) {
        let code = BiquadFilterKind::ALL
            .iter()
            .position(|candidate| *candidate == kind)
            .unwrap_or(0);
        self.code.store(code as u8, Ordering::Relaxed);
    }
}

/// Plain-value copy of one band's settings, for drawing the response curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqBandSettings {
    /// Whether the band is active.
    pub enabled: bool,
    /// Filter design.
    pub kind: BiquadFilterKind,
    /// Centre or corner frequency in hertz.
    pub frequency_hz: f32,
    /// Gain in dB (ignored by gain-less kinds).
    pub gain_db: f32,
    /// Quality factor.
    pub q: f32,
}

/// Cloneable handle to the parameters of one band. All clones share state.
#[derive(Debug, Clone)]
pub struct EqBandParams {
    /// Band on/off.
    pub enabled: BoolParam,
    /// Filter design.
    pub kind: KindParam,
    /// Frequency, 20..=20000 Hz.
    pub frequency_hz: FloatParam,
    /// Gain, -24..=+24 dB.
    pub gain_db: FloatParam,
    /// Quality factor, 0.1..=18.
    pub q: FloatParam,
}

impl EqBandParams {
    /// Creates band parameters (values are clamped to the ranges). Allocates.
    pub fn new(
        enabled: bool,
        kind: BiquadFilterKind,
        frequency_hz: f32,
        gain_db: f32,
        q: f32,
    ) -> Self {
        Self {
            enabled: BoolParam::new(enabled),
            kind: KindParam::new(kind),
            frequency_hz: FloatParam::new(frequency_hz, EQ_MIN_FREQUENCY_HZ, EQ_MAX_FREQUENCY_HZ),
            gain_db: FloatParam::new(gain_db, -EQ_MAX_GAIN_DB, EQ_MAX_GAIN_DB),
            q: FloatParam::new(q, EQ_MIN_Q, EQ_MAX_Q),
        }
    }

    /// Reads all values at once. Real-time safe.
    pub fn snapshot(&self) -> EqBandSettings {
        EqBandSettings {
            enabled: self.enabled.get(),
            kind: self.kind.get(),
            frequency_hz: self.frequency_hz.get(),
            gain_db: self.gain_db.get(),
            q: self.q.get(),
        }
    }
}

fn default_band_params(index: usize) -> EqBandParams {
    match index {
        0 => EqBandParams::new(
            true,
            BiquadFilterKind::HighPass,
            DEFAULT_HIGH_PASS_HZ,
            0.0,
            BUTTERWORTH_Q,
        ),
        last if last == EQ_BAND_COUNT - 1 => EqBandParams::new(
            true,
            BiquadFilterKind::HighShelf,
            DEFAULT_HIGH_SHELF_HZ,
            0.0,
            BUTTERWORTH_Q,
        ),
        middle => EqBandParams::new(
            true,
            BiquadFilterKind::Peaking,
            DEFAULT_PEAKING_FREQUENCIES_HZ
                [(middle - 1).min(DEFAULT_PEAKING_FREQUENCIES_HZ.len() - 1)],
            0.0,
            DEFAULT_PEAKING_Q,
        ),
    }
}

/// Runtime state of one band.
#[derive(Debug)]
struct EqBand {
    params: EqBandParams,
    kind: BiquadFilterKind,
    requested_frequency_hz: f32,
    log_frequency: SmoothedValue,
    gain_db: SmoothedValue,
    q: SmoothedValue,
    mix: SmoothedValue,
    mix_start: f32,
    mix_end: f32,
    filters: [Biquad; MAX_CHANNELS],
    bypassed: bool,
    state_clear: bool,
    coefficients_dirty: bool,
}

impl EqBand {
    fn new(params: EqBandParams) -> Self {
        let settings = params.snapshot();
        let mut band = Self {
            kind: settings.kind,
            requested_frequency_hz: settings.frequency_hz,
            log_frequency: SmoothedValue::new(settings.frequency_hz.ln(), PARAM_RAMP_SECONDS),
            gain_db: SmoothedValue::new(0.0, PARAM_RAMP_SECONDS),
            q: SmoothedValue::new(settings.q, PARAM_RAMP_SECONDS),
            mix: SmoothedValue::new(FULLY_WET, PARAM_RAMP_SECONDS),
            mix_start: FULLY_WET,
            mix_end: FULLY_WET,
            filters: [Biquad::default(); MAX_CHANNELS],
            bypassed: true,
            state_clear: true,
            coefficients_dirty: true,
            params,
        };
        band.prepare(DEFAULT_SAMPLE_RATE_HZ);
        band
    }

    /// Jumps every ramp to the parameters' current values and clears the state.
    fn prepare(&mut self, sample_rate: f32) {
        let settings = self.params.snapshot();
        self.kind = settings.kind;
        self.requested_frequency_hz = settings.frequency_hz;
        self.log_frequency.set_target(settings.frequency_hz.ln());
        self.gain_db.set_target(Self::gain_target(&settings));
        self.q.set_target(settings.q);
        self.mix.set_target(Self::mix_target(&settings));
        for ramp in [
            &mut self.log_frequency,
            &mut self.gain_db,
            &mut self.q,
            &mut self.mix,
        ] {
            ramp.prepare(sample_rate);
        }
        self.mix_start = self.mix.current();
        self.mix_end = self.mix_start;
        self.refresh_coefficients(sample_rate);
        self.coefficients_dirty = false;
        self.bypassed = self.is_bypassed();
        self.clear_state();
    }

    fn gain_target(settings: &EqBandSettings) -> f32 {
        if settings.enabled {
            settings.gain_db
        } else {
            0.0
        }
    }

    fn mix_target(settings: &EqBandSettings) -> f32 {
        if settings.kind.uses_gain() || settings.enabled {
            FULLY_WET
        } else {
            FULLY_DRY
        }
    }

    fn clear_state(&mut self) {
        for filter in &mut self.filters {
            filter.reset();
        }
        self.state_clear = true;
    }

    fn follow_parameters(&mut self) {
        let settings = self.params.snapshot();
        if settings.kind != self.kind {
            self.kind = settings.kind;
            self.coefficients_dirty = true;
        }
        if settings.frequency_hz != self.requested_frequency_hz {
            self.requested_frequency_hz = settings.frequency_hz;
            self.log_frequency.set_target(settings.frequency_hz.ln());
        }
        self.gain_db.set_target(Self::gain_target(&settings));
        self.q.set_target(settings.q);
        self.mix.set_target(Self::mix_target(&settings));
    }

    fn is_ramping(&self) -> bool {
        self.log_frequency.is_smoothing() || self.gain_db.is_smoothing() || self.q.is_smoothing()
    }

    /// True when the band has no audible effect and can be skipped.
    fn is_bypassed(&self) -> bool {
        if self.kind.uses_gain() {
            return self.gain_db.current() == 0.0 && !self.gain_db.is_smoothing();
        }
        self.mix_start == FULLY_DRY && self.mix_end == FULLY_DRY
    }

    fn refresh_coefficients(&mut self, sample_rate: f32) {
        let coefficients = BiquadCoefficients::design(
            self.kind,
            sample_rate,
            self.log_frequency.current().exp(),
            self.q.current(),
            self.gain_db.current(),
        );
        for filter in &mut self.filters {
            filter.set_coefficients(coefficients);
        }
    }

    /// Reads parameters, advances the ramps by one period and updates the
    /// coefficients if anything moved.
    fn begin_control_period(&mut self, sample_rate: f32) {
        self.follow_parameters();
        let needs_coefficients = self.is_ramping() || self.coefficients_dirty;
        self.mix_start = self.mix.current();
        for ramp in [
            &mut self.log_frequency,
            &mut self.gain_db,
            &mut self.q,
            &mut self.mix,
        ] {
            ramp.skip(CONTROL_INTERVAL_FRAMES);
        }
        self.mix_end = self.mix.current();
        if needs_coefficients {
            self.refresh_coefficients(sample_rate);
            self.coefficients_dirty = false;
        }
        self.bypassed = self.is_bypassed();
        if self.bypassed {
            if !self.state_clear {
                self.clear_state();
            }
        } else {
            self.state_clear = false;
        }
    }

    /// Filters `samples` (one channel, starting `position` frames into the
    /// current control period).
    fn process_chunk(&mut self, channel: usize, samples: &mut [f32], position: usize) {
        if self.bypassed {
            return;
        }
        let (mix_start, mix_end) = (self.mix_start, self.mix_end);
        let Some(filter) = self.filters.get_mut(channel) else {
            return;
        };
        if mix_start == FULLY_WET && mix_end == FULLY_WET {
            filter.process_block(samples);
            return;
        }
        let mix_step = (mix_end - mix_start) / CONTROL_INTERVAL_FRAMES as f32;
        for (offset, sample) in samples.iter_mut().enumerate() {
            let dry = *sample;
            let wet = filter.process_sample(dry);
            let mix = mix_start + mix_step * (position + offset + 1) as f32;
            *sample = dry + mix * (wet - dry);
        }
    }
}

/// Eight-band parametric equaliser (see the module docs).
#[derive(Debug)]
pub struct ParametricEq {
    bands: [EqBand; EQ_BAND_COUNT],
    sample_rate: f32,
    control_position: usize,
}

impl ParametricEq {
    /// Creates an equaliser with the voice defaults: band 1 is an 80 Hz
    /// high-pass, bands 2-7 are 0 dB peaking bells at 150, 350, 800, 1800, 3800
    /// and 7000 Hz (Q = 1), band 8 is a 0 dB high shelf at 10 kHz; all enabled.
    /// Allocates (parameter handles).
    pub fn new() -> Self {
        Self {
            bands: std::array::from_fn(|index| EqBand::new(default_band_params(index))),
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            control_position: 0,
        }
    }

    /// Handle to the parameters of band `index` (0-based), or `None` if out of range.
    pub fn band_params(&self, index: usize) -> Option<EqBandParams> {
        self.bands.get(index).map(|band| band.params.clone())
    }

    /// Handles to the parameters of all bands, in order.
    pub fn params(&self) -> [EqBandParams; EQ_BAND_COUNT] {
        std::array::from_fn(|index| self.bands[index].params.clone())
    }

    /// Snapshot of every band's current settings.
    pub fn settings(&self) -> [EqBandSettings; EQ_BAND_COUNT] {
        std::array::from_fn(|index| self.bands[index].params.snapshot())
    }

    /// Sums the responses of the enabled bands, in dB, at each of `frequencies`.
    ///
    /// Writes `min(frequencies.len(), out.len())` values. A pure function for the
    /// control thread (drawing the EQ curve); never call it from `process`.
    pub fn response_db(
        bands: &[EqBandSettings],
        frequencies: &[f32],
        sample_rate: f32,
        out: &mut [f32],
    ) {
        let count = frequencies.len().min(out.len());
        let (frequencies, out) = (&frequencies[..count], &mut out[..count]);
        out.fill(0.0);
        for band in bands {
            if !band.enabled || (band.kind.uses_gain() && band.gain_db == 0.0) {
                continue;
            }
            let coefficients = BiquadCoefficients::design(
                band.kind,
                sample_rate,
                band.frequency_hz,
                band.q,
                band.gain_db,
            );
            for (response, frequency) in out.iter_mut().zip(frequencies) {
                *response += coefficients.magnitude_db(*frequency, sample_rate);
            }
        }
    }
}

impl Default for ParametricEq {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for ParametricEq {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = spec.sample_rate;
        self.control_position = 0;
        for band in &mut self.bands {
            band.prepare(spec.sample_rate);
        }
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        let channels = buffer.channel_count().min(MAX_CHANNELS);
        let frames = buffer.frames();
        let mut done = 0;
        while done < frames {
            if self.control_position == 0 {
                for band in &mut self.bands {
                    band.begin_control_period(self.sample_rate);
                }
            }
            let run = (CONTROL_INTERVAL_FRAMES - self.control_position).min(frames - done);
            for channel in 0..channels {
                let samples = &mut buffer.channel_mut(channel)[done..done + run];
                for band in &mut self.bands {
                    band.process_chunk(channel, samples, self.control_position);
                }
            }
            done += run;
            self.control_position = (self.control_position + run) % CONTROL_INTERVAL_FRAMES;
        }
    }

    fn reset(&mut self) {
        self.control_position = 0;
        for band in &mut self.bands {
            band.prepare(self.sample_rate);
        }
    }

    fn latency_frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;
    const BLOCK_FRAMES: usize = 480;
    const SETTLE_FRAMES: usize = 48_000;
    const MEASURE_FRAMES: usize = 48_000;
    const RESPONSE_TOLERANCE_DB: f32 = 0.1;

    fn spec(channels: usize) -> ProcessSpec {
        ProcessSpec {
            sample_rate: SAMPLE_RATE,
            max_block_frames: BLOCK_FRAMES,
            channels,
        }
    }

    fn prepared_eq(channels: usize) -> ParametricEq {
        let mut eq = ParametricEq::new();
        eq.prepare(&spec(channels));
        eq
    }

    fn set_band(
        eq: &ParametricEq,
        index: usize,
        kind: BiquadFilterKind,
        frequency_hz: f32,
        gain_db: f32,
        q: f32,
    ) {
        let params = eq.band_params(index).expect("band index in range");
        params.enabled.set(true);
        params.kind.set(kind);
        params.frequency_hz.set(frequency_hz);
        params.gain_db.set(gain_db);
        params.q.set(q);
    }

    fn sine(frequency_hz: f32, amplitude: f32, frames: usize) -> Vec<f32> {
        let step = std::f64::consts::TAU * f64::from(frequency_hz) / f64::from(SAMPLE_RATE);
        (0..frames)
            .map(|n| (f64::from(amplitude) * (step * n as f64).sin()) as f32)
            .collect()
    }

    fn run_mono(eq: &mut ParametricEq, input: &[f32], block: usize) -> Vec<f32> {
        let mut buffer = AudioBuffer::new(1, BLOCK_FRAMES);
        let mut output = Vec::with_capacity(input.len());
        for chunk in input.chunks(block) {
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            eq.process(&mut buffer);
            output.extend_from_slice(buffer.channel(0));
        }
        output
    }

    fn max_step(signal: &[f32]) -> f32 {
        signal
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max)
    }

    fn rms_db(signal: &[f32]) -> f32 {
        let energy: f64 = signal.iter().map(|x| f64::from(*x) * f64::from(*x)).sum();
        (10.0 * (energy / signal.len() as f64).log10()) as f32
    }

    fn measured_gain_db(eq: &mut ParametricEq, frequency_hz: f32) -> f32 {
        let input = sine(frequency_hz, 0.5, SETTLE_FRAMES + MEASURE_FRAMES);
        let output = run_mono(eq, &input, BLOCK_FRAMES);
        rms_db(&output[SETTLE_FRAMES..]) - rms_db(&input[SETTLE_FRAMES..])
    }

    fn flat_eq() -> ParametricEq {
        let eq = ParametricEq::new();
        eq.band_params(0).expect("band 0").enabled.set(false);
        let mut eq = eq;
        eq.prepare(&spec(1));
        eq
    }

    fn test_signal(frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| ((n * 7919 % 1009) as f32 / 504.5 - 1.0) * 0.8)
            .collect()
    }

    #[test]
    fn defaults_follow_the_voice_layout() {
        let eq = ParametricEq::new();
        let settings = eq.settings();
        assert_eq!(settings.len(), EQ_BAND_COUNT);
        assert_eq!(settings[0].kind, BiquadFilterKind::HighPass);
        assert_eq!(settings[0].frequency_hz, 80.0);
        assert!(settings[0].enabled);
        assert_eq!(
            settings[EQ_BAND_COUNT - 1].kind,
            BiquadFilterKind::HighShelf
        );
        for band in &settings[1..EQ_BAND_COUNT - 1] {
            assert_eq!(band.kind, BiquadFilterKind::Peaking);
            assert_eq!(band.gain_db, 0.0);
        }
        let frequencies: Vec<f32> = settings.iter().map(|band| band.frequency_hz).collect();
        assert!(frequencies.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(eq.band_params(EQ_BAND_COUNT).is_none());
        assert_eq!(eq.latency_frames(), 0);
    }

    #[test]
    fn kind_param_round_trips_every_kind() {
        let param = KindParam::new(BiquadFilterKind::Notch);
        let clone = param.clone();
        for kind in BiquadFilterKind::ALL {
            clone.set(kind);
            assert_eq!(param.get(), kind);
        }
    }

    #[test]
    fn parameters_are_clamped_to_their_ranges() {
        let params = EqBandParams::new(true, BiquadFilterKind::Peaking, 1.0, 100.0, 100.0);
        assert_eq!(params.frequency_hz.get(), EQ_MIN_FREQUENCY_HZ);
        assert_eq!(params.gain_db.get(), EQ_MAX_GAIN_DB);
        assert_eq!(params.q.get(), EQ_MAX_Q);
    }

    #[test]
    fn flat_eq_is_bit_exact_pass_through() {
        let mut eq = flat_eq();
        let input = test_signal(4_800);
        let output = run_mono(&mut eq, &input, 100);
        assert!(
            output
                .iter()
                .zip(&input)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn zero_gain_bands_stay_exact_whatever_their_frequency_and_q() {
        let mut eq = flat_eq();
        set_band(&eq, 2, BiquadFilterKind::Peaking, 5_000.0, 0.0, 12.0);
        set_band(&eq, 7, BiquadFilterKind::HighShelf, 300.0, 0.0, 0.3);
        let input = test_signal(4_800);
        let output = run_mono(&mut eq, &input, BLOCK_FRAMES);
        assert!(
            output
                .iter()
                .zip(&input)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn summed_response_matches_measured_response() {
        let configure = |eq: &ParametricEq| {
            set_band(
                eq,
                1,
                BiquadFilterKind::LowShelf,
                200.0,
                -4.0,
                BUTTERWORTH_Q,
            );
            set_band(eq, 2, BiquadFilterKind::Peaking, 1_000.0, 6.0, 2.0);
            set_band(eq, 4, BiquadFilterKind::Peaking, 3_000.0, -9.0, 1.5);
            set_band(eq, 6, BiquadFilterKind::Notch, 7_500.0, 0.0, 4.0);
            set_band(
                eq,
                7,
                BiquadFilterKind::HighShelf,
                6_000.0,
                4.0,
                BUTTERWORTH_Q,
            );
        };
        for frequency in [
            60.0, 150.0, 500.0, 1_000.0, 1_500.0, 3_000.0, 5_000.0, 12_000.0,
        ] {
            let mut eq = ParametricEq::new();
            configure(&eq);
            eq.prepare(&spec(1));
            let mut expected = [0.0];
            ParametricEq::response_db(&eq.settings(), &[frequency], SAMPLE_RATE, &mut expected);
            let measured = measured_gain_db(&mut eq, frequency);
            assert!(
                (measured - expected[0]).abs() < RESPONSE_TOLERANCE_DB,
                "{frequency} Hz: measured {measured}, expected {}",
                expected[0]
            );
        }
    }

    #[test]
    fn response_ignores_disabled_bands_and_adds_enabled_ones() {
        let single = EqBandSettings {
            enabled: true,
            kind: BiquadFilterKind::Peaking,
            frequency_hz: 1_000.0,
            gain_db: 6.0,
            q: 2.0,
        };
        let disabled = EqBandSettings {
            enabled: false,
            gain_db: 12.0,
            ..single
        };
        let frequencies = [1_000.0, 2_000.0];
        let mut one = [0.0; 2];
        let mut two = [0.0; 2];
        let mut with_disabled = [0.0; 2];
        ParametricEq::response_db(&[single], &frequencies, SAMPLE_RATE, &mut one);
        ParametricEq::response_db(&[single, single], &frequencies, SAMPLE_RATE, &mut two);
        ParametricEq::response_db(
            &[single, disabled],
            &frequencies,
            SAMPLE_RATE,
            &mut with_disabled,
        );
        assert!((one[0] - 6.0).abs() < 0.02);
        assert!((two[0] - 12.0).abs() < 0.04);
        assert_eq!(one, with_disabled);
    }

    #[test]
    fn response_handles_short_output_and_empty_bands() {
        let mut out = [1.0; 1];
        ParametricEq::response_db(&[], &[100.0, 200.0], SAMPLE_RATE, &mut out);
        assert_eq!(out, [0.0]);
    }

    #[test]
    fn gain_changes_do_not_click() {
        let mut eq = flat_eq();
        set_band(&eq, 3, BiquadFilterKind::Peaking, 1_000.0, 0.0, 2.0);
        eq.prepare(&spec(1));
        let input = sine(1_000.0, 0.5, 24_000);
        let mut output = run_mono(&mut eq, &input[..4_800], BLOCK_FRAMES);
        set_band(&eq, 3, BiquadFilterKind::Peaking, 1_000.0, 12.0, 2.0);
        output.extend(run_mono(&mut eq, &input[4_800..], BLOCK_FRAMES));
        let bound = max_step(&input) * 4.0 * 1.25;
        assert!(
            max_step(&output) < bound,
            "{} vs {bound}",
            max_step(&output)
        );
        assert!(rms_db(&output[20_000..]) > rms_db(&input[20_000..]) + 11.5);
    }

    #[test]
    fn frequency_sweep_does_not_click() {
        let mut eq = flat_eq();
        set_band(&eq, 3, BiquadFilterKind::Peaking, 500.0, 12.0, 4.0);
        eq.prepare(&spec(1));
        let input = sine(1_000.0, 0.5, 24_000);
        let mut output = run_mono(&mut eq, &input[..4_800], BLOCK_FRAMES);
        set_band(&eq, 3, BiquadFilterKind::Peaking, 4_000.0, 12.0, 4.0);
        output.extend(run_mono(&mut eq, &input[4_800..12_000], BLOCK_FRAMES));
        set_band(&eq, 3, BiquadFilterKind::Peaking, 1_000.0, 12.0, 0.5);
        output.extend(run_mono(&mut eq, &input[12_000..], BLOCK_FRAMES));
        let bound = max_step(&input) * 4.0 * 1.25;
        assert!(
            max_step(&output) < bound,
            "{} vs {bound}",
            max_step(&output)
        );
    }

    #[test]
    fn enabling_and_disabling_a_peaking_band_does_not_click() {
        let mut eq = flat_eq();
        set_band(&eq, 3, BiquadFilterKind::Peaking, 1_000.0, 12.0, 2.0);
        eq.band_params(3).expect("band").enabled.set(false);
        eq.prepare(&spec(1));
        let input = sine(1_000.0, 0.5, 30_000);
        let mut output = run_mono(&mut eq, &input[..4_800], BLOCK_FRAMES);
        eq.band_params(3).expect("band").enabled.set(true);
        output.extend(run_mono(&mut eq, &input[4_800..15_000], BLOCK_FRAMES));
        eq.band_params(3).expect("band").enabled.set(false);
        output.extend(run_mono(&mut eq, &input[15_000..], BLOCK_FRAMES));
        let bound = max_step(&input) * 4.0 * 1.25;
        assert!(
            max_step(&output) < bound,
            "{} vs {bound}",
            max_step(&output)
        );
        assert_eq!(&output[output.len() - 100..], &input[input.len() - 100..]);
    }

    #[test]
    fn enabling_and_disabling_the_high_pass_does_not_click() {
        let mut eq = ParametricEq::new();
        let high_pass = eq.band_params(0).expect("band 0");
        high_pass.enabled.set(false);
        eq.prepare(&spec(1));
        let input = sine(200.0, 0.5, 30_000);
        let mut output = run_mono(&mut eq, &input[..4_800], BLOCK_FRAMES);
        high_pass.enabled.set(true);
        output.extend(run_mono(&mut eq, &input[4_800..15_000], BLOCK_FRAMES));
        high_pass.enabled.set(false);
        output.extend(run_mono(&mut eq, &input[15_000..], BLOCK_FRAMES));
        let bound = max_step(&input) * 1.5;
        assert!(
            max_step(&output) < bound,
            "{} vs {bound}",
            max_step(&output)
        );
    }

    #[test]
    fn fully_disabled_band_clears_its_state() {
        let mut eq = ParametricEq::new();
        eq.prepare(&spec(1));
        let input = sine(100.0, 0.5, 4_800);
        run_mono(&mut eq, &input, BLOCK_FRAMES);
        assert!(!eq.bands[0].state_clear);
        eq.band_params(0).expect("band 0").enabled.set(false);
        run_mono(&mut eq, &input, BLOCK_FRAMES);
        assert!(eq.bands[0].state_clear);
        assert!(eq.bands[0].bypassed);
        assert_eq!(eq.bands[0].filters[0].process_sample(0.0), 0.0);
    }

    #[test]
    fn static_settings_do_no_coefficient_work() {
        let mut eq = ParametricEq::new();
        eq.prepare(&spec(1));
        let params = eq.band_params(3).expect("band 3");
        params.gain_db.set(6.0);
        run_mono(&mut eq, &sine(500.0, 0.3, 4_800), BLOCK_FRAMES);
        let band = &eq.bands[3];
        assert!(!band.is_ramping());
        assert!(!band.coefficients_dirty);
        let before = band.filters[0].coefficients();
        run_mono(&mut eq, &sine(500.0, 0.3, 4_800), BLOCK_FRAMES);
        assert_eq!(eq.bands[3].filters[0].coefficients(), before);
    }

    #[test]
    fn mono_and_stereo_behave_identically_per_channel() {
        let configure = |eq: &ParametricEq| {
            set_band(eq, 2, BiquadFilterKind::Peaking, 900.0, 8.0, 1.5);
            set_band(eq, 5, BiquadFilterKind::Peaking, 3_000.0, -6.0, 3.0);
        };
        let mut mono = ParametricEq::new();
        configure(&mono);
        mono.prepare(&spec(1));
        let mut stereo = ParametricEq::new();
        configure(&stereo);
        stereo.prepare(&spec(2));

        let left_in = test_signal(9_600);
        let mono_out = run_mono(&mut mono, &left_in, BLOCK_FRAMES);

        let mut buffer = AudioBuffer::new(2, BLOCK_FRAMES);
        let mut left_out = Vec::new();
        let mut right_out = Vec::new();
        for chunk in left_in.chunks(BLOCK_FRAMES) {
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            buffer.channel_mut(1).fill(0.0);
            stereo.process(&mut buffer);
            left_out.extend_from_slice(buffer.channel(0));
            right_out.extend_from_slice(buffer.channel(1));
        }
        assert_eq!(left_out, mono_out);
        assert!(right_out.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn output_is_independent_of_block_size() {
        let configure = |eq: &ParametricEq| {
            set_band(eq, 2, BiquadFilterKind::Peaking, 900.0, 8.0, 1.5);
            set_band(eq, 7, BiquadFilterKind::HighShelf, 5_000.0, -5.0, 0.8);
        };
        let input = test_signal(9_600);
        let mut reference: Option<Vec<f32>> = None;
        for block in [1, 7, 64, 480] {
            let mut eq = ParametricEq::new();
            eq.band_params(0).expect("band 0").enabled.set(false);
            eq.prepare(&spec(1));
            let before = run_mono(&mut eq, &input[..960], block);
            configure(&eq);
            eq.band_params(0).expect("band 0").enabled.set(true);
            set_band(&eq, 3, BiquadFilterKind::Notch, 2_000.0, 0.0, 3.0);
            let mut output = before;
            output.extend(run_mono(&mut eq, &input[960..], block));
            match &reference {
                None => reference = Some(output),
                Some(expected) => {
                    // Parameter changes land on the same control-period boundary
                    // only when the change happens at a boundary: 960 = 30 * 32.
                    for (a, b) in output.iter().zip(expected) {
                        assert!((a - b).abs() < 1e-5, "block {block}: {a} vs {b}");
                    }
                }
            }
        }
    }

    #[test]
    fn extreme_settings_keep_the_output_finite() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
            let mut eq = ParametricEq::new();
            for index in 0..EQ_BAND_COUNT {
                let kind = BiquadFilterKind::ALL[index % BiquadFilterKind::ALL.len()];
                set_band(
                    &eq,
                    index,
                    kind,
                    20.0 + 2_500.0 * index as f32,
                    EQ_MAX_GAIN_DB,
                    EQ_MAX_Q,
                );
            }
            eq.prepare(&ProcessSpec {
                sample_rate,
                ..spec(1)
            });
            let mut impulse = vec![0.0; 20_000];
            impulse[0] = 1.0;
            let output = run_mono(&mut eq, &impulse, BLOCK_FRAMES);
            assert!(output.iter().all(|sample| sample.is_finite()));
            let mut sweep = test_signal(20_000);
            sweep.iter_mut().for_each(|sample| *sample *= 0.1);
            let params = eq.params();
            for step in 0..40 {
                for band in &params {
                    band.frequency_hz
                        .set(if step % 2 == 0 { 20.0 } else { 20_000.0 });
                    band.gain_db.set(if step % 3 == 0 {
                        -EQ_MAX_GAIN_DB
                    } else {
                        EQ_MAX_GAIN_DB
                    });
                }
                let output = run_mono(&mut eq, &sweep[..BLOCK_FRAMES], BLOCK_FRAMES);
                assert!(output.iter().all(|sample| sample.is_finite()));
            }
        }
    }

    #[test]
    fn long_silence_leaves_no_denormals() {
        let mut eq = ParametricEq::new();
        set_band(&eq, 3, BiquadFilterKind::Peaking, 200.0, 12.0, 8.0);
        eq.prepare(&spec(1));
        run_mono(&mut eq, &test_signal(BLOCK_FRAMES), BLOCK_FRAMES);
        let silence = vec![0.0; BLOCK_FRAMES];
        for _ in 0..2_000 {
            let output = run_mono(&mut eq, &silence, BLOCK_FRAMES);
            assert!(
                output
                    .iter()
                    .all(|sample| *sample == 0.0 || sample.is_normal())
            );
        }
    }

    #[test]
    fn reset_restores_a_clean_state() {
        let mut eq = ParametricEq::new();
        eq.prepare(&spec(1));
        run_mono(&mut eq, &test_signal(BLOCK_FRAMES), BLOCK_FRAMES);
        eq.reset();
        let output = run_mono(&mut eq, &vec![0.0; BLOCK_FRAMES], BLOCK_FRAMES);
        assert!(output.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn oversized_blocks_and_odd_sizes_never_panic() {
        let mut eq = prepared_eq(2);
        let mut buffer = AudioBuffer::new(2, BLOCK_FRAMES);
        for frames in [0, 1, 31, 32, 33, 479, 480, 10_000] {
            buffer.set_frames(frames);
            eq.process(&mut buffer);
        }
    }
}
