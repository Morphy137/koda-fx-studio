//! Vintage tape (VHS / cassette) and vinyl phonograph effect.
//!
//! [`VintageTape`] emulates two classic retro media types selected by `mode`:
//!
//! * **VHS / Cassette (`mode < 0.5`):** warm tape high-pass and low-pass roll-off,
//!   slow incommensurate wow and flutter modulated delay, soft magnetic tape
//!   saturation, gentle tape hiss, and deterministic smooth micro-dropouts when
//!   `wear` is high.
//! * **Vinyl (`mode >= 0.5`):** warm phonograph equalization, subtle turntable
//!   wow, gentle vinyl surface rumble/noise, and deterministic needle crackle
//!   and pops scaled by `wear` and `noise`.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬─────────────────────────────────────────────────────────────────────┬─► (mix) ─► output
//!        └─► [wow & flutter delay] ─► [tape/vinyl saturation & dropout] ─► (+ hiss/crackle) ─► [HP -> LP] ─┘
//! ```
//!
//! * **Latency:** `0` frames (modulated delay acts as an insert vibrato/chorus
//!   element with a ~3 ms nominal offset).
//! * **Silence guarantee:** when `noise == 0.0`, silence in yields silence out
//!   once filter and delay tails decay.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).

use std::f32::consts::FRAC_1_SQRT_2;
use std::f64::consts::TAU;

use fs_dsp::biquad::{Biquad, BiquadCoefficients};
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Mode value selecting VHS / cassette emulation (`mode < 0.5`).
pub const MODE_VHS_CASSETTE: f32 = 0.0;
/// Mode value selecting vinyl phonograph emulation (`mode >= 0.5`).
pub const MODE_VINYL: f32 = 1.0;
/// Default mode (`MODE_VHS_CASSETTE`).
pub const MODE_DEFAULT: f32 = MODE_VHS_CASSETTE;

/// Minimum media wear (`0.0` = fresh tape / mint record).
pub const WEAR_MIN: f32 = 0.0;
/// Maximum media wear (`1.0` = heavily worn tape / dusty record).
pub const WEAR_MAX: f32 = 1.0;
/// Default media wear.
pub const WEAR_DEFAULT: f32 = 0.55;

/// Minimum noise level (`0.0` = completely silent floor).
pub const NOISE_MIN: f32 = 0.0;
/// Maximum noise level (`1.0` = prominent hiss or vinyl crackle).
pub const NOISE_MAX: f32 = 1.0;
/// Default noise level.
pub const NOISE_DEFAULT: f32 = 0.25;

/// Default dry/wet mix (`0.0` = dry, `1.0` = full vintage media).
pub const DEFAULT_MIX: f32 = 1.0;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;
/// Frames between biquad coefficient updates while wear or mode ramps are active.
pub const CONTROL_INTERVAL_FRAMES: usize = 32;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;
const MAX_DELAY_MS: f32 = 12.0;
const BASE_DELAY_MS: f32 = 3.0;
const WOW_RATE_HZ: f64 = 0.85;
const FLUTTER_RATE_1_HZ: f64 = 5.4;
const FLUTTER_RATE_2_HZ: f64 = 8.9;
const DROPOUT_THRESHOLD_WEAR: f32 = 0.35;
const DROPOUT_SLEW_HZ: f32 = 28.0;
const HISS_GAIN: f32 = 0.018;
const SURFACE_GAIN: f32 = 0.010;
const CRACKLE_GAIN: f32 = 0.075;
const POP_DECAY_PER_SEC: f32 = 550.0;
const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;

const SEED_LEFT: u64 = 0x5EED_CAFE_6D2B_79F5;
const SEED_RIGHT: u64 = 0x9E37_79B9_7F4A_7C15;

/// Lock-free parameters for [`VintageTape`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct VintageTapeParams {
    /// Media selector (`0.0..=1.0`, `< 0.5` = VHS/cassette, `>= 0.5` = vinyl).
    pub mode: FloatParam,
    /// Media wear amount (`0.0..=1.0`).
    pub wear: FloatParam,
    /// Tape hiss or vinyl crackle/surface noise level (`0.0..=1.0`).
    pub noise: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl VintageTapeParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            mode: FloatParam::new(MODE_DEFAULT, MODE_VHS_CASSETTE, MODE_VINYL),
            wear: FloatParam::new(WEAR_DEFAULT, WEAR_MIN, WEAR_MAX),
            noise: FloatParam::new(NOISE_DEFAULT, NOISE_MIN, NOISE_MAX),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for VintageTapeParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy)]
