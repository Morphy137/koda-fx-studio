//! Radio, telephone and walkie-talkie voice effect (task 4.4).
//!
//! [`Radio`] narrows the voice to a communications band-pass, adds soft-clip
//! distortion, optionally injects deterministic static noise, and supports
//! lock-free Push-To-Talk (PTT) start and end confirmation beeps.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬───────────────────────────────────────────────────────────────┬─► (mix) ─► output
//!        └─► [HP -> LP] ─► [drive tanh] ─► (+ static + PTT beep) ─► [HP -> LP] ─┘
//! ```
//!
//! * **Band-pass:** cascaded 2nd-order Butterworth high-pass and low-pass
//!   sections before and after the nonlinear stage (4th-order total rolloff,
//!   so distortion harmonics and static stay inside the radio bandwidth).
//! * **Static noise:** deterministic `xorshift32` white noise, zero OS calls.
//!   Off (`noise_level = 0.0`) by default so silence in yields silence out.
//! * **PTT beeps:** wait-free atomic counters on [`RadioParams`] trigger a
//!   short faded tone at transmission start (`trigger_ptt_start`) or end
//!   (`trigger_ptt_end`).
//! * **Latency:** `0` frames.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).

use std::f32::consts::FRAC_1_SQRT_2;
use std::f64::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use fs_dsp::biquad::{Biquad, BiquadCoefficients};
use fs_dsp::gain::db_to_linear;
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Lowest high-pass corner frequency, in hertz.
pub const LOW_CUT_MIN_HZ: f32 = 100.0;
/// Highest high-pass corner frequency, in hertz.
pub const LOW_CUT_MAX_HZ: f32 = 1_500.0;
/// Default high-pass corner frequency, in hertz (classic telephone/walkie).
pub const LOW_CUT_DEFAULT_HZ: f32 = 300.0;
/// Lowest low-pass corner frequency, in hertz.
pub const HIGH_CUT_MIN_HZ: f32 = 1_000.0;
/// Highest low-pass corner frequency, in hertz.
pub const HIGH_CUT_MAX_HZ: f32 = 8_000.0;
/// Default low-pass corner frequency, in hertz.
pub const HIGH_CUT_DEFAULT_HZ: f32 = 3_200.0;
/// Minimum distortion drive, in dB (clean pass-through).
pub const DRIVE_MIN_DB: f32 = 0.0;
/// Maximum distortion drive, in dB.
pub const DRIVE_MAX_DB: f32 = 24.0;
/// Default distortion drive, in dB.
pub const DRIVE_DEFAULT_DB: f32 = 10.0;
/// Default static noise level (`0.0` = silent).
pub const NOISE_DEFAULT: f32 = 0.0;
/// Default PTT beep level (`0.0..=1.0`).
pub const BEEP_DEFAULT: f32 = 0.5;
/// Default dry/wet mix (`0.0` = dry, `1.0` = full radio).
pub const DEFAULT_MIX: f32 = 1.0;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;
/// Frames between biquad coefficient updates while frequency ramps are active.
pub const CONTROL_INTERVAL_FRAMES: usize = 32;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MIN_BANDWIDTH_HZ: f32 = 100.0;
const DRIVE_BLEND_RANGE_DB: f32 = 6.0;
const NOISE_MAX_GAIN: f32 = 0.08;
const BEEP_MAX_GAIN: f32 = 0.35;
const PTT_START_FREQ_HZ: f32 = 1_200.0;
const PTT_START_DURATION_S: f32 = 0.055;
const PTT_END_FREQ_HZ: f32 = 900.0;
const PTT_END_DURATION_S: f32 = 0.075;
const BEEP_FADE_S: f32 = 0.005;
const INPUT_LIMIT: f32 = 1_000.0;

const SEED_LEFT: u32 = 0x6D2B_79F5;
const SEED_RIGHT: u32 = 0x9E37_79B9;

