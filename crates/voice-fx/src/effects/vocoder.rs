//! Channel vocoder with an internal carrier (roadmap phase 4).
//!
//! The voice is split by a bank of log-spaced band-pass filters and each band
//! drives an envelope follower. A synthetic carrier (band-limited pulse train
//! blended with white noise) goes through an identical bank and every carrier
//! band is multiplied by the matching voice envelope, then the bands are summed.
//!
//! For intelligibility the output must keep the voice's spectral envelope:
//! both carrier components have a flat spectrum and every carrier band is
//! scaled to unit power, so the level of each output band follows the voice
//! band alone. A sawtooth, whose band power falls with frequency, cost the
//! 1.4-5.6 kHz bands (F2, F3 and consonants) up to 8 dB. Fricatives are
//! detected from the share of voice energy above [`UNVOICED_SPLIT_HZ`] and
//! switch the carrier towards noise, so sibilants stay hiss instead of buzz.
//!
//! ```text
//! voice ─► band-pass bank ─► |x| ─► envelope ─┐
//! carrier ─► band-pass bank ──────────────────× ─► Σ ─► level ─► mix ─► output
//! ```
//!
//! * **Latency:** `0` frames (the dry path is not delayed).
//! * **Bypass:** with `mix == 0` and no ramp the buffer is left untouched.
//! * **Bands:** `bands` is smoothed as a continuous value; band `i` fades in or
//!   out with gain `clamp(bands - i, 0, 1)` and the centre frequencies glide
//!   with it, so changing it mid-stream never allocates or jumps.
//! * **Carrier:** shared by both channels. Its synthesis bank runs once per
//!   frame; only the analysis bank and the envelopes are per channel.
//! * **Level:** [`LEVEL_BASE_GAIN`] was calibrated on a synthetic vowel so the
//!   output RMS is close to the input RMS (see `docs/research/phase-4-vocoder-autotune.md`).

use std::f32::consts::FRAC_PI_2;

use fs_dsp::biquad::{Biquad, BiquadCoefficients};
use fs_dsp::envelope::{one_pole, time_constant_coefficient};
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Fewest analysis/synthesis bands.
pub const BANDS_MIN: f32 = 16.0;
/// Most bands; the processor always owns state for this many.
pub const BANDS_MAX: f32 = 32.0;
/// Default band count.
pub const BANDS_DEFAULT: f32 = 24.0;
/// Lowest carrier fundamental, in hertz.
pub const CARRIER_MIN_HZ: f32 = 50.0;
/// Highest carrier fundamental, in hertz.
pub const CARRIER_MAX_HZ: f32 = 500.0;
/// Default carrier fundamental, in hertz.
pub const CARRIER_DEFAULT_HZ: f32 = 110.0;
/// Default noise amount in the carrier (`0` = pure sawtooth, `1` = pure noise).
pub const NOISE_DEFAULT: f32 = 0.2;
/// Shortest envelope release, in milliseconds.
pub const RELEASE_MIN_MS: f32 = 5.0;
/// Longest envelope release, in milliseconds.
pub const RELEASE_MAX_MS: f32 = 200.0;
/// Default envelope release, in milliseconds.
pub const RELEASE_DEFAULT_MS: f32 = 30.0;
/// Default dry/wet mix (`1` = fully vocoded).
pub const MIX_DEFAULT: f32 = 1.0;
/// Calibrated output gain. With unit-power carrier bands the level hardly
/// depends on the band count (16 to 32 bands measure within 0.8 dB).
pub const LEVEL_BASE_GAIN: f32 = 0.7;

/// Band count of the synthetic vowel [`LEVEL_BASE_GAIN`] was calibrated on.
pub const LEVEL_REFERENCE_BANDS: f32 = 24.0;
/// Lower edge of the first band, in hertz.
pub const BAND_LOW_HZ: f32 = 100.0;
/// Upper edge target for the last band centre, in hertz.
pub const BAND_HIGH_HZ: f32 = 8_000.0;

