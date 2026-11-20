//! Underwater submersion voice effect (`Underwater`).
//!
//! [`Underwater`] submerges the voice beneath a muffled, fluid water column:
//! 1. **Steep resonant submersion filter:** cascaded 4th-order resonant low-pass
//!    (`~350..1_400 Hz` mapped from `depth`) modulated by a slow wave-swell LFO,
//!    paired with a gentle low-cut so the muffled voice stays clear rather than
//!    boomy.
//! 2. **Voice-envelope-driven bubble warbles:** a fast envelope follower tracks
//!    incoming speech energy and drives deterministic `xorshift32` resonant
//!    band-pass bubble bursts (`~550..2_200 Hz` upward pitch chirp per bubble)
//!    that warble the submerged signal only while the user is speaking. Silence
//!    in always yields silence out.
//! 3. **Short lush wet reflection:** a stereo pair of diffused water-column
//!    reflections adds liquid depth.
//!
//! * **Latency:** `0` frames.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).

use std::f64::consts::TAU;

use fs_dsp::biquad::{Biquad, BiquadCoefficients};
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Minimum submersion depth (`0.0` = shallow surface dip, ~1400 Hz cutoff).
pub const DEPTH_MIN: f32 = 0.0;
/// Maximum submersion depth (`1.0` = deep ocean floor, ~350 Hz cutoff).
pub const DEPTH_MAX: f32 = 1.0;
/// Default submersion depth.
pub const DEPTH_DEFAULT: f32 = 0.65;
/// Minimum bubble warble intensity (`0.0` = smooth muffled water).
pub const BUBBLES_MIN: f32 = 0.0;
/// Maximum bubble warble intensity (`1.0` = heavy vocal bubble warble).
pub const BUBBLES_MAX: f32 = 1.0;
/// Default bubble warble intensity.
pub const BUBBLES_DEFAULT: f32 = 0.45;
/// Default dry/wet mix (`0.0` = dry, `1.0` = fully submerged).
pub const DEFAULT_MIX: f32 = 1.0;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.025;
/// Frames between biquad coefficient updates.
pub const CONTROL_INTERVAL_FRAMES: usize = 32;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;

/// Shallow cutoff frequency (`depth == 0.0`), in hertz.
const SHALLOW_CUTOFF_HZ: f32 = 1_400.0;
/// Deep cutoff frequency (`depth == 1.0`), in hertz.
const DEEP_CUTOFF_HZ: f32 = 350.0;
/// Gentle high-pass cutoff to keep muffled bass from muddying the voice.
const SUBMERSION_HP_HZ: f32 = 110.0;
/// Slow wave-swell LFO rate, in hertz.
const SWELL_RATE_HZ: f32 = 0.42;
/// Secondary wave-swell harmonic rate, in hertz.
const SWELL_RATE_2_HZ: f32 = 1.15;

/// Reflection tap delays in milliseconds.
const REFL_TAP_LEFT_MS: f32 = 19.3;
const REFL_TAP_RIGHT_MS: f32 = 27.7;
const REFL_MAX_MS: f32 = 32.0;
const REFL_FEEDBACK: f32 = 0.34;
const REFL_GAIN: f32 = 0.36;
const REFL_DAMPING_HZ: f32 = 950.0;

const PRNG_SEED: u32 = 0xA341_316C;
const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;
const STATE_LIMIT: f32 = 25_000.0;

/// Lock-free parameters for [`Underwater`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct UnderwaterParams {
    /// Submersion depth (`DEPTH_MIN..=DEPTH_MAX`).
    pub depth: FloatParam,
    /// Voice-driven resonant bubble warbles (`BUBBLES_MIN..=BUBBLES_MAX`).
    pub bubbles: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl UnderwaterParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            depth: FloatParam::new(DEPTH_DEFAULT, DEPTH_MIN, DEPTH_MAX),
            bubbles: FloatParam::new(BUBBLES_DEFAULT, BUBBLES_MIN, BUBBLES_MAX),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for UnderwaterParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy)]
struct Xorshift32 {
    seed: u32,
    state: u32,
}

impl Xorshift32 {
    fn new(seed: u32) -> Self {
        let s = if seed == 0 { 1 } else { seed };
        Self { seed: s, state: s }
    }

    fn reset(&mut self) {
        self.state = self.seed;
    }