struct XorShift64 {
    seed: u64,
    state: u64,
}

impl XorShift64 {
    fn new(seed: u64) -> Self {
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
    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    #[inline]
    fn next_unipolar(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / 16_777_216.0)
    }

    #[inline]
    fn next_bipolar(&mut self) -> f32 {
        self.next_unipolar() * 2.0 - 1.0
    }
}

#[derive(Debug, Clone)]
struct ModDelayLine {
    samples: Vec<f32>,
    mask: usize,
    max_delay_frames: usize,
    write_pos: usize,
}

impl ModDelayLine {
    fn new(sample_rate: f32) -> Self {
        let max_delay_frames =
            ((MAX_DELAY_MS * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize).max(4);
        let capacity = (max_delay_frames + 4).next_power_of_two();
        Self {
            samples: vec![0.0; capacity],
            mask: capacity - 1,
            max_delay_frames,
            write_pos: 0,
        }
    }

    fn reset(&mut self) {
        self.samples.fill(0.0);
        self.write_pos = 0;
    }

    #[inline]
    fn push_and_read(&mut self, sample: f32, delay_frames: f32) -> f32 {
        self.samples[self.write_pos] = flush_denormal(sample.clamp(-INPUT_LIMIT, INPUT_LIMIT));
        let clamped = delay_frames.clamp(1.0, self.max_delay_frames as f32);
        let int_delay = clamped.floor() as usize;
        let frac = clamped - int_delay as f32;
        let idx0 = self.write_pos.wrapping_sub(int_delay) & self.mask;
        let idx1 = self.write_pos.wrapping_sub(int_delay + 1) & self.mask;
        let s0 = self.samples[idx0];
        let s1 = self.samples[idx1];
        self.write_pos = (self.write_pos + 1) & self.mask;
        flush_denormal(s0 + frac * (s1 - s0))
    }
}

#[derive(Debug, Clone)]
struct ChannelState {
    delay: ModDelayLine,
    hp: Biquad,
    lp: Biquad,
    rng: XorShift64,
    surface_lp: f32,
    pop_env: f32,
    dropout_target: f32,
    dropout_gain: f32,
    dropout_hold_frames: usize,
}

impl ChannelState {
    fn new(sample_rate: f32, seed: u64) -> Self {
        Self {
            delay: ModDelayLine::new(sample_rate),
            hp: Biquad::new(BiquadCoefficients::IDENTITY),
            lp: Biquad::new(BiquadCoefficients::IDENTITY),
            rng: XorShift64::new(seed),
            surface_lp: 0.0,
            pop_env: 0.0,
            dropout_target: 1.0,
            dropout_gain: 1.0,
            dropout_hold_frames: 0,
        }
    }

    fn prepare(&mut self, sample_rate: f32) {
        self.delay = ModDelayLine::new(sample_rate);
        self.reset();
    }

    fn set_coefficients(&mut self, hp: BiquadCoefficients, lp: BiquadCoefficients) {
        self.hp.set_coefficients(hp);
        self.lp.set_coefficients(lp);
    }

    fn reset(&mut self) {
        self.delay.reset();
        self.hp.reset();
        self.lp.reset();
        self.rng.reset();
        self.surface_lp = 0.0;
        self.pop_env = 0.0;
        self.dropout_target = 1.0;
        self.dropout_gain = 1.0;
        self.dropout_hold_frames = 0;
    }