const MAX_BANDS: usize = BANDS_MAX as usize;
/// Envelope attack. It must average over about a pitch period: a 2 ms
/// attack read the once-per-period bursts of voiced sound in wide high bands
/// as peaks and lifted them by up to 11 dB over narrow low bands.
const ATTACK_MS: f32 = 8.0;
/// The follower smooths power, so its time constants are halved to keep the
/// amplitude release equal to `release_ms`.
const POWER_TIME_SCALE: f32 = 0.5;
const SMOOTHING_SECONDS: f32 = 0.020;
const BANDS_SMOOTHING_SECONDS: f32 = 0.050;
const COEFFICIENT_UPDATE_FRAMES: usize = 48;
const MAX_FREQUENCY_FRACTION: f32 = 0.45;
const INPUT_LIMIT: f32 = 16.0;
const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const NOISE_SEED: u32 = 0x9E37_79B9;
/// Variance of the uniform white noise in `-1..=1`.
const UNIFORM_NOISE_VARIANCE: f32 = 1.0 / 3.0;
/// Bands centred at or above this frequency count as the fricative region.
pub const UNVOICED_SPLIT_HZ: f32 = 2_000.0;
/// Share of band energy above [`UNVOICED_SPLIT_HZ`] where the carrier starts
/// to turn into noise, and where it is fully noise. Vowels measure below the
/// first, sibilants above the second.
const UNVOICED_SHARE_START: f32 = 0.35;
const UNVOICED_SHARE_FULL: f32 = 0.6;
/// Smoothing of the voiced/unvoiced decision.
const UNVOICED_SMOOTHING_MS: f32 = 5.0;
/// Below this total band energy the decision is held (silence).
const UNVOICED_MIN_ENERGY: f32 = 1.0e-10;

/// Lock-free parameters for [`Vocoder`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct VocoderParams {
    /// Number of bands (`BANDS_MIN..=BANDS_MAX`), rounded to an integer.
    pub bands: FloatParam,
    /// Carrier fundamental in hertz (`CARRIER_MIN_HZ..=CARRIER_MAX_HZ`).
    pub carrier_hz: FloatParam,
    /// Noise share of the carrier (`0.0..=1.0`), power-preserving crossfade.
    pub noise: FloatParam,
    /// Envelope release in milliseconds (`RELEASE_MIN_MS..=RELEASE_MAX_MS`).
    pub release_ms: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl VocoderParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            bands: FloatParam::new(BANDS_DEFAULT, BANDS_MIN, BANDS_MAX),
            carrier_hz: FloatParam::new(CARRIER_DEFAULT_HZ, CARRIER_MIN_HZ, CARRIER_MAX_HZ),
            noise: FloatParam::new(NOISE_DEFAULT, 0.0, 1.0),
            release_ms: FloatParam::new(RELEASE_DEFAULT_MS, RELEASE_MIN_MS, RELEASE_MAX_MS),
            mix: FloatParam::new(MIX_DEFAULT, 0.0, 1.0),
        }
    }
}

impl Default for VocoderParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Q of each of the two cascaded sections that keeps the cascade's -3 dB
/// width equal to one section's at the design Q: sqrt(sqrt(2) - 1).
const CASCADE_Q_FACTOR: f32 = 0.643_594_3;

/// A fourth-order band-pass: two identical second-order sections. One section
/// falls only 6 dB per octave, so strong vowel formants leaked into distant
/// bands' envelopes and, with a flat carrier, lit up the top bands.
#[derive(Clone, Copy, Default)]
struct BandFilter {
    sections: [Biquad; 2],
}

impl BandFilter {
    fn set_coefficients(&mut self, coefficients: BiquadCoefficients) {
        for section in &mut self.sections {
            section.set_coefficients(coefficients);
        }
    }

    fn reset(&mut self) {
        for section in &mut self.sections {
            section.reset();
        }
    }