    #[inline]
    fn next_u32(&mut self) -> u32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x
    }

    /// Uniform float in `[0.0, 1.0)`.
    #[inline]
    fn next_unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }
}

#[derive(Debug, Clone)]
struct ReflectionLine {
    samples: Vec<f32>,
    mask: usize,
    delay_frames: usize,
    write_pos: usize,
    damper_state: f32,
}

impl ReflectionLine {
    fn new(delay_ms: f32, max_ms: f32, sample_rate: f32) -> Self {
        let max_frames = ((max_ms * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize).max(4);
        let delay_frames = ((delay_ms * sample_rate / MILLISECONDS_PER_SECOND).round() as usize)
            .clamp(1, max_frames);
        let capacity = (max_frames + 4).next_power_of_two();
        Self {
            samples: vec![0.0; capacity],
            mask: capacity - 1,
            delay_frames,
            write_pos: 0,
            damper_state: 0.0,
        }
    }

    fn reset(&mut self) {
        self.samples.fill(0.0);
        self.write_pos = 0;
        self.damper_state = 0.0;
    }

    #[inline]
    fn read(&self) -> f32 {
        let idx = self.write_pos.wrapping_sub(self.delay_frames) & self.mask;
        self.samples[idx]
    }

    #[inline]
    fn push_damped(&mut self, input: f32, feedback_sample: f32, damp_alpha: f32) -> f32 {
        self.damper_state =
            flush_denormal(self.damper_state + damp_alpha * (feedback_sample - self.damper_state));
        let to_write = (input + self.damper_state * REFL_FEEDBACK).clamp(-STATE_LIMIT, STATE_LIMIT);
        self.samples[self.write_pos] = flush_denormal(to_write);
        self.write_pos = (self.write_pos + 1) & self.mask;
        self.damper_state
    }
}

#[derive(Debug, Clone, Copy)]
struct ChannelFilters {
    hp: Biquad,
    lp1: Biquad,
    lp2: Biquad,
    bubble_bp: Biquad,
}

impl ChannelFilters {
    fn new() -> Self {
        Self {
            hp: Biquad::new(BiquadCoefficients::IDENTITY),
            lp1: Biquad::new(BiquadCoefficients::IDENTITY),
            lp2: Biquad::new(BiquadCoefficients::IDENTITY),
            bubble_bp: Biquad::new(BiquadCoefficients::IDENTITY),
        }
    }

    fn reset(&mut self) {
        self.hp.reset();
        self.lp1.reset();
        self.lp2.reset();
        self.bubble_bp.reset();
    }
}

/// State of a randomized upward-chirping bubble grain.
#[derive(Debug, Clone, Copy)]
struct BubbleGenerator {
    prng: Xorshift32,
    start_freq_hz: f32,
    end_freq_hz: f32,
    progress: f32,
    step: f32,
    cooldown_frames: usize,
}

impl BubbleGenerator {
    fn new(seed: u32) -> Self {
        Self {
            prng: Xorshift32::new(seed),
            start_freq_hz: 650.0,
            end_freq_hz: 1_300.0,
            progress: 1.0,
            step: 0.001,
            cooldown_frames: 0,
        }
    }

    fn reset(&mut self) {
        self.prng.reset();
        self.start_freq_hz = 650.0;
        self.end_freq_hz = 1_300.0;
        self.progress = 1.0;
        self.step = 0.001;
        self.cooldown_frames = 0;
    }