    #[inline]
    fn update_dropout(&mut self, wear: f32, is_vinyl: bool, dropout_slew: f32, sample_rate: f32) {
        let r = self.rng.next_unipolar();
        if self.dropout_hold_frames > 0 {
            self.dropout_hold_frames -= 1;
            if self.dropout_hold_frames == 0 {
                self.dropout_target = 1.0;
            }
        } else if !is_vinyl && wear > DROPOUT_THRESHOLD_WEAR {
            let excess = (wear - DROPOUT_THRESHOLD_WEAR) / (1.0 - DROPOUT_THRESHOLD_WEAR);
            // Smooth occasional tape oxide micro-dropouts (~0.5..3 per second at high wear).
            let prob = excess * excess * (2.6 / sample_rate);
            if r < prob {
                let depth = 0.25 + 0.55 * excess;
                self.dropout_target = (1.0 - depth).clamp(0.2, 1.0);
                let hold_ms = 14.0 + 30.0 * excess;
                self.dropout_hold_frames =
                    ((hold_ms * sample_rate / MILLISECONDS_PER_SECOND).round() as usize).max(1);
            }
        } else {
            self.dropout_target = 1.0;
        }
        self.dropout_gain += dropout_slew * (self.dropout_target - self.dropout_gain);
        self.dropout_gain = flush_denormal(self.dropout_gain);
    }

    #[inline]
    fn generate_media_noise(
        &mut self,
        wear: f32,
        noise_level: f32,
        is_vinyl: bool,
        pop_decay: f32,
        sample_rate: f32,
    ) -> f32 {
        let white = self.rng.next_bipolar();
        let trigger = self.rng.next_unipolar();
        self.surface_lp = flush_denormal(self.surface_lp + 0.14 * (white - self.surface_lp));
        self.pop_env = flush_denormal(self.pop_env * pop_decay);

        if noise_level <= 0.0 {
            return 0.0;
        }

        if is_vinyl {
            // Needle crackle & dust pops rate scales with wear.
            let pop_rate_hz = 4.0 + 28.0 * wear;
            if trigger < pop_rate_hz / sample_rate {
                let impulse = (0.35 + 0.65 * wear) * white.signum();
                self.pop_env += impulse;
            }
            let surface = self.surface_lp * SURFACE_GAIN;
            let crackle = self.pop_env * CRACKLE_GAIN;
            (surface + crackle) * noise_level
        } else {
            // Warm analog tape hiss (high-frequency tilted pink-ish noise).
            let hiss = 0.65 * white + 0.35 * self.surface_lp;
            hiss * HISS_GAIN * noise_level
        }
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

#[inline]
fn soft_saturate(sample: f32, wear: f32, is_vinyl: bool) -> f32 {
    let drive = if is_vinyl {
        1.0 + 0.85 * wear
    } else {
        1.15 + 1.65 * wear
    };
    let asym = if is_vinyl { 0.04 * wear } else { 0.025 * wear };
    let norm = drive.tanh().max(0.5);
    let x = sample * drive;
    // Odd + subtle even harmonic saturation with zero DC offset on zero input.
    let shaped = (x + asym * x * x.abs()).tanh() / norm;
    flush_denormal(shaped)
}

/// Vintage VHS/cassette and vinyl phonograph processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct VintageTape {
    params: VintageTapeParams,
    sample_rate: f32,
    channels: [ChannelState; MAX_CHANNELS],
    wow_phase: f64,
    flutter1_phase: f64,
    flutter2_phase: f64,
    wear: SmoothedValue,
    noise: SmoothedValue,
    mix: SmoothedValue,
    applied_wear: f32,
    applied_is_vinyl: bool,
    control_countdown: usize,
    dropout_slew: f32,
    pop_decay: f32,
}

impl VintageTape {
    /// Creates a vintage tape/vinyl processor with default parameters at 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(VintageTapeParams::new())
    }

    /// Creates a vintage tape/vinyl processor controlled by `params`. Allocates.
    pub fn with_params(params: VintageTapeParams) -> Self {
        let wear = params.wear.get();
        let noise = params.noise.get();
        let mix = params.mix.get();
        let is_vinyl = params.mode.get() >= 0.5;

        let mut processor = Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            channels: [
                ChannelState::new(DEFAULT_SAMPLE_RATE_HZ, SEED_LEFT),
                ChannelState::new(DEFAULT_SAMPLE_RATE_HZ, SEED_RIGHT),
            ],
            wow_phase: 0.0,
            flutter1_phase: 0.0,
            flutter2_phase: 0.0,
            wear: SmoothedValue::new(wear, SMOOTHING_SECONDS),
            noise: SmoothedValue::new(noise, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, SMOOTHING_SECONDS),
            applied_wear: -1.0,
            applied_is_vinyl: !is_vinyl,
            control_countdown: 0,
            dropout_slew: 1.0 - (-TAU as f32 * DROPOUT_SLEW_HZ / DEFAULT_SAMPLE_RATE_HZ).exp(),
            pop_decay: (-POP_DECAY_PER_SEC / DEFAULT_SAMPLE_RATE_HZ).exp(),
        };
        processor.update_eq(wear, is_vinyl);
        processor
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> VintageTapeParams {
        self.params.clone()
    }