    #[inline]
    fn process_sample(&mut self, sample: f32) -> f32 {
        let first = self.sections[0].process_sample(sample);
        self.sections[1].process_sample(first)
    }
}

/// Per-channel voice analysis state.
#[derive(Clone, Copy)]
struct Analysis {
    filters: [BandFilter; MAX_BANDS],
    envelopes: [f32; MAX_BANDS],
}

impl Analysis {
    fn new() -> Self {
        Self {
            filters: [BandFilter::default(); MAX_BANDS],
            envelopes: [0.0; MAX_BANDS],
        }
    }

    fn reset(&mut self) {
        for filter in &mut self.filters {
            filter.reset();
        }
        self.envelopes = [0.0; MAX_BANDS];
    }

    fn reset_band(&mut self, band: usize) {
        if let (Some(filter), Some(envelope)) =
            (self.filters.get_mut(band), self.envelopes.get_mut(band))
        {
            filter.reset();
            *envelope = 0.0;
        }
    }
}

/// Channel vocoder implementing [`Processor`].
pub struct Vocoder {
    params: VocoderParams,
    sample_rate: f32,
    channels: usize,
    analysis: [Analysis; MAX_CHANNELS],
    synthesis: [BandFilter; MAX_BANDS],
    band_gain: [f32; MAX_BANDS],
    active_bands: usize,
    first_unvoiced_band: usize,
    unvoiced: f32,
    unvoiced_coefficient: f32,
    previous_saw: f32,
    level_gain: f32,
    designed_bands: f32,
    frames_since_design: usize,
    bands: SmoothedValue,
    carrier_hz: SmoothedValue,
    noise: SmoothedValue,
    mix: SmoothedValue,
    phase: f32,
    noise_state: u32,
    attack_coefficient: f32,
    release_coefficient: f32,
    bypassed: bool,
}