    #[inline]
    fn tick(&mut self, bubbles_amount: f32, voice_envelope: f32, sample_rate: f32) -> (f32, f32) {
        if self.progress < 1.0 {
            let p = self.progress;
            self.progress += self.step;
            // Upward pitch chirp typical of rising air bubbles in water.
            let freq = self.start_freq_hz + (self.end_freq_hz - self.start_freq_hz) * (p * p);
            // Smooth Hann window over the bubble life `[0, 1)`.
            let window = 0.5 * (1.0 - (p * std::f32::consts::TAU).cos());
            return (freq, window);
        }

        if self.cooldown_frames > 0 {
            self.cooldown_frames -= 1;
            return (self.end_freq_hz, 0.0);
        }

        if bubbles_amount > 0.01 && voice_envelope > 1.0e-4 {
            // Spawn a new bubble with deterministic randomized duration & pitch range.
            let r_freq = self.prng.next_unit();
            let r_span = self.prng.next_unit();
            let r_dur = self.prng.next_unit();
            let r_gap = self.prng.next_unit();

            let start = 480.0 + r_freq * 680.0;
            let end = (start * (1.45 + 0.65 * r_span)).min(2_400.0);
            let duration_s = 0.032 + 0.055 * r_dur;
            let gap_s = (0.012 + 0.075 * (1.0 - 0.7 * bubbles_amount) * r_gap).max(0.005);

            self.start_freq_hz = start;
            self.end_freq_hz = end;
            self.progress = 0.0;
            self.step = 1.0 / (duration_s * sample_rate).max(16.0);
            self.cooldown_frames = (gap_s * sample_rate) as usize;
            return (self.start_freq_hz, 0.0);
        }

        (self.end_freq_hz, 0.0)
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
fn cutoff_to_alpha(cutoff_hz: f32, sample_rate: f32) -> f32 {
    if cutoff_hz >= sample_rate * 0.49 {
        return 1.0;
    }
    let omega = TAU * f64::from(cutoff_hz.max(20.0)) / f64::from(sample_rate);
    (1.0 - (-omega).exp()).clamp(0.0, 1.0) as f32
}

#[inline]
fn depth_to_cutoff_hz(depth: f32) -> f32 {
    let d = depth.clamp(DEPTH_MIN, DEPTH_MAX);
    SHALLOW_CUTOFF_HZ * (DEEP_CUTOFF_HZ / SHALLOW_CUTOFF_HZ).powf(d)
}

/// Underwater submersion effect implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Underwater {
    params: UnderwaterParams,
    sample_rate: f32,
    swell_phase_1: f64,
    swell_phase_2: f64,
    voice_env: f32,
    env_attack_alpha: f32,
    env_release_alpha: f32,
    refl_damp_alpha: f32,
    bubble_gen: BubbleGenerator,
    bubble_osc_phase: f64,
    current_bubble_freq_hz: f32,
    current_bubble_win: f32,
    filters: [ChannelFilters; MAX_CHANNELS],
    reflections: [ReflectionLine; MAX_CHANNELS],
    depth: SmoothedValue,
    bubbles: SmoothedValue,
    mix: SmoothedValue,
    control_countdown: usize,
}

impl Underwater {
    /// Creates an underwater processor with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(UnderwaterParams::new())
    }

    /// Creates an underwater processor controlled by `params`. Allocates.
    pub fn with_params(params: UnderwaterParams) -> Self {
        let depth = params.depth.get();
        let bubbles = params.bubbles.get();
        let mix = params.mix.get();

        let mut uw = Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            swell_phase_1: 0.0,
            swell_phase_2: 0.25,
            voice_env: 0.0,
            env_attack_alpha: cutoff_to_alpha(90.0, DEFAULT_SAMPLE_RATE_HZ),
            env_release_alpha: cutoff_to_alpha(12.0, DEFAULT_SAMPLE_RATE_HZ),
            refl_damp_alpha: cutoff_to_alpha(REFL_DAMPING_HZ, DEFAULT_SAMPLE_RATE_HZ),
            bubble_gen: BubbleGenerator::new(PRNG_SEED),
            bubble_osc_phase: 0.0,
            current_bubble_freq_hz: 700.0,
            current_bubble_win: 0.0,
            filters: [ChannelFilters::new(), ChannelFilters::new()],
            reflections: [
                ReflectionLine::new(REFL_TAP_LEFT_MS, REFL_MAX_MS, DEFAULT_SAMPLE_RATE_HZ),
                ReflectionLine::new(REFL_TAP_RIGHT_MS, REFL_MAX_MS, DEFAULT_SAMPLE_RATE_HZ),
            ],
            depth: SmoothedValue::new(depth, SMOOTHING_SECONDS),
            bubbles: SmoothedValue::new(bubbles, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, SMOOTHING_SECONDS),
            control_countdown: 0,
        };
        uw.configure_static_hp();
        uw.update_dynamic_filters(depth, 0.0, 700.0);
        uw
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> UnderwaterParams {
        self.params.clone()
    }