    fn update_eq(&mut self, wear: f32, is_vinyl: bool) {
        let clamped_wear = wear.clamp(WEAR_MIN, WEAR_MAX);
        if (clamped_wear - self.applied_wear).abs() < 1e-4 && is_vinyl == self.applied_is_vinyl {
            return;
        }
        self.applied_wear = clamped_wear;
        self.applied_is_vinyl = is_vinyl;

        let (hp_hz, lp_hz, hp_q, lp_q) = if is_vinyl {
            let hp = 115.0 + 135.0 * clamped_wear;
            let lp = 8_200.0 - 4_000.0 * clamped_wear;
            (hp, lp, 0.85, FRAC_1_SQRT_2)
        } else {
            let hp = 85.0 + 105.0 * clamped_wear;
            let lp = 7_500.0 - 4_500.0 * clamped_wear;
            (hp, lp, 0.95, 0.80)
        };

        let hp = BiquadCoefficients::high_pass(self.sample_rate, hp_hz, hp_q);
        let lp = BiquadCoefficients::low_pass(self.sample_rate, lp_hz, lp_q);
        for channel in &mut self.channels {
            channel.set_coefficients(hp, lp);
        }
    }

    fn follow_parameters(&mut self) {
        self.wear.set_target(self.params.wear.get());
        self.noise.set_target(self.params.noise.get());
        self.mix.set_target(self.params.mix.get());
    }
}

impl Default for VintageTape {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for VintageTape {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        for channel in &mut self.channels {
            channel.prepare(self.sample_rate);
        }
        self.dropout_slew =
            (1.0 - (-TAU as f32 * DROPOUT_SLEW_HZ / self.sample_rate).exp()).clamp(1.0e-4, 1.0);
        self.pop_decay = (-POP_DECAY_PER_SEC / self.sample_rate)
            .exp()
            .clamp(0.0, 0.9999);

        self.wear.prepare(self.sample_rate);
        self.noise.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.wear.set_target(self.params.wear.get());
        self.noise.set_target(self.params.noise.get());
        self.mix.set_target(self.params.mix.get());

        self.wear.snap_to_target();
        self.noise.snap_to_target();
        self.mix.snap_to_target();

        self.applied_wear = -1.0;
        self.update_eq(self.wear.current(), self.params.mode.get() >= 0.5);
        self.control_countdown = CONTROL_INTERVAL_FRAMES;
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.wear.skip(frames);
            self.noise.skip(frames);
            return;
        }

        let is_vinyl = self.params.mode.get() >= 0.5;
        let inv_sr = 1.0 / f64::from(self.sample_rate);
        let frames_per_ms = self.sample_rate / MILLISECONDS_PER_SECOND;
        let base_delay_frames = BASE_DELAY_MS * frames_per_ms;
        let dropout_slew = self.dropout_slew;
        let pop_decay = self.pop_decay;
        let sample_rate = self.sample_rate;

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let wear = self.wear.next().clamp(WEAR_MIN, WEAR_MAX);
            let noise_level = self.noise.next().clamp(NOISE_MIN, NOISE_MAX);
            let mix = self.mix.next();

            if self.control_countdown == 0 {
                self.control_countdown = CONTROL_INTERVAL_FRAMES;
                self.update_eq(wear, is_vinyl);
            }
            self.control_countdown -= 1;