impl Vocoder {
    /// Creates a vocoder with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(VocoderParams::new())
    }

    /// Creates a vocoder controlled by `params`. Allocates.
    pub fn with_params(params: VocoderParams) -> Self {
        let mut vocoder = Self {
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            channels: 1,
            analysis: [Analysis::new(); MAX_CHANNELS],
            synthesis: [BandFilter::default(); MAX_BANDS],
            band_gain: [0.0; MAX_BANDS],
            active_bands: 0,
            first_unvoiced_band: MAX_BANDS,
            unvoiced: 0.0,
            unvoiced_coefficient: 0.0,
            previous_saw: 0.0,
            level_gain: LEVEL_BASE_GAIN,
            designed_bands: 0.0,
            frames_since_design: 0,
            bands: SmoothedValue::new(params.bands.get().round(), BANDS_SMOOTHING_SECONDS),
            carrier_hz: SmoothedValue::new(params.carrier_hz.get(), SMOOTHING_SECONDS),
            noise: SmoothedValue::new(params.noise.get(), SMOOTHING_SECONDS),
            mix: SmoothedValue::new(params.mix.get(), SMOOTHING_SECONDS),
            phase: 0.0,
            noise_state: NOISE_SEED,
            attack_coefficient: 0.0,
            release_coefficient: 0.0,
            bypassed: false,
            params,
        };
        vocoder.update_time_constants();
        vocoder.design_bands(vocoder.bands.current());
        vocoder
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> VocoderParams {
        self.params.clone()
    }

    fn update_time_constants(&mut self) {
        self.attack_coefficient =
            time_constant_coefficient(POWER_TIME_SCALE * ATTACK_MS, self.sample_rate);
        self.unvoiced_coefficient =
            time_constant_coefficient(UNVOICED_SMOOTHING_MS, self.sample_rate);
        self.release_coefficient = time_constant_coefficient(
            POWER_TIME_SCALE * self.params.release_ms.get(),
            self.sample_rate,
        );
    }

    fn follow_parameters(&mut self) {
        self.bands.set_target(self.params.bands.get().round());
        self.carrier_hz.set_target(self.params.carrier_hz.get());
        self.noise.set_target(self.params.noise.get());
        self.mix.set_target(self.params.mix.get());
        self.release_coefficient = time_constant_coefficient(
            POWER_TIME_SCALE * self.params.release_ms.get(),
            self.sample_rate,
        );
    }

    /// Redesigns the shared band layout for a continuous band count.
    fn design_bands(&mut self, band_count: f32) {
        let band_count = band_count.clamp(2.0, BANDS_MAX);
        let high = BAND_HIGH_HZ.min(self.sample_rate * MAX_FREQUENCY_FRACTION);
        let ratio = f64::from(high / BAND_LOW_HZ).powf(1.0 / f64::from(band_count - 1.0));
        let half_ratio = ratio.sqrt();
        let quality = (1.0 / (half_ratio - 1.0 / half_ratio)) as f32 * CASCADE_Q_FACTOR;
        let active = band_count.ceil() as usize;
        let mut centre = f64::from(BAND_LOW_HZ);
        self.first_unvoiced_band = MAX_BANDS;
        for band in 0..MAX_BANDS {
            if band >= active {
                self.band_gain[band] = 0.0;
                for analysis in &mut self.analysis {
                    analysis.reset_band(band);
                }
                if let Some(filter) = self.synthesis.get_mut(band) {
                    filter.reset();
                }
                continue;
            }
            let coefficients =
                BiquadCoefficients::band_pass(self.sample_rate, (centre as f32).min(high), quality);
            for analysis in &mut self.analysis {
                if let Some(filter) = analysis.filters.get_mut(band) {
                    filter.set_coefficients(coefficients);
                }
            }
            if let Some(filter) = self.synthesis.get_mut(band) {
                filter.set_coefficients(coefficients);
            }
            // The carrier has a flat spectrum with the power density of
            // unit-variance white noise, so a band passes power in proportion
            // to its equivalent noise bandwidth (pi * f0 / 4Q for two sections).
            let centre_hz = (centre as f32).min(high);
            let noise_bandwidth = std::f32::consts::PI * centre_hz / (4.0 * quality);
            let unit_power = (0.5 * self.sample_rate / noise_bandwidth).sqrt();
            // Two sections put neighbouring bands about 180 degrees apart where
            // they cross, so the coherent sum of the carrier bands cancelled
            // between centres; alternating polarity makes neighbours add.
            let polarity = if band % 2 == 0 { 1.0 } else { -1.0 };
            self.band_gain[band] =
                (band_count - band as f32).clamp(0.0, 1.0) * unit_power * polarity;
            if centre_hz >= UNVOICED_SPLIT_HZ && self.first_unvoiced_band == MAX_BANDS {
                self.first_unvoiced_band = band;
            }
            centre *= ratio;
        }
        self.active_bands = active;
        self.level_gain = LEVEL_BASE_GAIN;
        self.designed_bands = band_count;
        self.frames_since_design = 0;
    }

    fn reset_state(&mut self) {
        for analysis in &mut self.analysis {
            analysis.reset();
        }
        for filter in &mut self.synthesis {
            filter.reset();
        }
        self.unvoiced = 0.0;
    }

    /// Next carrier sample: a band-limited pulse train (the difference of a
    /// polyBLEP sawtooth) crossfaded with white noise. Both have a flat
    /// spectrum with the power density of unit-variance white noise.
    #[inline]
    fn next_carrier(&mut self, carrier_hz: f32, noise_amount: f32) -> f32 {
        let increment = (carrier_hz / self.sample_rate).clamp(1.0e-6, 0.5);
        let saw = 2.0 * self.phase - 1.0 - poly_blep(self.phase, increment);
        self.phase += increment;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        // Differencing turns the sawtooth's 2/(pi n) harmonics into a flat
        // 4 * increment; 1/sqrt(4 * increment) gives each harmonic the power
        // white noise has in carrier_hz of bandwidth.
        let pulse = (saw - self.previous_saw) / (4.0 * increment).sqrt();
        self.previous_saw = saw;
        self.noise_state ^= self.noise_state << 13;
        self.noise_state ^= self.noise_state >> 17;
        self.noise_state ^= self.noise_state << 5;
        let noise =
            (self.noise_state as f32 / u32::MAX as f32 * 2.0 - 1.0) / UNIFORM_NOISE_VARIANCE.sqrt();
        let angle = noise_amount * FRAC_PI_2;
        pulse * angle.cos() + noise * angle.sin()
    }

    /// Vocodes one frame; `samples` holds the first `self.channels` inputs.
    #[inline]
    fn process_frame(&mut self, samples: [f32; MAX_CHANNELS], mix: f32) -> [f32; MAX_CHANNELS] {
        let carrier_hz = self.carrier_hz.next();
        let noise_amount = self.noise.next().max(self.unvoiced);
        let carrier = self.next_carrier(carrier_hz, noise_amount);
        let mut carrier_bands = [0.0_f32; MAX_BANDS];
        for ((slot, filter), gain) in carrier_bands
            .iter_mut()
            .zip(self.synthesis.iter_mut())
            .zip(self.band_gain.iter())
            .take(self.active_bands)
        {
            *slot = filter.process_sample(carrier) * gain;
        }
        let mut output = samples;
        let mut high_share = None::<f32>;
        for (channel, out) in output.iter_mut().enumerate().take(self.channels) {
            let dry = sanitize(samples[channel]);
            let Some(analysis) = self.analysis.get_mut(channel) else {
                continue;
            };
            let mut wet = 0.0;
            let (mut total, mut high) = (0.0_f32, 0.0_f32);
            for (band, ((filter, envelope), carrier_band)) in analysis
                .filters
                .iter_mut()
                .zip(analysis.envelopes.iter_mut())
                .zip(carrier_bands.iter())
                .take(self.active_bands)
                .enumerate()
            {
                // Follow power, not magnitude: a peak follower reads noise-like
                // bands (fricatives, high bands) several dB louder than tonal
                // ones and tilts the output spectrum.
                let band_sample = filter.process_sample(dry);
                let power = band_sample * band_sample;
                let coefficient = if power > *envelope {
                    self.attack_coefficient
                } else {
                    self.release_coefficient
                };
                *envelope = flush(one_pole(*envelope, power, coefficient));
                wet += carrier_band * envelope.sqrt();
                let energy = *envelope;
                total += energy;
                if band >= self.first_unvoiced_band {
                    high += energy;
                }
            }
            if total > UNVOICED_MIN_ENERGY {
                let share = high / total;
                high_share = Some(high_share.map_or(share, |other| other.max(share)));
            }
            let wet = sanitize(wet * self.level_gain);
            *out = dry + (wet - dry) * mix;
        }
        if let Some(share) = high_share {
            let target = ((share - UNVOICED_SHARE_START)
                / (UNVOICED_SHARE_FULL - UNVOICED_SHARE_START))
                .clamp(0.0, 1.0);
            self.unvoiced = flush(one_pole(self.unvoiced, target, self.unvoiced_coefficient));
        }
        output
    }
}

