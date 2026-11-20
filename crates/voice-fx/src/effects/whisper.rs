//! Whisper voice effect via a 14-band formant-tracking filter bank.
//!
//! [`Whisper`] replaces periodic vocal-fold excitation with turbulent breath
//! noise while preserving speech intelligibility. The input voice is analysed
//! by 14 logarithmically spaced band-pass filters across `150..=6500 Hz`;
//! each band's smoothed RMS power envelope modulates a matching band of
//! deterministic `xorshift32` breath noise. A de-voiced high-pass articulation
//! layer blends in at lower `breathiness` settings, followed by a tunable
//! low-pass `tone_hz` filter.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬─────────────────────────────────────────────────────────────┬─► (mix) ─► output
//!        ├─► [14-band BP] ─► [RMS env] ─┐                              │
//!        │   [xorshift32] ─► [14-band BP] ┴─► (× & Σ) ─┐               │
//!        └─► [de-voice HP] ────────────────────────────┴─► [tone LP] ──┘
//! ```
//!
//! * **Latency:** `0` frames.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).
//! * **Silence guarantee:** breath noise is strictly gated by the per-band
//!   voice RMS envelopes, so silence in always produces exact silence out.

use std::f32::consts::{FRAC_1_SQRT_2, PI};

use fs_dsp::biquad::{Biquad, BiquadCoefficients};
use fs_dsp::envelope::{one_pole, time_constant_coefficient};
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Number of logarithmically spaced formant bands.
pub const NUM_BANDS: usize = 14;
/// Lowest band centre frequency, in hertz.
pub const BAND_LOW_HZ: f32 = 150.0;
/// Highest band centre frequency, in hertz.
pub const BAND_HIGH_HZ: f32 = 6_500.0;

/// Minimum breathiness (`0.0` = airy de-voiced whisper).
pub const BREATHINESS_MIN: f32 = 0.0;
/// Maximum breathiness (`1.0` = pure formant-modulated breath noise).
pub const BREATHINESS_MAX: f32 = 1.0;
/// Default breathiness.
pub const BREATHINESS_DEFAULT: f32 = 0.75;

/// Lowest post-whisper tone low-pass cutoff, in hertz.
pub const TONE_MIN_HZ: f32 = 1_200.0;
/// Highest post-whisper tone low-pass cutoff, in hertz.
pub const TONE_MAX_HZ: f32 = 6_000.0;
/// Default post-whisper tone low-pass cutoff, in hertz.
pub const TONE_DEFAULT_HZ: f32 = 3_200.0;

/// Default dry/wet mix (`0.0` = dry, `1.0` = full whisper).
pub const DEFAULT_MIX: f32 = 1.0;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;
/// Frames between low-pass biquad coefficient updates while `tone_hz` ramps.
pub const CONTROL_INTERVAL_FRAMES: usize = 32;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const ENV_ATTACK_MS: f32 = 4.0;
const ENV_RELEASE_MS: f32 = 18.0;
const POWER_TIME_SCALE: f32 = 0.5;
const DEVOICE_HP_HZ: f32 = 750.0;
const WHISPER_LEVEL_GAIN: f32 = 0.85;
const DENORMAL_FLOOR: f32 = 1.0e-24;
const INPUT_LIMIT: f32 = 1_000.0;

const SEED_LEFT: u32 = 0x517C_C1B7;
const SEED_RIGHT: u32 = 0x27D4_EB2F;