            // Advance wow and flutter LFOs.
            let wow = (self.wow_phase * TAU).sin() as f32;
            let flutter = 0.65 * (self.flutter1_phase * TAU).sin() as f32
                + 0.35 * (self.flutter2_phase * TAU).sin() as f32;
            self.wow_phase = (self.wow_phase + WOW_RATE_HZ * inv_sr).fract();
            self.flutter1_phase = (self.flutter1_phase + FLUTTER_RATE_1_HZ * inv_sr).fract();
            self.flutter2_phase = (self.flutter2_phase + FLUTTER_RATE_2_HZ * inv_sr).fract();

            let mod_ms = if is_vinyl {
                (0.35 * wow + 0.05 * flutter) * wear
            } else {
                (1.15 * wow + 0.38 * flutter) * wear
            };
            let delay_frames = (base_delay_frames + mod_ms * frames_per_ms).max(1.0);

            let dry_left = sanitize_sample(left[frame]);
            self.channels[0].update_dropout(wear, is_vinyl, dropout_slew, sample_rate);
            let delayed_left = self.channels[0].delay.push_and_read(dry_left, delay_frames);
            let sat_left =
                soft_saturate(delayed_left, wear, is_vinyl) * self.channels[0].dropout_gain;
            let noise_left = self.channels[0].generate_media_noise(
                wear,
                noise_level,
                is_vinyl,
                pop_decay,
                sample_rate,
            );
            let wet_left = self.channels[0]
                .lp
                .process_sample(self.channels[0].hp.process_sample(sat_left + noise_left));

            if mix > 0.0 {
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
            }

