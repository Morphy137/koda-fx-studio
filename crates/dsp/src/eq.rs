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
mod tests;