/// Lock-free parameters and PTT beep triggers for [`Radio`].
#[derive(Debug, Clone)]
pub struct RadioParams {
    /// High-pass cutoff frequency in hertz (`LOW_CUT_MIN_HZ..=LOW_CUT_MAX_HZ`).
    pub low_cut_hz: FloatParam,
    /// Low-pass cutoff frequency in hertz (`HIGH_CUT_MIN_HZ..=HIGH_CUT_MAX_HZ`).
    pub high_cut_hz: FloatParam,
    /// Nonlinear drive in dB (`DRIVE_MIN_DB..=DRIVE_MAX_DB`).
    pub drive_db: FloatParam,
    /// Deterministic static noise amount (`0.0..=1.0`).
    pub noise_level: FloatParam,
    /// PTT beep amplitude scaling (`0.0..=1.0`).
    pub beep_level: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
    ptt_start_count: Arc<AtomicU32>,
    ptt_end_count: Arc<AtomicU32>,
}

impl RadioParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            low_cut_hz: FloatParam::new(LOW_CUT_DEFAULT_HZ, LOW_CUT_MIN_HZ, LOW_CUT_MAX_HZ),
            high_cut_hz: FloatParam::new(HIGH_CUT_DEFAULT_HZ, HIGH_CUT_MIN_HZ, HIGH_CUT_MAX_HZ),
            drive_db: FloatParam::new(DRIVE_DEFAULT_DB, DRIVE_MIN_DB, DRIVE_MAX_DB),
            noise_level: FloatParam::new(NOISE_DEFAULT, 0.0, 1.0),
            beep_level: FloatParam::new(BEEP_DEFAULT, 0.0, 1.0),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
            ptt_start_count: Arc::new(AtomicU32::new(0)),
            ptt_end_count: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Triggers the short Push-To-Talk start beep on the next audio block. Wait-free.
    pub fn trigger_ptt_start(&self) {
        self.ptt_start_count.fetch_add(1, Ordering::Relaxed);
    }

    /// Triggers the Push-To-Talk release ("roger") beep on the next audio block. Wait-free.
    pub fn trigger_ptt_end(&self) {
        self.ptt_end_count.fetch_add(1, Ordering::Relaxed);
    }
}

