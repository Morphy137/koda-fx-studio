//! Algorithmic Feedback Delay Network (FDN) reverb (task 4.5).
//!
//! [`Reverb`] uses an 8-channel Hadamard feedback delay network with
//! pre-delay, two-stage input diffusion and per-line low-pass damping. All
//! memory is pre-allocated in `prepare` (no files and no convolution).
//!
//! # Signal flow
//!
//! ```text
//! input ─┬────────────────────────────────────────────────────────┬─► (mix) ─► output
//!        └─► [pre-delay] ─► [2x all-pass] ─► [8-ch Hadamard FDN] ─┘
//!                                               ▲            │
//!                                               └─ g_i · LP ─┘
//! ```
//!
//! * **Decay time accuracy:** feedback gains `g_i = 10^(-3 · m_i / (RT60 · f_s))`
//!   are computed from each line's current delay length `m_i`, so low-mid
//!   reverberation decays by 60 dB in `decay_time_s` seconds regardless of `size`.
//! * **Factory settings:** [`CAVE`], [`CATHEDRAL`], [`BATHROOM`] and [`ROOM`]
//!   (also exposed as constants on [`ReverbSettings`]).
//! * **Latency:** `0` frames (dry audio passes straight through).
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).

use std::f64::consts::TAU;

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Minimum room size (`0.0` = compact space).
pub const SIZE_MIN: f32 = 0.0;
/// Maximum room size (`1.0` = cavernous space).
pub const SIZE_MAX: f32 = 1.0;
/// Default room size.
pub const SIZE_DEFAULT: f32 = 0.45;
/// Shortest RT60 decay time, in seconds.
pub const DECAY_MIN_S: f32 = 0.1;
/// Longest RT60 decay time, in seconds.
pub const DECAY_MAX_S: f32 = 10.0;
/// Default RT60 decay time, in seconds.
pub const DECAY_DEFAULT_S: f32 = 1.2;
/// Minimum high-frequency damping (`0.0` = bright / flat decay).
pub const DAMPING_MIN: f32 = 0.0;
/// Maximum high-frequency damping (`1.0` = dark / warm walls).
pub const DAMPING_MAX: f32 = 1.0;
/// Default high-frequency damping.
pub const DAMPING_DEFAULT: f32 = 0.4;
/// Minimum pre-delay, in milliseconds.
pub const PRE_DELAY_MIN_MS: f32 = 0.0;
/// Maximum pre-delay, in milliseconds.
pub const PRE_DELAY_MAX_MS: f32 = 200.0;
/// Default pre-delay, in milliseconds.
pub const PRE_DELAY_DEFAULT_MS: f32 = 12.0;
/// Default dry/wet mix (`0.0` = dry, `1.0` = wet only).
pub const DEFAULT_MIX: f32 = 0.25;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const FDN_LINES: usize = 8;
const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const REFERENCE_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;

const SIZE_SCALE_MIN: f32 = 0.35;
const SIZE_SCALE_MAX: f32 = 1.85;
/// Mutually prime base delay lengths at 48 kHz (approx. 20.8 ms to 56.0 ms).
const BASE_DELAYS_48K: [usize; FDN_LINES] = [997, 1_153, 1_327, 1_559, 1_801, 2_089, 2_381, 2_687];
/// Short input diffuser lengths at 48 kHz (approx. 1.9 ms and 3.7 ms).
const DIFFUSER_DELAYS_48K: [usize; 2] = [91, 179];
const DIFFUSER_GAIN: f32 = 0.5;

const DAMPING_BRIGHT_HZ: f32 = 20_000.0;
const DAMPING_DARK_HZ: f32 = 800.0;
const MAX_FEEDBACK_GAIN: f64 = 0.9995;
const INPUT_INJECT_GAIN: f32 = 0.5 * std::f32::consts::FRAC_1_SQRT_2 * 0.5; // 0.5 / sqrt(8)
const OUTPUT_TAP_GAIN: f32 = std::f32::consts::FRAC_1_SQRT_2 * 0.5; // 1 / sqrt(8)
const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;
const STATE_LIMIT: f32 = 25_000.0;