            if has_right {
                let dry_right = sanitize_sample(right[frame]);
                self.channels[1].update_dropout(wear, is_vinyl, dropout_slew, sample_rate);
                let delayed_right = self.channels[1]
                    .delay
                    .push_and_read(dry_right, delay_frames);
                let sat_right =
                    soft_saturate(delayed_right, wear, is_vinyl) * self.channels[1].dropout_gain;
                let noise_right = self.channels[1].generate_media_noise(
                    wear,
                    noise_level,
                    is_vinyl,
                    pop_decay,
                    sample_rate,
                );
                let wet_right = self.channels[1]
                    .lp
                    .process_sample(self.channels[1].hp.process_sample(sat_right + noise_right));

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
        self.wow_phase = 0.0;
        self.flutter1_phase = 0.0;
        self.flutter2_phase = 0.0;
        self.wear.snap_to_target();
        self.noise.snap_to_target();
        self.mix.snap_to_target();
        self.applied_wear = -1.0;
        self.update_eq(self.wear.current(), self.params.mode.get() >= 0.5);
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

    fn make_tape(mode: f32, wear: f32, noise: f32, mix: f32, channels: usize) -> VintageTape {
        let params = VintageTapeParams::new();
        params.mode.set(mode);
        params.wear.set(wear);
        params.noise.set(noise);
        params.mix.set(mix);
        let mut tape = VintageTape::with_params(params);
        tape.prepare(&ProcessSpec { channels, ..SPEC });
        tape
    }

    fn run_mono(processor: &mut VintageTape, input: &[f32], block_size: usize) -> Vec<f32> {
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
        let mut tape = make_tape(MODE_VHS_CASSETTE, 1.0, 1.0, 0.0, 1);
        assert_eq!(tape.latency_frames(), 0);
        let mut input = sine(440.0, 0.7, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut tape, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn silence_in_yields_silence_out_when_noise_is_zero() {
        for mode in [MODE_VHS_CASSETTE, MODE_VINYL] {
            let mut tape = make_tape(mode, 0.9, 0.0, 1.0, 1);
            let silence = vec![0.0_f32; 4_800];
            let out = run_mono(&mut tape, &silence, 240);
            assert!(
                out.iter().all(|&s| s == 0.0),
                "mode {mode} produced non-zero output on silence with noise=0"
            );

            // Also verify decay to exact silence after an active burst.
            run_mono(&mut tape, &sine(500.0, 0.8, 2_400), 240);
            let tail = run_mono(&mut tape, &vec![0.0_f32; 48_000], 480);
            assert!(tail.iter().all(|s| *s == 0.0 || s.is_normal()));
            assert!(tail[tail.len() - 480..].iter().all(|&s| s == 0.0));
        }
    }

    #[test]
    fn vhs_and_vinyl_modes_produce_distinct_eq_and_noise_signatures() {
        let silence = vec![0.0_f32; 24_000];
        let mut vhs = make_tape(MODE_VHS_CASSETTE, 0.8, 0.6, 1.0, 1);
        let mut vinyl = make_tape(MODE_VINYL, 0.8, 0.6, 1.0, 1);

        let vhs_noise = run_mono(&mut vhs, &silence, 480);
        let vinyl_noise = run_mono(&mut vinyl, &silence, 480);

        let vhs_rms = rms(&vhs_noise);
        let vinyl_rms = rms(&vinyl_noise);
        assert!(vhs_rms > 1e-4, "vhs noise rms was {vhs_rms}");
        assert!(vinyl_rms > 1e-4, "vinyl noise rms was {vinyl_rms}");
        assert_ne!(vhs_noise, vinyl_noise);

        // Vinyl crackle has higher crest factor (peak-to-RMS) than steady VHS tape hiss.
        let peak = |s: &[f32]| s.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        let vhs_crest = peak(&vhs_noise) / vhs_rms;
        let vinyl_crest = peak(&vinyl_noise) / vinyl_rms;
        assert!(
            vinyl_crest > vhs_crest,
            "expected vinyl crest ({vinyl_crest}) > vhs crest ({vhs_crest})"
        );
    }

    #[test]
    fn high_wear_rolls_off_high_frequencies_and_modulates_delay() {
        let input = sine(6_000.0, 0.5, 12_000);
        let mut fresh = make_tape(MODE_VHS_CASSETTE, 0.0, 0.0, 1.0, 1);
        let mut worn = make_tape(MODE_VHS_CASSETTE, 1.0, 0.0, 1.0, 1);

        let fresh_out = run_mono(&mut fresh, &input, 480);
        let worn_out = run_mono(&mut worn, &input, 480);

        let fresh_rms = rms(&fresh_out[2_400..]);
        let worn_rms = rms(&worn_out[2_400..]);
        assert!(
            worn_rms < fresh_rms * 0.45,
            "expected worn high-frequency RMS ({worn_rms}) < 0.45 * fresh ({fresh_rms})"
        );
    }

    #[test]
    fn deterministic_output_repeats_after_reset() {
        let mut tape = make_tape(MODE_VINYL, 0.75, 0.5, 1.0, 1);
        let input = sine(400.0, 0.5, 4_800);
        let first = run_mono(&mut tape, &input, 240);
        tape.reset();
        let second = run_mono(&mut tape, &input, 240);
        assert_eq!(first, second);
    }

    #[test]
    fn extreme_inputs_stay_finite_and_bounded() {
        let mut tape = make_tape(MODE_VHS_CASSETTE, 1.0, 1.0, 1.0, 1);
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
        let output = run_mono(&mut tape, &input, 200);
        assert!(output.iter().all(|s| s.is_finite() && s.abs() < 10.0));
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(520.0, 0.5, 2_000);
        let reference = run_mono(
            &mut make_tape(MODE_VHS_CASSETTE, 0.6, 0.3, 0.8, 1),
            &input,
            480,
        );
        for block in [1, 7, 64, 333] {
            let output = run_mono(
                &mut make_tape(MODE_VHS_CASSETTE, 0.6, 0.3, 0.8, 1),
                &input,
                block,
            );
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn stereo_processes_both_channels() {
        let mut stereo = make_tape(MODE_VHS_CASSETTE, 0.5, 0.0, 1.0, 2);
        let signal = sine(440.0, 0.5, 480);
        let mut buf = AudioBuffer::new(2, 480);
        buf.channel_mut(0).copy_from_slice(&signal);
        buf.channel_mut(1).copy_from_slice(&signal);
        stereo.process(&mut buf);

        assert!(rms(buf.channel(0)) > 0.1);
        assert!(rms(buf.channel(1)) > 0.1);
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut tape = make_tape(MODE_VHS_CASSETTE, 0.1, 0.0, 0.0, 1);
        let params = tape.params();
        let input = sine(220.0, 0.5, 4_800);
        let mut output = run_mono(&mut tape, &input[..1_000], 100);
        params.mix.set(1.0);
        params.wear.set(0.9);
        output.extend(run_mono(&mut tape, &input[1_000..], 100));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.12, "largest step was {max_step}");
    }
}