    fn configure_static_hp(&mut self) {
        let hp = BiquadCoefficients::high_pass(
            self.sample_rate,
            SUBMERSION_HP_HZ,
            std::f32::consts::FRAC_1_SQRT_2,
        );
        for ch in &mut self.filters {
            ch.hp.set_coefficients(hp);
        }
    }

    fn update_dynamic_filters(&mut self, depth: f32, swell_mod: f32, bubble_freq_hz: f32) {
        let base_cutoff = depth_to_cutoff_hz(depth);
        let cutoff = (base_cutoff * (1.0 + 0.22 * swell_mod)).clamp(220.0, 2_200.0);
        // Resonant Q grows slightly with depth for an authentic submerged occlusion peak.
        let q1 = 0.85 + 0.55 * depth.clamp(0.0, 1.0);
        let q2 = 0.70 + 0.35 * depth.clamp(0.0, 1.0);
        let lp1 = BiquadCoefficients::low_pass(self.sample_rate, cutoff, q1);
        let lp2 = BiquadCoefficients::low_pass(self.sample_rate, cutoff * 1.15, q2);
        let bp = BiquadCoefficients::band_pass(
            self.sample_rate,
            bubble_freq_hz.clamp(350.0, 2_600.0),
            4.5,
        );
        for ch in &mut self.filters {
            ch.lp1.set_coefficients(lp1);
            ch.lp2.set_coefficients(lp2);
            ch.bubble_bp.set_coefficients(bp);
        }
    }

    fn follow_parameters(&mut self) {
        self.depth.set_target(self.params.depth.get());
        self.bubbles.set_target(self.params.bubbles.get());
        self.mix.set_target(self.params.mix.get());
    }
}

impl Default for Underwater {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Underwater {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.env_attack_alpha = cutoff_to_alpha(90.0, self.sample_rate);
        self.env_release_alpha = cutoff_to_alpha(12.0, self.sample_rate);
        self.refl_damp_alpha = cutoff_to_alpha(REFL_DAMPING_HZ, self.sample_rate);
        self.reflections = [
            ReflectionLine::new(REFL_TAP_LEFT_MS, REFL_MAX_MS, self.sample_rate),
            ReflectionLine::new(REFL_TAP_RIGHT_MS, REFL_MAX_MS, self.sample_rate),
        ];

        self.depth.prepare(self.sample_rate);
        self.bubbles.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        let depth = self.params.depth.get();
        let bubbles = self.params.bubbles.get();
        let mix = self.params.mix.get();
        self.depth.set_target(depth);
        self.bubbles.set_target(bubbles);
        self.mix.set_target(mix);

        self.depth.snap_to_target();
        self.bubbles.snap_to_target();
        self.mix.snap_to_target();

        self.configure_static_hp();
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.depth.skip(frames);
            self.bubbles.skip(frames);
            return;
        }

        let sr = self.sample_rate;
        let inv_sr = 1.0 / f64::from(sr);
        let swell_step_1 = f64::from(SWELL_RATE_HZ) * inv_sr;
        let swell_step_2 = f64::from(SWELL_RATE_2_HZ) * inv_sr;
        let damp_alpha = self.refl_damp_alpha;

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let depth = self.depth.next().clamp(DEPTH_MIN, DEPTH_MAX);
            let bubbles = self.bubbles.next().clamp(BUBBLES_MIN, BUBBLES_MAX);
            let mix = self.mix.next();

            let dry_left = sanitize_sample(left[frame]);
            let dry_right = if has_right {
                sanitize_sample(right[frame])
            } else {
                dry_left
            };

            // Track incoming voice amplitude so bubbles are strictly voice-driven (silence in = silence out).
            let peak_in = dry_left.abs().max(dry_right.abs()).min(1.0);
            let env_alpha = if peak_in > self.voice_env {
                self.env_attack_alpha
            } else {
                self.env_release_alpha
            };
            self.voice_env =
                flush_denormal(self.voice_env + env_alpha * (peak_in - self.voice_env));

            let (bubble_freq, bubble_win) = self.bubble_gen.tick(bubbles, self.voice_env, sr);
            self.current_bubble_freq_hz = bubble_freq;
            self.current_bubble_win = bubble_win;