/// Snapshot of [`Reverb`] parameters, used for factory presets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbSettings {
    /// Room size (`SIZE_MIN..=SIZE_MAX`).
    pub size: f32,
    /// RT60 decay time in seconds (`DECAY_MIN_S..=DECAY_MAX_S`).
    pub decay_time_s: f32,
    /// High-frequency damping (`DAMPING_MIN..=DAMPING_MAX`).
    pub damping: f32,
    /// Pre-delay before reverberation onset, in milliseconds (`PRE_DELAY_MIN_MS..=PRE_DELAY_MAX_MS`).
    pub pre_delay_ms: f32,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: f32,
}

impl ReverbSettings {
    /// Factory preset: natural medium room.
    pub const ROOM: Self = Self {
        size: 0.45,
        decay_time_s: 0.9,
        damping: 0.45,
        pre_delay_ms: 12.0,
        mix: 0.25,
    };

    /// Factory preset: small, bright tiled bathroom.
    pub const BATHROOM: Self = Self {
        size: 0.15,
        decay_time_s: 0.55,
        damping: 0.15,
        pre_delay_ms: 3.0,
        mix: 0.35,
    };

    /// Factory preset: large, luminous cathedral.
    pub const CATHEDRAL: Self = Self {
        size: 0.90,
        decay_time_s: 4.5,
        damping: 0.35,
        pre_delay_ms: 45.0,
        mix: 0.40,
    };

    /// Factory preset: massive, dark cave.
    pub const CAVE: Self = Self {
        size: 1.0,
        decay_time_s: 6.5,
        damping: 0.65,
        pre_delay_ms: 60.0,
        mix: 0.45,
    };
}

/// Factory preset: massive, dark cave.
pub const CAVE: ReverbSettings = ReverbSettings::CAVE;
/// Factory preset: large, luminous cathedral.
pub const CATHEDRAL: ReverbSettings = ReverbSettings::CATHEDRAL;
/// Factory preset: small, bright tiled bathroom.
pub const BATHROOM: ReverbSettings = ReverbSettings::BATHROOM;
/// Factory preset: natural medium room.
pub const ROOM: ReverbSettings = ReverbSettings::ROOM;

/// Lock-free parameters for [`Reverb`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct ReverbParams {
    /// Room size (`SIZE_MIN..=SIZE_MAX`).
    pub size: FloatParam,
    /// RT60 decay time in seconds (`DECAY_MIN_S..=DECAY_MAX_S`).
    pub decay_time_s: FloatParam,
    /// High-frequency damping (`DAMPING_MIN..=DAMPING_MAX`).
    pub damping: FloatParam,
    /// Pre-delay in milliseconds (`PRE_DELAY_MIN_MS..=PRE_DELAY_MAX_MS`).
    pub pre_delay_ms: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl ReverbParams {
    /// Creates parameters with [`ROOM`] defaults. Allocates.
    pub fn new() -> Self {
        Self::from_settings(ROOM)
    }

    /// Creates parameters initialized from `settings`. Allocates.
    pub fn from_settings(settings: ReverbSettings) -> Self {
        Self {
            size: FloatParam::new(settings.size, SIZE_MIN, SIZE_MAX),
            decay_time_s: FloatParam::new(settings.decay_time_s, DECAY_MIN_S, DECAY_MAX_S),
            damping: FloatParam::new(settings.damping, DAMPING_MIN, DAMPING_MAX),
            pre_delay_ms: FloatParam::new(
                settings.pre_delay_ms,
                PRE_DELAY_MIN_MS,
                PRE_DELAY_MAX_MS,
            ),
            mix: FloatParam::new(settings.mix, 0.0, 1.0),
        }
    }

    /// Applies all fields of `settings` to these parameters. Real-time safe.
    pub fn apply(&self, settings: ReverbSettings) {
        self.size.set(settings.size);
        self.decay_time_s.set(settings.decay_time_s);
        self.damping.set(settings.damping);
        self.pre_delay_ms.set(settings.pre_delay_ms);
        self.mix.set(settings.mix);
    }
}

impl Default for ReverbParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
struct RingDelay {
    samples: Vec<f32>,
    mask: usize,
    max_delay_frames: usize,
    write_pos: usize,
}