impl Default for Vocoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Vocoder {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = if spec.sample_rate.is_finite() && spec.sample_rate > 0.0 {
            spec.sample_rate
        } else {
            DEFAULT_SAMPLE_RATE_HZ
        };
        self.channels = spec.channels.clamp(1, MAX_CHANNELS);
        for smoothed in [
            &mut self.bands,
            &mut self.carrier_hz,
            &mut self.noise,
            &mut self.mix,
        ] {
            smoothed.prepare(self.sample_rate);
        }
        self.follow_parameters();
        self.bands.snap_to_target();
        self.carrier_hz.snap_to_target();
        self.noise.snap_to_target();
        self.mix.snap_to_target();
        self.update_time_constants();
        self.reset_state();
        self.design_bands(self.bands.current());
        self.phase = 0.0;
        self.previous_saw = 0.0;
        self.bypassed = false;
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            if !self.bypassed {
                self.reset_state();
                self.bypassed = true;
            }
            self.carrier_hz.skip(frames);
            self.noise.skip(frames);
            self.bands.skip(frames);
            return;
        }
        self.bypassed = false;
        let (left, right) = buffer.split_stereo_mut();
        for (frame, left_sample) in left.iter_mut().enumerate() {
            let band_count = self.bands.next();
            self.frames_since_design += 1;
            if band_count != self.designed_bands
                && (self.frames_since_design >= COEFFICIENT_UPDATE_FRAMES
                    || !self.bands.is_smoothing())
            {
                self.design_bands(band_count);
            }
            let mix = self.mix.next();
            let right_input = right.get(frame).copied().unwrap_or(0.0);
            let output = self.process_frame([*left_sample, right_input], mix);
            *left_sample = output[0];
            if let Some(right_sample) = right.get_mut(frame) {
                *right_sample = output[1];
            }
        }
    }

    fn reset(&mut self) {
        self.reset_state();
        self.phase = 0.0;
        self.previous_saw = 0.0;
        self.noise_state = NOISE_SEED;
        self.bands.snap_to_target();
        self.carrier_hz.snap_to_target();
        self.noise.snap_to_target();
        self.mix.snap_to_target();
        let band_count = self.bands.current();
        if band_count != self.designed_bands {
            self.design_bands(band_count);
        }
    }

    fn latency_frames(&self) -> usize {
        0
    }
}