            let swell = 0.7 * (self.swell_phase_1 * TAU).sin() as f32
                + 0.3 * (self.swell_phase_2 * TAU).sin() as f32;
            self.swell_phase_1 += swell_step_1;
            if self.swell_phase_1 >= 1.0 {
                self.swell_phase_1 -= self.swell_phase_1.floor();
            }
            self.swell_phase_2 += swell_step_2;
            if self.swell_phase_2 >= 1.0 {
                self.swell_phase_2 -= self.swell_phase_2.floor();
            }

            if self.control_countdown == 0 {
                self.control_countdown = CONTROL_INTERVAL_FRAMES;
                self.update_dynamic_filters(depth, swell, self.current_bubble_freq_hz);
            }
            self.control_countdown -= 1;

            // Bubble warble oscillator modulated by voice envelope + resonant bandpass filter.
            let bubble_osc = (self.bubble_osc_phase * TAU).sin() as f32;
            self.bubble_osc_phase += f64::from(self.current_bubble_freq_hz) * inv_sr;
            if self.bubble_osc_phase >= 1.0 {
                self.bubble_osc_phase -= self.bubble_osc_phase.floor();
            }
            let bubble_mod = bubbles * self.current_bubble_win;

            // Channel 0 submersion + bubble warble.
            let hp_l = self.filters[0].hp.process_sample(dry_left);
            let sub_l = self.filters[0]
                .lp2
                .process_sample(self.filters[0].lp1.process_sample(hp_l));
            let bp_l = self.filters[0].bubble_bp.process_sample(hp_l);
            // Combines ring/AM warble on the voice band-pass and envelope-scaled bubble chirp,
            // both strictly proportional to incoming signal energy so silence in = silence out.
            let warble_l = (bp_l * (0.85 + 0.65 * bubble_osc) + self.voice_env * bubble_osc * 0.45)
                * bubble_mod
                * 1.35;
            let core_l = sub_l * (1.0 - 0.35 * bubble_mod) + warble_l;

            let core_r = if has_right {
                let hp_r = self.filters[1].hp.process_sample(dry_right);
                let sub_r = self.filters[1]
                    .lp2
                    .process_sample(self.filters[1].lp1.process_sample(hp_r));
                let bp_r = self.filters[1].bubble_bp.process_sample(hp_r);
                let warble_r = (bp_r * (0.85 - 0.65 * bubble_osc)
                    + self.voice_env * bubble_osc * 0.45)
                    * bubble_mod
                    * 1.35;
                sub_r * (1.0 - 0.35 * bubble_mod) + warble_r
            } else {
                core_l
            };

            // Short lush cross-coupled water reflection.
            let tap_l = self.reflections[0].read();
            let tap_r = self.reflections[1].read();
            let refl_l = self.reflections[0].push_damped(core_l, tap_r, damp_alpha);
            let refl_r = self.reflections[1].push_damped(core_r, tap_l, damp_alpha);

            let refl_mix = REFL_GAIN * (0.45 + 0.55 * depth);
            let wet_left = core_l + refl_l * refl_mix;
            let wet_right = core_r + refl_r * refl_mix;