impl RingDelay {
    fn new(max_delay_frames: usize) -> Self {
        let max_delay_frames = max_delay_frames.max(2);
        let capacity = (max_delay_frames + 2).next_power_of_two();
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
    fn read_interpolated(&self, delay_frames: f32) -> f32 {
        let clamped = delay_frames.clamp(1.0, self.max_delay_frames as f32);
        let int_delay = clamped.floor() as usize;
        let frac = clamped - int_delay as f32;
        let idx0 = self.write_pos.wrapping_sub(int_delay) & self.mask;
        let idx1 = self.write_pos.wrapping_sub(int_delay + 1) & self.mask;
        let s0 = self.samples[idx0];
        let s1 = self.samples[idx1];
        s0 + frac * (s1 - s0)
    }

    #[inline]
    fn process_pre_delay(&mut self, input: f32, delay_frames: f32) -> f32 {
        let clamped = delay_frames.clamp(0.0, self.max_delay_frames as f32);
        let delayed = if clamped < 1.0 {
            let prev = self.samples[self.write_pos.wrapping_sub(1) & self.mask];
            input + clamped * (prev - input)
        } else {
            self.read_interpolated(clamped)
        };
        self.push(input);
        delayed
    }

    #[inline]
    fn push(&mut self, sample: f32) {
        self.samples[self.write_pos] = flush_denormal(sample.clamp(-STATE_LIMIT, STATE_LIMIT));
        self.write_pos = (self.write_pos + 1) & self.mask;
    }
}

#[derive(Debug, Clone)]
struct AllPassDiffuser {
    delay: RingDelay,
    delay_frames: f32,
}

impl AllPassDiffuser {
    fn new(delay_48k: usize, sample_rate: f32) -> Self {
        let frames =
            ((delay_48k as f32 * sample_rate / REFERENCE_SAMPLE_RATE_HZ).round() as usize).max(2);
        Self {
            delay: RingDelay::new(frames),
            delay_frames: frames as f32,
        }
    }