impl Default for RadioParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Deterministic `xorshift32` noise generator (zero allocations, zero OS calls).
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
    fn next_bipolar(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        // Map top 24 bits uniformly to [-1.0, 1.0).
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct BeepOscillator {
    phase: f64,
    phase_step: f64,
    total_frames: usize,
    remaining_frames: usize,
    fade_frames: usize,
}

impl BeepOscillator {
    fn start(&mut self, frequency_hz: f32, duration_s: f32, sample_rate: f32) {
        let total = ((duration_s * sample_rate).round() as usize).max(2);
        let fade = ((BEEP_FADE_S * sample_rate).round() as usize)
            .max(1)
            .min(total / 2);
        self.phase = 0.0;
        self.phase_step = f64::from(frequency_hz) / f64::from(sample_rate);
        self.total_frames = total;
        self.remaining_frames = total;
        self.fade_frames = fade;
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.remaining_frames = 0;
    }

    fn skip(&mut self, frames: usize) {
        if frames >= self.remaining_frames {
            self.remaining_frames = 0;
            self.phase = 0.0;
        } else {
            self.remaining_frames -= frames;
            self.phase = (self.phase + frames as f64 * self.phase_step).fract();
        }
    }

    #[inline]
    fn next_sample(&mut self) -> f32 {
        if self.remaining_frames == 0 {
            return 0.0;
        }
        let played = self.total_frames - self.remaining_frames;
        let env = if played < self.fade_frames {
            played as f32 / self.fade_frames as f32
        } else if self.remaining_frames <= self.fade_frames {
            (self.remaining_frames - 1) as f32 / self.fade_frames as f32
        } else {
            1.0
        };

        let sample = (self.phase * TAU).sin() as f32 * env;
        self.phase += self.phase_step;
        if self.phase >= 1.0 {
            self.phase -= self.phase.floor();
        }
        self.remaining_frames -= 1;
        sample
    }
}

#[derive(Debug, Clone, Copy)]
struct ChannelState {
    pre_hp: Biquad,
    pre_lp: Biquad,
    post_hp: Biquad,
    post_lp: Biquad,
    noise: DeterministicNoise,
}

impl ChannelState {
    fn new(seed: u32) -> Self {
        Self {
            pre_hp: Biquad::new(BiquadCoefficients::IDENTITY),
            pre_lp: Biquad::new(BiquadCoefficients::IDENTITY),
            post_hp: Biquad::new(BiquadCoefficients::IDENTITY),
            post_lp: Biquad::new(BiquadCoefficients::IDENTITY),
            noise: DeterministicNoise::new(seed),
        }
    }

    fn set_coefficients(&mut self, hp: BiquadCoefficients, lp: BiquadCoefficients) {
        self.pre_hp.set_coefficients(hp);
        self.pre_lp.set_coefficients(lp);
        self.post_hp.set_coefficients(hp);
        self.post_lp.set_coefficients(lp);
    }

    fn reset(&mut self) {
        self.pre_hp.reset();
        self.pre_lp.reset();
        self.post_hp.reset();
        self.post_lp.reset();
        self.noise.reset();
    }

    #[inline]
    fn process_wet(
        &mut self,
        input: f32,
        drive_db: f32,
        noise_level: f32,
        beep_sample: f32,
    ) -> f32 {
        let filtered = self
            .pre_lp
            .process_sample(self.pre_hp.process_sample(input));
        let shaped = apply_drive(filtered, drive_db);
        let static_sample = if noise_level > 0.0 {
            self.noise.next_bipolar() * noise_level * NOISE_MAX_GAIN
        } else {
            0.0
        };
        let combined = shaped + static_sample + beep_sample;
        self.post_lp
            .process_sample(self.post_hp.process_sample(combined))
    }
}

#[inline]
fn apply_drive(sample: f32, drive_db: f32) -> f32 {
    if drive_db <= 0.0 {
        return sample;
    }
    let drive = db_to_linear(drive_db);
    let norm = (drive * 0.5).tanh().max(0.5);
    let saturated = (sample * drive).tanh() / norm;
    let blend = (drive_db / DRIVE_BLEND_RANGE_DB).min(1.0);
    sample * (1.0 - blend) + saturated * blend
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

/// Radio / telephone / walkie-talkie processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Radio {
    params: RadioParams,
    sample_rate: f32,
    channels: [ChannelState; MAX_CHANNELS],
    beep: BeepOscillator,
    seen_start_count: u32,
    seen_end_count: u32,
    log_low_cut: SmoothedValue,
    log_high_cut: SmoothedValue,
    drive_db: SmoothedValue,
    noise_level: SmoothedValue,
    beep_level: SmoothedValue,
    mix: SmoothedValue,
    applied_low_hz: f32,
    applied_high_hz: f32,
    control_countdown: usize,
}

impl Radio {
    /// Creates a radio effect with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(RadioParams::new())
    }

    /// Creates a radio effect controlled by `params`. Allocates.
    pub fn with_params(params: RadioParams) -> Self {
        let low = params.low_cut_hz.get();
        let high = params.high_cut_hz.get();
        let drive = params.drive_db.get();
        let noise = params.noise_level.get();
        let beep = params.beep_level.get();
        let mix = params.mix.get();
        let seen_start_count = params.ptt_start_count.load(Ordering::Relaxed);
        let seen_end_count = params.ptt_end_count.load(Ordering::Relaxed);

        let mut radio = Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            channels: [ChannelState::new(SEED_LEFT), ChannelState::new(SEED_RIGHT)],
            beep: BeepOscillator::default(),
            seen_start_count,
            seen_end_count,
            log_low_cut: SmoothedValue::new(low.ln(), SMOOTHING_SECONDS),
            log_high_cut: SmoothedValue::new(high.ln(), SMOOTHING_SECONDS),
            drive_db: SmoothedValue::new(drive, SMOOTHING_SECONDS),
            noise_level: SmoothedValue::new(noise, SMOOTHING_SECONDS),
            beep_level: SmoothedValue::new(beep, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, SMOOTHING_SECONDS),
            applied_low_hz: 0.0,
            applied_high_hz: 0.0,
            control_countdown: 0,
        };
        radio.apply_filter_frequencies(low, high);
        radio
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> RadioParams {
        self.params.clone()
    }

    fn apply_filter_frequencies(&mut self, low_hz: f32, high_hz: f32) {
        let effective_high = high_hz.max(low_hz + MIN_BANDWIDTH_HZ);
        if (low_hz - self.applied_low_hz).abs() < 1e-4
            && (effective_high - self.applied_high_hz).abs() < 1e-4
        {
            return;
        }
        self.applied_low_hz = low_hz;
        self.applied_high_hz = effective_high;
        let hp = BiquadCoefficients::high_pass(self.sample_rate, low_hz, FRAC_1_SQRT_2);
        let lp = BiquadCoefficients::low_pass(self.sample_rate, effective_high, FRAC_1_SQRT_2);
        for channel in &mut self.channels {
            channel.set_coefficients(hp, lp);
        }
    }

    fn follow_parameters(&mut self) {
        self.log_low_cut
            .set_target(self.params.low_cut_hz.get().ln());
        self.log_high_cut
            .set_target(self.params.high_cut_hz.get().ln());
        self.drive_db.set_target(self.params.drive_db.get());
        self.noise_level.set_target(self.params.noise_level.get());
        self.beep_level.set_target(self.params.beep_level.get());
        self.mix.set_target(self.params.mix.get());

        let start_count = self.params.ptt_start_count.load(Ordering::Relaxed);
        let end_count = self.params.ptt_end_count.load(Ordering::Relaxed);
        if start_count != self.seen_start_count {
            self.seen_start_count = start_count;
            self.beep
                .start(PTT_START_FREQ_HZ, PTT_START_DURATION_S, self.sample_rate);
        }
        if end_count != self.seen_end_count {
            self.seen_end_count = end_count;
            self.beep
                .start(PTT_END_FREQ_HZ, PTT_END_DURATION_S, self.sample_rate);
        }
    }
}