            if mix > 0.0 {
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
                if has_right {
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
        self.swell_phase_1 = 0.0;
        self.swell_phase_2 = 0.25;
        self.voice_env = 0.0;
        self.bubble_gen.reset();
        self.bubble_osc_phase = 0.0;
        self.current_bubble_freq_hz = 700.0;
        self.current_bubble_win = 0.0;
        for ch in &mut self.filters {
            ch.reset();
        }
        for refl in &mut self.reflections {
            refl.reset();
        }
        self.depth.snap_to_target();
        self.bubbles.snap_to_target();
        self.mix.snap_to_target();
        self.update_dynamic_filters(self.depth.current(), 0.0, 700.0);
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

    fn make_underwater(depth: f32, bubbles: f32, mix: f32, channels: usize) -> Underwater {
        let params = UnderwaterParams::new();
        params.depth.set(depth);
        params.bubbles.set(bubbles);
        params.mix.set(mix);
        let mut processor = Underwater::with_params(params);
        processor.prepare(&ProcessSpec { channels, ..SPEC });
        processor
    }

    fn run_mono(processor: &mut Underwater, input: &[f32], block_size: usize) -> Vec<f32> {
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
        let mut processor = make_underwater(0.9, 0.9, 0.0, 1);
        assert_eq!(processor.latency_frames(), 0);
        let mut input = sine(440.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut processor, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn submersion_low_pass_strongly_attenuates_high_frequencies() {
        let mut processor = make_underwater(0.85, 0.0, 1.0, 1);
        let low_tone = sine(300.0, 0.5, 9_600);
        let high_tone = sine(6_000.0, 0.5, 9_600);

        let low_out = run_mono(&mut processor, &low_tone, 480);
        processor.reset();
        let high_out = run_mono(&mut processor, &high_tone, 480);

        let low_rms = rms(&low_out[4_800..]);
        let high_rms = rms(&high_out[4_800..]);
        assert!(
            high_rms < low_rms * 0.03,
            "expected >30 dB high-frequency submersion attenuation: low={low_rms}, high={high_rms}"
        );
    }

    #[test]
    fn deeper_setting_lowers_cutoff_frequency() {
        let probe = sine(1_100.0, 0.5, 9_600);
        let mut shallow = make_underwater(0.0, 0.0, 1.0, 1);
        let mut deep = make_underwater(1.0, 0.0, 1.0, 1);

        let shallow_rms = rms(&run_mono(&mut shallow, &probe, 480)[4_800..]);
        let deep_rms = rms(&run_mono(&mut deep, &probe, 480)[4_800..]);
        assert!(
            deep_rms < shallow_rms * 0.25,
            "expected deep setting to attenuate 1.1 kHz much more than shallow: shallow={shallow_rms}, deep={deep_rms}"
        );
    }

    #[test]
    fn bubbles_add_deterministic_warble_when_voice_is_present() {
        let input = sine(280.0, 0.6, 12_000);
        let mut no_bubbles = make_underwater(0.65, 0.0, 1.0, 1);
        let mut with_bubbles = make_underwater(0.65, 1.0, 1.0, 1);

        let smooth_out = run_mono(&mut no_bubbles, &input, 480);
        let bubbly_out = run_mono(&mut with_bubbles, &input, 480);

        let diff_rms = rms(&smooth_out
            .iter()
            .zip(&bubbly_out)
            .map(|(a, b)| a - b)
            .collect::<Vec<_>>());
        assert!(
            diff_rms > 0.02,
            "expected bubbles to noticeably modulate active speech, diff_rms={diff_rms}"
        );

        // Deterministic after reset.
        with_bubbles.reset();
        let bubbly_again = run_mono(&mut with_bubbles, &input, 480);
        assert_eq!(bubbly_out, bubbly_again);
    }

    #[test]
    fn silence_in_gives_silence_out() {
        let mut processor = make_underwater(0.8, 1.0, 1.0, 1);
        let silence = vec![0.0; 4_800];
        let output = run_mono(&mut processor, &silence, 240);
        assert!(output.iter().all(|&s| s == 0.0));

        // And after speech stops, tail decays cleanly to exact 0.0.
        run_mono(&mut processor, &sine(300.0, 0.7, 2_400), 240);
        let tail = run_mono(&mut processor, &vec![0.0; 48_000], 480);
        assert!(tail.iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(tail[tail.len() - 480..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut processor = make_underwater(DEPTH_MAX, BUBBLES_MAX, 1.0, 2);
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
        .take(1_400)
        .collect();
        let mut buffer = AudioBuffer::new(2, 1_400);
        buffer.channel_mut(0).copy_from_slice(&input);
        buffer.channel_mut(1).copy_from_slice(&input);
        processor.process(&mut buffer);
        assert!(
            buffer
                .channel(0)
                .iter()
                .all(|s| s.is_finite() && s.abs() <= STATE_LIMIT)
        );
        assert!(
            buffer
                .channel(1)
                .iter()
                .all(|s| s.is_finite() && s.abs() <= STATE_LIMIT)
        );
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(320.0, 0.5, 2_000);
        let reference = run_mono(&mut make_underwater(0.6, 0.5, 0.85, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_underwater(0.6, 0.5, 0.85, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut processor = make_underwater(0.2, 0.0, 0.0, 1);
        let params = processor.params();
        let input = sine(240.0, 0.5, 4_800);
        let mut output = run_mono(&mut processor, &input[..1_200], 120);
        params.mix.set(1.0);
        params.depth.set(0.95);
        params.bubbles.set(0.75);
        output.extend(run_mono(&mut processor, &input[1_200..], 120));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.15, "largest step was {max_step}");
    }
}