/// Two-sample polynomial band-limited step correction for a rising sawtooth.
#[inline]
fn poly_blep(phase: f32, increment: f32) -> f32 {
    if increment <= 0.0 {
        return 0.0;
    }
    if phase < increment {
        let t = phase / increment;
        t + t - t * t - 1.0
    } else if phase > 1.0 - increment {
        let t = (phase - 1.0) / increment;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

#[inline]
fn sanitize(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-INPUT_LIMIT, INPUT_LIMIT)
    } else {
        0.0
    }
}

#[inline]
fn flush(value: f32) -> f32 {
    if value.abs() < 1.0e-20 { 0.0 } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_dsp::processor::AudioBuffer;

    fn prepared(channels: usize) -> (Vocoder, AudioBuffer) {
        let mut vocoder = Vocoder::new();
        let spec = ProcessSpec {
            sample_rate: 48_000.0,
            max_block_frames: 480,
            channels,
        };
        vocoder.prepare(&spec);
        (vocoder, AudioBuffer::for_spec(&spec))
    }

    #[test]
    fn poly_blep_is_zero_away_from_the_discontinuity() {
        assert_eq!(poly_blep(0.5, 0.01), 0.0);
        assert!(poly_blep(0.001, 0.01).abs() <= 1.0);
        assert_eq!(poly_blep(0.5, 0.0), 0.0);
    }

    #[test]
    fn silence_stays_silent_in_stereo() {
        let (mut vocoder, mut buffer) = prepared(2);
        for _ in 0..50 {
            buffer.clear();
            vocoder.process(&mut buffer);
            assert!(buffer.channel(0).iter().all(|s| s.abs() < 1.0e-6));
            assert!(buffer.channel(1).iter().all(|s| s.abs() < 1.0e-6));
        }
    }

    #[test]
    fn band_gains_follow_the_continuous_band_count() {
        let mut vocoder = Vocoder::new();
        vocoder.design_bands(16.5);
        assert_eq!(vocoder.active_bands, 17);
        // Gains also hold the unit-power scale (falling with frequency) and
        // alternate polarity; the half-faded band is the smallest.
        let gain = vocoder.band_gain;
        assert!(gain[14] > 0.0 && gain[15] < 0.0 && gain[16] > 0.0);
        assert!(gain[15].abs() < gain[14] && gain[16] < 0.6 * gain[15].abs());
        assert_eq!(gain[17], 0.0);
    }
}