impl Default for Radio {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Radio {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.log_low_cut.prepare(self.sample_rate);
        self.log_high_cut.prepare(self.sample_rate);
        self.drive_db.prepare(self.sample_rate);
        self.noise_level.prepare(self.sample_rate);
        self.beep_level.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        let low = self.params.low_cut_hz.get();
        let high = self.params.high_cut_hz.get();
        self.log_low_cut.set_target(low.ln());
        self.log_high_cut.set_target(high.ln());
        self.drive_db.set_target(self.params.drive_db.get());
        self.noise_level.set_target(self.params.noise_level.get());
        self.beep_level.set_target(self.params.beep_level.get());
        self.mix.set_target(self.params.mix.get());

        self.log_low_cut.snap_to_target();
        self.log_high_cut.snap_to_target();
        self.drive_db.snap_to_target();
        self.noise_level.snap_to_target();
        self.beep_level.snap_to_target();
        self.mix.snap_to_target();

        self.applied_low_hz = 0.0;
        self.applied_high_hz = 0.0;
        self.apply_filter_frequencies(
            self.log_low_cut.current().exp(),
            self.log_high_cut.current().exp(),
        );
        self.control_countdown = CONTROL_INTERVAL_FRAMES;
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.log_low_cut.skip(frames);
            self.log_high_cut.skip(frames);
            self.drive_db.skip(frames);
            self.noise_level.skip(frames);
            self.beep_level.skip(frames);
            self.beep.skip(frames);
            return;
        }

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let low_hz = self.log_low_cut.next().exp();
            let high_hz = self.log_high_cut.next().exp();
            if self.control_countdown == 0 {
                self.control_countdown = CONTROL_INTERVAL_FRAMES;
                self.apply_filter_frequencies(low_hz, high_hz);
            }
            self.control_countdown -= 1;