/// Lock-free parameters for [`Whisper`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct WhisperParams {
    /// Breath noise intensity (`0.0..=1.0`, default `0.75`).
    pub breathiness: FloatParam,
    /// Post low-pass filter cutoff in hertz (`1200.0..=6000.0`, default `3200.0`).
    pub tone_hz: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`, default `1.0`).
    pub mix: FloatParam,
}

impl WhisperParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            breathiness: FloatParam::new(BREATHINESS_DEFAULT, BREATHINESS_MIN, BREATHINESS_MAX),
            tone_hz: FloatParam::new(TONE_DEFAULT_HZ, TONE_MIN_HZ, TONE_MAX_HZ),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for WhisperParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Deterministic `xorshift32` noise source (zero allocations, zero OS calls).
#[derive(Debug, Clone, Copy)]
struct DeterministicNoise {
    seed: u32,
    state: u32,
}

impl DeterministicNoise {
    fn new(seed: u32) -> Self {
        let non_zero = if seed == 0 { 1 } else { seed };
        Self {
            seed: non_zero,
            state: non_zero,
        }
    }

    fn reset(&mut self) {
        self.state = self.seed;
    }

    #[inline]
    fn next_unit_power(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        // Uniform in [-1, 1) scaled by sqrt(3) so variance is 1.0.
        let bipolar = (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0;
        bipolar * 1.732_050_8
    }
}

#[derive(Debug, Clone, Copy)]
struct ChannelState {
    analysis_bands: [Biquad; NUM_BANDS],
    noise_bands: [Biquad; NUM_BANDS],
    envelopes: [f32; NUM_BANDS],
    devoice_hp: Biquad,
    tone_lp: Biquad,
    noise: DeterministicNoise,
}

impl ChannelState {
    fn new(seed: u32) -> Self {
        Self {
            analysis_bands: [Biquad::new(BiquadCoefficients::IDENTITY); NUM_BANDS],
            noise_bands: [Biquad::new(BiquadCoefficients::IDENTITY); NUM_BANDS],
            envelopes: [0.0; NUM_BANDS],
            devoice_hp: Biquad::new(BiquadCoefficients::IDENTITY),
            tone_lp: Biquad::new(BiquadCoefficients::IDENTITY),
            noise: DeterministicNoise::new(seed),
        }
    }

    fn set_band_coefficients(&mut self, coeffs: &[BiquadCoefficients; NUM_BANDS]) {
        for (i, &c) in coeffs.iter().enumerate() {
            self.analysis_bands[i].set_coefficients(c);
            self.noise_bands[i].set_coefficients(c);
        }
    }

    fn set_devoice_hp(&mut self, coeffs: BiquadCoefficients) {
        self.devoice_hp.set_coefficients(coeffs);
    }

    fn set_tone_lp(&mut self, coeffs: BiquadCoefficients) {
        self.tone_lp.set_coefficients(coeffs);
    }

    fn reset(&mut self) {
        for b in 0..NUM_BANDS {
            self.analysis_bands[b].reset();
            self.noise_bands[b].reset();
            self.envelopes[b] = 0.0;
        }
        self.devoice_hp.reset();
        self.tone_lp.reset();
        self.noise.reset();
    }

    #[inline]
    fn process_wet(
        &mut self,
        dry: f32,
        breathiness: f32,
        attack_coeff: f32,
        release_coeff: f32,
        band_gains: &[f32; NUM_BANDS],
    ) -> f32 {
        let white = self.noise.next_unit_power();
        let mut breath_sum = 0.0_f32;

        for b in 0..NUM_BANDS {
            let voice_band = self.analysis_bands[b].process_sample(dry);
            let power = voice_band * voice_band;
            let env = &mut self.envelopes[b];
            let coeff = if power > *env {
                attack_coeff
            } else {
                release_coeff
            };
            *env = flush_denormal(one_pole(*env, power, coeff));

            let noise_band = self.noise_bands[b].process_sample(white) * band_gains[b];
            breath_sum += noise_band * env.sqrt();
        }

        let airy_voice = self.devoice_hp.process_sample(dry);
        let voice_weight = (1.0 - breathiness) * 0.65;
        let breath_weight = (0.35 + 0.65 * breathiness) * WHISPER_LEVEL_GAIN;
        let combined = airy_voice * voice_weight + breath_sum * breath_weight;

        flush_denormal(self.tone_lp.process_sample(combined))
    }
}

#[inline]
fn flush_denormal(value: f32) -> f32 {
    if value.abs() < DENORMAL_FLOOR {
        0.0
    } else {
        value
    }
}

#[inline]
fn sanitize_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-INPUT_LIMIT, INPUT_LIMIT)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_sample_rate(sample_rate: f32) -> f32 {
    if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate
    } else {
        DEFAULT_SAMPLE_RATE_HZ
    }
}

/// Formant-tracking whisper processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Whisper {
    params: WhisperParams,
    sample_rate: f32,
    channels: [ChannelState; MAX_CHANNELS],
    band_gains: [f32; NUM_BANDS],
    attack_coeff: f32,
    release_coeff: f32,
    breathiness: SmoothedValue,
    log_tone_hz: SmoothedValue,
    mix: SmoothedValue,
    applied_tone_hz: f32,
    control_countdown: usize,
}

impl Whisper {
    /// Creates a whisper processor with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(WhisperParams::new())
    }

    /// Creates a whisper processor controlled by `params`. Allocates.
    pub fn with_params(params: WhisperParams) -> Self {
        let initial_breath = params
            .breathiness
            .get()
            .clamp(BREATHINESS_MIN, BREATHINESS_MAX);
        let initial_tone = params.tone_hz.get().clamp(TONE_MIN_HZ, TONE_MAX_HZ);
        let initial_mix = params.mix.get().clamp(0.0, 1.0);

        let mut whisper = Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            channels: [ChannelState::new(SEED_LEFT), ChannelState::new(SEED_RIGHT)],
            band_gains: [0.0; NUM_BANDS],
            attack_coeff: 0.0,
            release_coeff: 0.0,
            breathiness: SmoothedValue::new(initial_breath, SMOOTHING_SECONDS),
            log_tone_hz: SmoothedValue::new(initial_tone.ln(), SMOOTHING_SECONDS),
            mix: SmoothedValue::new(initial_mix, SMOOTHING_SECONDS),
            applied_tone_hz: 0.0,
            control_countdown: 0,
        };
        whisper.design_filter_bank();
        whisper.apply_tone_frequency(initial_tone);
        whisper
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> WhisperParams {
        self.params.clone()
    }

    fn design_filter_bank(&mut self) {
        self.attack_coeff =
            time_constant_coefficient(POWER_TIME_SCALE * ENV_ATTACK_MS, self.sample_rate);
        self.release_coeff =
            time_constant_coefficient(POWER_TIME_SCALE * ENV_RELEASE_MS, self.sample_rate);

        let max_freq = (self.sample_rate * 0.45).max(BAND_LOW_HZ + 100.0);
        let high = BAND_HIGH_HZ.min(max_freq);
        let step_ratio =
            f64::from(high / BAND_LOW_HZ).powf(1.0 / (NUM_BANDS.saturating_sub(1)) as f64);
        let half_ratio = step_ratio.sqrt();
        let q = (1.0 / (half_ratio - 1.0 / half_ratio)) as f32;

        let mut coeffs = [BiquadCoefficients::IDENTITY; NUM_BANDS];
        let mut centre = f64::from(BAND_LOW_HZ);

        for (b, slot) in coeffs.iter_mut().enumerate() {
            let f0 = (centre as f32).min(high);
            *slot = BiquadCoefficients::band_pass(self.sample_rate, f0, q);

            // Equivalent noise bandwidth of a 2nd-order 0-dB-peak bandpass is
            // (pi / 2) * (f0 / Q). Scale each noise band to unit power and
            // alternate polarity so neighbouring bands sum without cancelling.
            let enbw = 0.5 * PI * f0 / q;
            let unit_power = (0.5 * self.sample_rate / enbw).sqrt();
            let polarity = if b % 2 == 0 { 1.0 } else { -1.0 };
            self.band_gains[b] = unit_power * polarity;

            centre *= step_ratio;
        }

        let hp = BiquadCoefficients::high_pass(
            self.sample_rate,
            DEVOICE_HP_HZ.min(max_freq),
            FRAC_1_SQRT_2,
        );
        for channel in &mut self.channels {
            channel.set_band_coefficients(&coeffs);
            channel.set_devoice_hp(hp);
        }
    }

    fn apply_tone_frequency(&mut self, tone_hz: f32) {
        let clamped = tone_hz.clamp(TONE_MIN_HZ, TONE_MAX_HZ);
        if (clamped - self.applied_tone_hz).abs() < 1e-3 {
            return;
        }
        self.applied_tone_hz = clamped;
        let lp = BiquadCoefficients::low_pass(self.sample_rate, clamped, FRAC_1_SQRT_2);
        for channel in &mut self.channels {
            channel.set_tone_lp(lp);
        }
    }

    fn follow_parameters(&mut self) {
        self.breathiness.set_target(
            self.params
                .breathiness
                .get()
                .clamp(BREATHINESS_MIN, BREATHINESS_MAX),
        );
        let tone = self.params.tone_hz.get().clamp(TONE_MIN_HZ, TONE_MAX_HZ);
        self.log_tone_hz.set_target(tone.ln());
        self.mix.set_target(self.params.mix.get().clamp(0.0, 1.0));
    }
}

impl Default for Whisper {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Whisper {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.breathiness.prepare(self.sample_rate);
        self.log_tone_hz.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.follow_parameters();
        self.breathiness.snap_to_target();
        self.log_tone_hz.snap_to_target();
        self.mix.snap_to_target();

        self.design_filter_bank();
        self.applied_tone_hz = 0.0;
        self.apply_tone_frequency(self.log_tone_hz.current().exp());
        self.control_countdown = CONTROL_INTERVAL_FRAMES;
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.breathiness.skip(frames);
            self.log_tone_hz.skip(frames);
            return;
        }

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();
        let attack = self.attack_coeff;
        let release = self.release_coeff;

        for frame in 0..frames {
            let tone_hz = self.log_tone_hz.next().exp();
            if self.control_countdown == 0 {
                self.control_countdown = CONTROL_INTERVAL_FRAMES;
                self.apply_tone_frequency(tone_hz);
            }
            self.control_countdown -= 1;

            let breathiness = self.breathiness.next();
            let mix = self.mix.next();

            let dry_left = sanitize_sample(left[frame]);
            let wet_left = self.channels[0].process_wet(
                dry_left,
                breathiness,
                attack,
                release,
                &self.band_gains,
            );
            if mix > 0.0 {
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
            }

            if has_right {
                let dry_right = sanitize_sample(right[frame]);
                let wet_right = self.channels[1].process_wet(
                    dry_right,
                    breathiness,
                    attack,
                    release,
                    &self.band_gains,
                );
                if mix > 0.0 {
                    right[frame] = if mix >= 1.0 {
                        wet_right
                    } else {
                        dry_right * (1.0 - mix) + wet_right * mix
                    };
                }
            }
        }
    }

    fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.reset();
        }
        self.breathiness.snap_to_target();
        self.log_tone_hz.snap_to_target();
        self.mix.snap_to_target();
        self.apply_tone_frequency(self.log_tone_hz.current().exp());
        self.control_countdown = CONTROL_INTERVAL_FRAMES;
    }

    fn latency_frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const SAMPLE_RATE_HZ: f32 = 48_000.0;
    const MAX_FRAMES: usize = 480;
    const SPEC: ProcessSpec = ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: MAX_FRAMES,
        channels: 1,
    };

    fn make_whisper(breathiness: f32, tone_hz: f32, mix: f32, channels: usize) -> Whisper {
        let params = WhisperParams::new();
        params.breathiness.set(breathiness);
        params.tone_hz.set(tone_hz);
        params.mix.set(mix);
        let mut whisper = Whisper::with_params(params);
        whisper.prepare(&ProcessSpec { channels, ..SPEC });
        whisper
    }

    fn run_mono(processor: &mut Whisper, input: &[f32], block_size: usize) -> Vec<f32> {
        let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
        let mut output = Vec::with_capacity(input.len());
        for chunk in input.chunks(block_size) {
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            processor.process(&mut buffer);
            output.extend_from_slice(buffer.channel(0));
        }
        output
    }

    fn sine(frequency_hz: f32, peak: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| {
                let phase = TAU * f64::from(frequency_hz) * i as f64 / f64::from(SAMPLE_RATE_HZ);
                peak * phase.sin() as f32
            })
            .collect()
    }

    fn rms(signal: &[f32]) -> f32 {
        let energy: f64 = signal.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        (energy / signal.len() as f64).sqrt() as f32
    }

    #[test]
    fn mix_zero_is_bit_exact_bypass() {
        let mut whisper = make_whisper(1.0, 3_200.0, 0.0, 1);
        assert_eq!(whisper.latency_frames(), 0);
        let mut input = sine(440.0, 0.7, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut whisper, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn silence_in_yields_exact_silence_out() {
        let mut whisper = make_whisper(1.0, 6_000.0, 1.0, 1);
        let silence = vec![0.0_f32; 4_800];
        let output = run_mono(&mut whisper, &silence, 240);
        assert!(output.iter().all(|&s| s == 0.0));

        // Also verify decay to exact silence after voiced input stops.
        run_mono(&mut whisper, &sine(900.0, 0.8, 4_800), 240);
        let tail = run_mono(&mut whisper, &vec![0.0_f32; 48_000], 480);
        assert!(tail.iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(tail[tail.len() - 1_000..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn voiced_input_generates_formant_tracked_breath_noise() {
        let mut whisper = make_whisper(1.0, 5_000.0, 1.0, 1);
        let input = sine(1_200.0, 0.6, 9_600);
        let output = run_mono(&mut whisper, &input, 240);

        let out_rms = rms(&output[2_400..]);
        assert!(
            out_rms > 0.05 && out_rms < 1.5,
            "unexpected whisper RMS: {out_rms}"
        );

        // Deterministic noise repeats identically after reset().
        whisper.reset();
        let output_again = run_mono(&mut whisper, &input, 240);
        assert_eq!(output, output_again);
    }

    #[test]
    fn tone_filter_shapes_high_frequency_energy() {
        // Excite a high formant band (~4 kHz) and compare dark (1200 Hz) vs bright (6000 Hz) tone.
        let input = sine(3_800.0, 0.6, 9_600);
        let dark_out = run_mono(&mut make_whisper(1.0, TONE_MIN_HZ, 1.0, 1), &input, 240);
        let bright_out = run_mono(&mut make_whisper(1.0, TONE_MAX_HZ, 1.0, 1), &input, 240);

        let dark_rms = rms(&dark_out[2_400..]);
        let bright_rms = rms(&bright_out[2_400..]);
        assert!(
            dark_rms < bright_rms * 0.45,
            "expected dark tone ({dark_rms}) to attenuate 3.8 kHz band vs bright ({bright_rms})"
        );
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut whisper = make_whisper(1.0, TONE_MAX_HZ, 1.0, 1);
        let input: Vec<f32> = [
            1.0,
            -1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1.0e20,
            -1.0e20,
        ]
        .into_iter()
        .cycle()
        .take(4_000)
        .collect();
        let output = run_mono(&mut whisper, &input, 200);
        assert!(output.iter().all(|s| s.is_finite() && s.abs() < 10_000.0));
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(800.0, 0.5, 2_000);
        let reference = run_mono(&mut make_whisper(0.75, 3_200.0, 0.9, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_whisper(0.75, 3_200.0, 0.9, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn stereo_processes_both_channels() {
        let mut stereo = make_whisper(0.8, 3_200.0, 1.0, 2);
        let signal = sine(1_000.0, 0.5, 960);
        let mut buffer = AudioBuffer::new(2, 960);
        buffer.channel_mut(0).copy_from_slice(&signal);
        buffer.channel_mut(1).copy_from_slice(&signal);
        stereo.process(&mut buffer);

        assert!(rms(&buffer.channel(0)[240..]) > 0.05);
        assert!(rms(&buffer.channel(1)[240..]) > 0.05);
        // Left and right channels use distinct deterministic noise seeds for natural stereo air.
        assert_ne!(buffer.channel(0), buffer.channel(1));
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut whisper = make_whisper(0.2, 2_000.0, 0.0, 1);
        let params = whisper.params();
        let input = sine(300.0, 0.4, 4_800);
        let mut output = run_mono(&mut whisper, &input[..1_200], 120);
        params.mix.set(1.0);
        params.breathiness.set(0.95);
        params.tone_hz.set(5_000.0);
        output.extend(run_mono(&mut whisper, &input[1_200..], 120));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.35, "largest step was {max_step}");
    }
}