    fn reset(&mut self) {
        self.delay.reset();
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let delayed = self.delay.read_interpolated(self.delay_frames);
        let v = input + DIFFUSER_GAIN * delayed;
        self.delay.push(v);
        delayed - DIFFUSER_GAIN * v
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct OnePoleLowPass {
    state: f32,
}

impl OnePoleLowPass {
    fn reset(&mut self) {
        self.state = 0.0;
    }

    #[inline]
    fn process(&mut self, input: f32, alpha: f32) -> f32 {
        self.state = flush_denormal(self.state + alpha * (input - self.state));
        self.state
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
fn size_to_scale(size: f32) -> f32 {
    let clamped = size.clamp(SIZE_MIN, SIZE_MAX);
    SIZE_SCALE_MIN + (SIZE_SCALE_MAX - SIZE_SCALE_MIN) * clamped
}

#[inline]
fn damping_to_alpha(damping: f32, sample_rate: f32) -> f32 {
    let damping = damping.clamp(DAMPING_MIN, DAMPING_MAX);
    if damping <= 0.0 {
        return 1.0;
    }
    let cutoff = DAMPING_BRIGHT_HZ * (DAMPING_DARK_HZ / DAMPING_BRIGHT_HZ).powf(damping);
    if cutoff >= sample_rate * 0.49 {
        return 1.0;
    }
    let omega = TAU * f64::from(cutoff) / f64::from(sample_rate);
    (1.0 - (-omega).exp()).clamp(0.0, 1.0) as f32
}

/// Fast Walsh-Hadamard transform of order 8, normalized by `1 / sqrt(8)`.
#[inline]
fn hadamard8(x: &mut [f32; FDN_LINES]) {
    for i in (0..FDN_LINES).step_by(2) {
        let a = x[i];
        let b = x[i + 1];
        x[i] = a + b;
        x[i + 1] = a - b;
    }
    for i in (0..FDN_LINES).step_by(4) {
        for j in 0..2 {
            let a = x[i + j];
            let b = x[i + j + 2];
            x[i + j] = a + b;
            x[i + j + 2] = a - b;
        }
    }
    for j in 0..4 {
        let a = x[j];
        let b = x[j + 4];
        x[j] = a + b;
        x[j + 4] = a - b;
    }
    for v in x.iter_mut() {
        *v *= OUTPUT_TAP_GAIN;
    }
}

/// Algorithmic 8-line FDN reverb implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Reverb {
    params: ReverbParams,
    sample_rate: f32,
    pre_delays: [RingDelay; MAX_CHANNELS],
    diffusers: [[AllPassDiffuser; 2]; MAX_CHANNELS],
    fdn_lines: [RingDelay; FDN_LINES],
    fdn_dampers: [OnePoleLowPass; FDN_LINES],
    size: SmoothedValue,
    decay_time_s: SmoothedValue,
    damping: SmoothedValue,
    pre_delay_ms: SmoothedValue,
    mix: SmoothedValue,
    applied_damping: f32,
    cached_alpha: f32,
    applied_size: f32,
    applied_decay_s: f32,
    cached_delays: [f32; FDN_LINES],
    cached_gains: [f32; FDN_LINES],
}

impl Reverb {
    /// Creates a reverb with [`ROOM`] defaults, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(ReverbParams::new())
    }

    /// Creates a reverb initialized from a factory [`ReverbSettings`]. Allocates.
    pub fn from_settings(settings: ReverbSettings) -> Self {
        Self::with_params(ReverbParams::from_settings(settings))
    }

    /// Creates a reverb controlled by `params`. Allocates.
    pub fn with_params(params: ReverbParams) -> Self {
        let size = params.size.get();
        let decay = params.decay_time_s.get();
        let damping = params.damping.get();
        let pre_delay = params.pre_delay_ms.get();
        let mix = params.mix.get();

        let mut reverb = Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            pre_delays: Self::alloc_pre_delays(DEFAULT_SAMPLE_RATE_HZ),
            diffusers: Self::alloc_diffusers(DEFAULT_SAMPLE_RATE_HZ),
            fdn_lines: Self::alloc_fdn_lines(DEFAULT_SAMPLE_RATE_HZ),
            fdn_dampers: [OnePoleLowPass::default(); FDN_LINES],
            size: SmoothedValue::new(size, SMOOTHING_SECONDS),
            decay_time_s: SmoothedValue::new(decay, SMOOTHING_SECONDS),
            damping: SmoothedValue::new(damping, SMOOTHING_SECONDS),
            pre_delay_ms: SmoothedValue::new(pre_delay, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, SMOOTHING_SECONDS),
            applied_damping: -1.0,
            cached_alpha: 1.0,
            applied_size: -1.0,
            applied_decay_s: -1.0,
            cached_delays: [0.0; FDN_LINES],
            cached_gains: [0.0; FDN_LINES],
        };
        reverb.update_damping_cache(damping);
        reverb.update_fdn_cache(size, decay);
        reverb
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> ReverbParams {
        self.params.clone()
    }

    fn alloc_pre_delays(sample_rate: f32) -> [RingDelay; MAX_CHANNELS] {
        let max_frames =
            ((PRE_DELAY_MAX_MS * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize).max(2);
        std::array::from_fn(|_| RingDelay::new(max_frames))
    }

    fn alloc_diffusers(sample_rate: f32) -> [[AllPassDiffuser; 2]; MAX_CHANNELS] {
        std::array::from_fn(|_| {
            [
                AllPassDiffuser::new(DIFFUSER_DELAYS_48K[0], sample_rate),
                AllPassDiffuser::new(DIFFUSER_DELAYS_48K[1], sample_rate),
            ]
        })
    }

    fn alloc_fdn_lines(sample_rate: f32) -> [RingDelay; FDN_LINES] {
        let sr_ratio = sample_rate / REFERENCE_SAMPLE_RATE_HZ;
        std::array::from_fn(|i| {
            let max_frames =
                ((BASE_DELAYS_48K[i] as f32 * sr_ratio * SIZE_SCALE_MAX).ceil() as usize).max(2);
            RingDelay::new(max_frames)
        })
    }

    #[inline]
    fn update_damping_cache(&mut self, damping: f32) -> f32 {
        if (damping - self.applied_damping).abs() > 1e-5 {
            self.applied_damping = damping;
            self.cached_alpha = damping_to_alpha(damping, self.sample_rate);
        }
        self.cached_alpha
    }

    #[inline]
    fn update_fdn_cache(&mut self, size: f32, decay_time_s: f32) {
        if (size - self.applied_size).abs() <= 1e-5
            && (decay_time_s - self.applied_decay_s).abs() <= 1e-5
        {
            return;
        }
        self.applied_size = size;
        self.applied_decay_s = decay_time_s;

        let sr_ratio = self.sample_rate / REFERENCE_SAMPLE_RATE_HZ;
        let scale = size_to_scale(size);
        let decay = f64::from(decay_time_s.clamp(DECAY_MIN_S, DECAY_MAX_S));
        let sr = f64::from(self.sample_rate);

        for (i, &base_delay) in BASE_DELAYS_48K.iter().enumerate() {
            let delay_frames = (base_delay as f32 * sr_ratio * scale).max(2.0);
            self.cached_delays[i] = delay_frames;
            let exponent = -3.0 * f64::from(delay_frames) / (decay * sr);
            self.cached_gains[i] = 10.0_f64.powf(exponent).clamp(0.0, MAX_FEEDBACK_GAIN) as f32;
        }
    }

    fn follow_parameters(&mut self) {
        self.size.set_target(self.params.size.get());
        self.decay_time_s.set_target(self.params.decay_time_s.get());
        self.damping.set_target(self.params.damping.get());
        self.pre_delay_ms.set_target(self.params.pre_delay_ms.get());
        self.mix.set_target(self.params.mix.get());
    }
}

impl Default for Reverb {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Reverb {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.pre_delays = Self::alloc_pre_delays(self.sample_rate);
        self.diffusers = Self::alloc_diffusers(self.sample_rate);
        self.fdn_lines = Self::alloc_fdn_lines(self.sample_rate);

        self.size.prepare(self.sample_rate);
        self.decay_time_s.prepare(self.sample_rate);
        self.damping.prepare(self.sample_rate);
        self.pre_delay_ms.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        let size = self.params.size.get();
        let decay = self.params.decay_time_s.get();
        let damping = self.params.damping.get();
        self.size.set_target(size);
        self.decay_time_s.set_target(decay);
        self.damping.set_target(damping);
        self.pre_delay_ms.set_target(self.params.pre_delay_ms.get());
        self.mix.set_target(self.params.mix.get());

        self.size.snap_to_target();
        self.decay_time_s.snap_to_target();
        self.damping.snap_to_target();
        self.pre_delay_ms.snap_to_target();
        self.mix.snap_to_target();

        self.applied_damping = -1.0;
        self.applied_size = -1.0;
        self.applied_decay_s = -1.0;
        self.update_damping_cache(damping);
        self.update_fdn_cache(size, decay);
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        let frames_per_ms = self.sample_rate / MILLISECONDS_PER_SECOND;
        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let size = self.size.next();
            let decay = self.decay_time_s.next();
            let damping = self.damping.next();
            let pre_delay_frames = self.pre_delay_ms.next() * frames_per_ms;
            let mix = self.mix.next();

            let alpha = self.update_damping_cache(damping);
            self.update_fdn_cache(size, decay);

            let dry_left = sanitize_sample(left[frame]);
            let pre_left = self.pre_delays[0].process_pre_delay(dry_left, pre_delay_frames);
            let diff0_left = self.diffusers[0][0].process(pre_left);
            let diff_left = self.diffusers[0][1].process(diff0_left);

            let diff_right = if has_right {
                let dry_right = sanitize_sample(right[frame]);
                let pre_right = self.pre_delays[1].process_pre_delay(dry_right, pre_delay_frames);
                let diff0_right = self.diffusers[1][0].process(pre_right);
                self.diffusers[1][1].process(diff0_right)
            } else {
                diff_left
            };

            let mut line_outputs = [0.0_f32; FDN_LINES];
            for (i, out) in line_outputs.iter_mut().enumerate() {
                *out = self.fdn_lines[i].read_interpolated(self.cached_delays[i]);
            }

            let mut mixed = line_outputs;
            hadamard8(&mut mixed);

            let inject_left = diff_left * INPUT_INJECT_GAIN;
            let inject_right = diff_right * INPUT_INJECT_GAIN;
            for (i, &mixed_sample) in mixed.iter().enumerate() {
                let damped = self.fdn_dampers[i].process(mixed_sample, alpha);
                let inject = if i % 2 == 0 {
                    inject_left
                } else {
                    inject_right
                };
                self.fdn_lines[i].push(inject + damped * self.cached_gains[i]);
            }

            if mix > 0.0 {
                // Orthogonal left/right output taps from the 8 FDN lines.
                let wet_left = (line_outputs[0] - line_outputs[1] + line_outputs[2]
                    - line_outputs[3]
                    + line_outputs[4]
                    - line_outputs[5]
                    + line_outputs[6]
                    - line_outputs[7])
                    * OUTPUT_TAP_GAIN;
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };

                if has_right {
                    let dry_right = sanitize_sample(right[frame]);
                    let wet_right =
                        (line_outputs[0] + line_outputs[1] - line_outputs[2] - line_outputs[3]
                            + line_outputs[4]
                            + line_outputs[5]
                            - line_outputs[6]
                            - line_outputs[7])
                            * OUTPUT_TAP_GAIN;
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
        for pre in &mut self.pre_delays {
            pre.reset();
        }
        for pair in &mut self.diffusers {
            for stage in pair {
                stage.reset();
            }
        }
        for line in &mut self.fdn_lines {
            line.reset();
        }
        for damper in &mut self.fdn_dampers {
            damper.reset();
        }
        self.size.snap_to_target();
        self.decay_time_s.snap_to_target();
        self.damping.snap_to_target();
        self.pre_delay_ms.snap_to_target();
        self.mix.snap_to_target();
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

    fn make_reverb(settings: ReverbSettings, channels: usize) -> Reverb {
        let mut reverb = Reverb::from_settings(settings);
        reverb.prepare(&ProcessSpec { channels, ..SPEC });
        reverb
    }

    fn run_mono(processor: &mut Reverb, input: &[f32], block_size: usize) -> Vec<f32> {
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

    /// Estimates RT60 via Schroeder backward integration (T30 extrapolated 2x).
    fn measure_rt60_seconds(impulse_response: &[f32], sample_rate: f32) -> f32 {
        let total_energy: f64 = impulse_response
            .iter()
            .map(|&s| f64::from(s) * f64::from(s))
            .sum();
        assert!(total_energy > 0.0, "impulse response had zero energy");

        let mut remaining = total_energy;
        let mut t_minus_5 = None;
        let mut t_minus_35 = None;
        for (i, &s) in impulse_response.iter().enumerate() {
            let db = 10.0 * (remaining / total_energy).max(1e-12).log10();
            if t_minus_5.is_none() && db <= -5.0 {
                t_minus_5 = Some(i as f32 / sample_rate);
            }
            if t_minus_35.is_none() && db <= -35.0 {
                t_minus_35 = Some(i as f32 / sample_rate);
                break;
            }
            remaining = (remaining - f64::from(s) * f64::from(s)).max(0.0);
        }

        let t5 = t_minus_5.expect("never reached -5 dB");
        let t35 = t_minus_35.expect("never reached -35 dB");
        (t35 - t5) * 2.0
    }

    #[test]
    fn mix_zero_is_bit_exact_bypass() {
        let mut reverb = make_reverb(
            ReverbSettings {
                mix: 0.0,
                ..CATHEDRAL
            },
            1,
        );
        assert_eq!(reverb.latency_frames(), 0);
        let mut input: Vec<f32> = (0..2_000).map(|i| (i as f32 * 0.07).sin() * 0.5).collect();
        input[0] = -0.0;
        let output = run_mono(&mut reverb, &input, 160);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn factory_presets_are_distinct_and_apply_cleanly() {
        let presets = [BATHROOM, ROOM, CATHEDRAL, CAVE];
        for (idx, &preset) in presets.iter().enumerate() {
            let mut reverb = make_reverb(preset, 1);
            let mut input = vec![0.0_f32; 4_800];
            input[0] = 1.0;
            let output = run_mono(&mut reverb, &input, 480);
            assert!(
                output.iter().any(|&s| s.abs() > 1e-4),
                "preset {idx} silent"
            );
            assert!(output.iter().all(|s| s.is_finite()));
        }
        const {
            assert!(BATHROOM.decay_time_s < ROOM.decay_time_s);
            assert!(ROOM.decay_time_s < CATHEDRAL.decay_time_s);
            assert!(CATHEDRAL.decay_time_s < CAVE.decay_time_s);
        }
    }

    #[test]
    fn decay_time_matches_requested_rt60_within_20_percent() {
        for requested_rt60 in [0.6_f32, 1.5, 3.0] {
            let settings = ReverbSettings {
                size: 0.5,
                decay_time_s: requested_rt60,
                damping: 0.0,
                pre_delay_ms: 0.0,
                mix: 1.0,
            };
            let mut reverb = make_reverb(settings, 1);
            // Run long enough (> 2 * RT60) so truncation bias in Schroeder integral is negligible.
            let frames = ((requested_rt60 * 2.5) * SAMPLE_RATE_HZ) as usize;
            let mut input = vec![0.0_f32; frames];
            input[0] = 1.0;
            let ir = run_mono(&mut reverb, &input, 480);
            let measured = measure_rt60_seconds(&ir, SAMPLE_RATE_HZ);
            let rel_err = (measured - requested_rt60).abs() / requested_rt60;
            assert!(
                rel_err <= 0.20,
                "RT60 requested {requested_rt60} s, measured {measured} s (error {:.1}%)",
                rel_err * 100.0
            );
        }
    }

    #[test]
    fn pre_delay_shifts_reverb_onset() {
        let mut reverb = make_reverb(
            ReverbSettings {
                pre_delay_ms: 50.0,
                mix: 1.0,
                ..ROOM
            },
            1,
        );
        let mut input = vec![0.0_f32; 4_800];
        input[0] = 1.0;
        let output = run_mono(&mut reverb, &input, 480);
        // 50 ms at 48 kHz = 2400 frames; input diffusers add ~91 frames before FDN.
        assert!(
            output[..2_400].iter().all(|&s| s == 0.0),
            "reverb arrived before 50 ms pre-delay"
        );
        assert!(
            output[2_400..].iter().any(|&s| s.abs() > 1e-3),
            "reverb never arrived after 50 ms pre-delay"
        );
    }

    #[test]
    fn silence_in_gives_silence_out_after_tail() {
        let mut reverb = make_reverb(
            ReverbSettings {
                decay_time_s: 0.2,
                pre_delay_ms: 0.0,
                mix: 1.0,
                ..ROOM
            },
            1,
        );
        let mut burst = vec![0.0_f32; 480];
        burst[0] = 1.0;
        run_mono(&mut reverb, &burst, 480);

        // After ~3 seconds (~15 * RT60 = -900 dB), all FDN state flushes to zero.
        let silence = vec![0.0_f32; 144_000];
        let output = run_mono(&mut reverb, &silence, 480);
        assert!(output.iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(output[output.len() - 480..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_max_decay_stay_finite_and_bounded() {
        let mut reverb = make_reverb(
            ReverbSettings {
                size: SIZE_MAX,
                decay_time_s: DECAY_MAX_S,
                damping: 0.0,
                pre_delay_ms: PRE_DELAY_MAX_MS,
                mix: 1.0,
            },
            2,
        );
        let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
        for _ in 0..200 {
            buffer.set_frames(MAX_FRAMES);
            buffer.channel_mut(0).fill(1.0);
            buffer.channel_mut(1).fill(-1.0);
            reverb.process(&mut buffer);
            assert!(
                buffer
                    .channel(0)
                    .iter()
                    .all(|s| s.is_finite() && s.abs() < 500.0)
            );
            assert!(
                buffer
                    .channel(1)
                    .iter()
                    .all(|s| s.is_finite() && s.abs() < 500.0)
            );
        }

        buffer.set_frames(4);
        buffer
            .channel_mut(0)
            .copy_from_slice(&[f32::NAN, f32::INFINITY, -f32::INFINITY, 1.0e20]);
        buffer
            .channel_mut(1)
            .copy_from_slice(&[f32::NAN, 1.0e20, f32::INFINITY, -f32::INFINITY]);
        reverb.process(&mut buffer);
        assert!(buffer.channel(0).iter().all(|s| s.is_finite()));
        assert!(buffer.channel(1).iter().all(|s| s.is_finite()));
    }

    #[test]
    fn stereo_produces_decorrelated_wet_channels() {
        let mut reverb = make_reverb(ROOM, 2);
        let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
        buffer.channel_mut(0)[0] = 1.0;
        buffer.channel_mut(1)[0] = 1.0;
        reverb.process(&mut buffer);
        for _ in 0..10 {
            buffer.clear();
            reverb.process(&mut buffer);
        }
        assert_ne!(buffer.channel(0), buffer.channel(1));
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input: Vec<f32> = (0..2_000).map(|i| (i as f32 * 0.09).sin() * 0.5).collect();
        let reference = run_mono(&mut make_reverb(ROOM, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_reverb(ROOM, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut reverb = make_reverb(ReverbSettings { mix: 0.0, ..ROOM }, 1);
        let params = reverb.params();
        let input: Vec<f32> = (0..4_800)
            .map(|i| 0.5 * (TAU * 220.0 * i as f64 / f64::from(SAMPLE_RATE_HZ)).sin() as f32)
            .collect();
        let mut output = run_mono(&mut reverb, &input[..1_000], 100);
        params.apply(CATHEDRAL);
        output.extend(run_mono(&mut reverb, &input[1_000..], 100));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.08, "largest step was {max_step}");
    }
}