            let drive_db = self.drive_db.next();
            let noise_level = self.noise_level.next();
            let beep_level = self.beep_level.next();
            let mix = self.mix.next();
            let beep_sample = self.beep.next_sample() * beep_level * BEEP_MAX_GAIN;

            let dry_left = sanitize_sample(left[frame]);
            let wet_left =
                self.channels[0].process_wet(dry_left, drive_db, noise_level, beep_sample);
            if mix > 0.0 {
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
            }

            if has_right {
                let dry_right = sanitize_sample(right[frame]);
                let wet_right =
                    self.channels[1].process_wet(dry_right, drive_db, noise_level, beep_sample);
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
        self.beep.reset();
        self.seen_start_count = self.params.ptt_start_count.load(Ordering::Relaxed);
        self.seen_end_count = self.params.ptt_end_count.load(Ordering::Relaxed);
        self.log_low_cut.snap_to_target();
        self.log_high_cut.snap_to_target();
        self.drive_db.snap_to_target();
        self.noise_level.snap_to_target();
        self.beep_level.snap_to_target();
        self.mix.snap_to_target();
        self.apply_filter_frequencies(
            self.log_low_cut.current().exp(),
            self.log_high_cut.current().exp(),
        );
        self.control_countdown = CONTROL_INTERVAL_FRAMES;
    }

    fn latency_frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE_HZ: f32 = 48_000.0;
    const MAX_FRAMES: usize = 480;
    const SPEC: ProcessSpec = ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: MAX_FRAMES,
        channels: 1,
    };

    fn make_radio(drive_db: f32, noise_level: f32, mix: f32, channels: usize) -> Radio {
        let params = RadioParams::new();
        params.drive_db.set(drive_db);
        params.noise_level.set(noise_level);
        params.mix.set(mix);
        let mut radio = Radio::with_params(params);
        radio.prepare(&ProcessSpec { channels, ..SPEC });
        radio
    }

    fn run_mono(processor: &mut Radio, input: &[f32], block_size: usize) -> Vec<f32> {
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
    fn mix_zero_is_bit_exact_bypass_even_with_noise_and_beep() {
        let mut radio = make_radio(24.0, 1.0, 0.0, 1);
        assert_eq!(radio.latency_frames(), 0);
        radio.params().trigger_ptt_start();
        let mut input = sine(500.0, 0.6, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut radio, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn band_pass_attenuates_outside_its_band() {
        let settle = 4_800;
        let measure = 4_800;
        let measure_rms = |freq_hz: f32| -> f32 {
            let mut radio = make_radio(0.0, 0.0, 1.0, 1);
            let input = sine(freq_hz, 0.5, settle + measure);
            let output = run_mono(&mut radio, &input, 480);
            rms(&output[settle..])
        };

        let in_band = measure_rms(1_000.0);
        let low_out = measure_rms(50.0);
        let high_out = measure_rms(12_000.0);

        let low_att_db = 20.0 * (low_out / in_band).max(1e-9).log10();
        let high_att_db = 20.0 * (high_out / in_band).max(1e-9).log10();

        assert!(
            low_att_db < -40.0,
            "expected >40 dB attenuation at 50 Hz, got {low_att_db} dB"
        );
        assert!(
            high_att_db < -35.0,
            "expected >35 dB attenuation at 12 kHz, got {high_att_db} dB"
        );
    }

    #[test]
    fn drive_adds_harmonic_distortion() {
        let mut clean = make_radio(0.0, 0.0, 1.0, 1);
        let mut driven = make_radio(24.0, 0.0, 1.0, 1);
        let input = sine(700.0, 0.5, 9_600);
        let clean_out = run_mono(&mut clean, &input, 480);
        let driven_out = run_mono(&mut driven, &input, 480);

        let third_harmonic = |signal: &[f32]| -> f32 {
            let mut real = 0.0_f64;
            let mut imag = 0.0_f64;
            for (i, &s) in signal.iter().enumerate() {
                let phase = TAU * 2_100.0 * i as f64 / f64::from(SAMPLE_RATE_HZ);
                real += f64::from(s) * phase.cos();
                imag += f64::from(s) * phase.sin();
            }
            (2.0 * real.hypot(imag) / signal.len() as f64) as f32
        };

        let clean_h3 = third_harmonic(&clean_out[4_800..]);
        let driven_h3 = third_harmonic(&driven_out[4_800..]);
        assert!(clean_h3 < 1e-4, "clean 3rd harmonic was {clean_h3}");
        assert!(driven_h3 > 0.02, "driven 3rd harmonic was {driven_h3}");
    }

    #[test]
    fn deterministic_static_noise_repeats_after_reset() {
        let mut radio = make_radio(0.0, 0.5, 1.0, 1);
        let silence = vec![0.0; 2_000];
        let first = run_mono(&mut radio, &silence, 250);
        assert!(rms(&first) > 1e-4);
        assert!(first.iter().all(|s| s.is_finite() && s.abs() < 0.2));

        radio.reset();
        let second = run_mono(&mut radio, &silence, 250);
        assert_eq!(first, second);
    }

    #[test]
    fn ptt_start_and_end_beeps_trigger_and_decay_to_silence() {
        let mut radio = make_radio(0.0, 0.0, 1.0, 1);
        let silence = vec![0.0; 4_800];

        radio.params().trigger_ptt_start();
        let start_out = run_mono(&mut radio, &silence, 240);
        let start_peak = start_out.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!(start_peak > 0.05, "start beep peak was {start_peak}");

        // Drain any remaining filter tail; should reach exact silence.
        let tail = run_mono(&mut radio, &vec![0.0; 24_000], 480);
        assert!(tail[tail.len() - 480..].iter().all(|&s| s == 0.0));

        radio.params().trigger_ptt_end();
        let end_out = run_mono(&mut radio, &silence, 240);
        let end_peak = end_out.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!(end_peak > 0.05, "end beep peak was {end_peak}");
    }

    #[test]
    fn silence_in_gives_silence_out_after_tail() {
        let mut radio = make_radio(DRIVE_MAX_DB, 0.0, 1.0, 1);
        run_mono(&mut radio, &sine(1_000.0, 0.8, 4_800), 480);
        let silence = vec![0.0; 48_000];
        let output = run_mono(&mut radio, &silence, 480);
        assert!(output.iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(output[output.len() - 1_000..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut radio = make_radio(DRIVE_MAX_DB, 1.0, 1.0, 1);
        radio.params().trigger_ptt_start();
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
        .take(2_000)
        .collect();
        let output = run_mono(&mut radio, &input, 200);
        assert!(output.iter().all(|s| s.is_finite() && s.abs() < 20.0));
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(800.0, 0.4, 2_000);
        let reference = run_mono(&mut make_radio(12.0, 0.2, 0.8, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_radio(12.0, 0.2, 0.8, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn stereo_processes_both_channels() {
        let mut mono = make_radio(12.0, 0.0, 1.0, 1);
        let mut stereo = make_radio(12.0, 0.0, 1.0, 2);
        let signal = sine(1_000.0, 0.5, 480);

        let mut mono_buf = AudioBuffer::new(1, 480);
        mono_buf.channel_mut(0).copy_from_slice(&signal);
        mono.process(&mut mono_buf);

        let mut stereo_buf = AudioBuffer::new(2, 480);
        stereo_buf.channel_mut(0).copy_from_slice(&signal);
        stereo_buf.channel_mut(1).copy_from_slice(&signal);
        stereo.process(&mut stereo_buf);

        assert_eq!(stereo_buf.channel(0), mono_buf.channel(0));
        assert_eq!(stereo_buf.channel(1), mono_buf.channel(0));
    }
}
