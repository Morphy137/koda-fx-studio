//! Ethereal octave-up shimmer reverb (`ShimmerReverb`).
//!
//! [`ShimmerReverb`] combines a diffused 8-line Hadamard Feedback Delay Network
//! (FDN) with an in-loop dual-grain Hann-windowed `+12` semitone (`2x` speed)
//! pitch shifter, per-line low-pass tone damping (`tone_hz`) and gentle DC /
//! low-mud high-pass filtering.
//!
//! As reverberant energy recirculates through the feedback loop, a controllable
//! fraction (`shimmer`) is shifted up by one octave and diffused back into the
//! tank so the tail blooms upward into a lush, angelic halo while remaining
//! strictly passive and bounded.
//!
//! * **Latency:** `0` frames on the dry path.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).

use std::f64::consts::TAU;

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Minimum octave-up shimmer amount (`0.0` = lush unshifted hall reverb).
pub const SHIMMER_MIN: f32 = 0.0;
/// Maximum octave-up shimmer amount (`1.0` = full celestial octave bloom).
pub const SHIMMER_MAX: f32 = 1.0;
/// Default octave-up shimmer amount.
pub const SHIMMER_DEFAULT: f32 = 0.6;
/// Shortest RT60 decay time, in seconds.
pub const DECAY_MIN_S: f32 = 0.8;
/// Longest RT60 decay time, in seconds.
pub const DECAY_MAX_S: f32 = 8.0;
/// Default RT60 decay time, in seconds.
pub const DECAY_DEFAULT_S: f32 = 3.5;
/// Lowest feedback damping tone cutoff, in hertz.
pub const TONE_MIN_HZ: f32 = 1_500.0;
/// Highest feedback damping tone cutoff, in hertz.
pub const TONE_MAX_HZ: f32 = 10_000.0;
/// Default feedback damping tone cutoff, in hertz.
pub const TONE_DEFAULT_HZ: f32 = 5_500.0;
/// Default dry/wet mix (`0.0` = dry, `1.0` = wet only).
pub const DEFAULT_MIX: f32 = 0.45;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.025;

const FDN_LINES: usize = 8;
const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const REFERENCE_SAMPLE_RATE_HZ: f32 = 48_000.0;

/// Mutually prime FDN delay line lengths at 48 kHz (~27.7 ms to ~69.5 ms).
const BASE_DELAYS_48K: [usize; FDN_LINES] =
    [1_327, 1_559, 1_801, 2_089, 2_381, 2_687, 2_999, 3_331];
/// Input all-pass diffuser lengths at 48 kHz (~2.9 ms and ~5.8 ms).
const DIFFUSER_DELAYS_48K: [usize; 2] = [139, 277];
const DIFFUSER_GAIN: f32 = 0.52;

/// Dual-grain pitch shifter window duration in seconds (~58 ms gives smooth vocal formants).
const GRAIN_WINDOW_SECONDS: f32 = 0.058;
/// High-pass cutoff inside the feedback loop to prevent low-frequency buildup.
const FEEDBACK_HP_HZ: f32 = 125.0;
/// Strict upper bound on per-line feedback gain.
const MAX_FEEDBACK_GAIN: f64 = 0.985;
const INPUT_INJECT_GAIN: f32 = 0.5 * std::f32::consts::FRAC_1_SQRT_2 * 0.5; // 0.5 / sqrt(8)
const OUTPUT_TAP_GAIN: f32 = std::f32::consts::FRAC_1_SQRT_2 * 0.5; // 1 / sqrt(8)

const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;
const STATE_LIMIT: f32 = 25_000.0;

/// Lock-free parameters for [`ShimmerReverb`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct ShimmerReverbParams {
    /// Octave-up feedback pitch-shift blend (`SHIMMER_MIN..=SHIMMER_MAX`).
    pub shimmer: FloatParam,
    /// Reverberation RT60 decay time in seconds (`DECAY_MIN_S..=DECAY_MAX_S`).
    pub decay_s: FloatParam,
    /// High-frequency damping cutoff in hertz (`TONE_MIN_HZ..=TONE_MAX_HZ`).
    pub tone_hz: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl ShimmerReverbParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            shimmer: FloatParam::new(SHIMMER_DEFAULT, SHIMMER_MIN, SHIMMER_MAX),
            decay_s: FloatParam::new(DECAY_DEFAULT_S, DECAY_MIN_S, DECAY_MAX_S),
            tone_hz: FloatParam::new(TONE_DEFAULT_HZ, TONE_MIN_HZ, TONE_MAX_HZ),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for ShimmerReverbParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
struct FixedDelay {
    samples: Vec<f32>,
    mask: usize,
    delay_frames: usize,
    write_pos: usize,
}

impl FixedDelay {
    fn new(delay_frames: usize) -> Self {
        let delay_frames = delay_frames.max(2);
        let capacity = (delay_frames + 2).next_power_of_two();
        Self {
            samples: vec![0.0; capacity],
            mask: capacity - 1,
            delay_frames,
            write_pos: 0,
        }
    }

    fn reset(&mut self) {
        self.samples.fill(0.0);
        self.write_pos = 0;
    }

    #[inline]
    fn read(&self) -> f32 {
        let idx = self.write_pos.wrapping_sub(self.delay_frames) & self.mask;
        self.samples[idx]
    }

    #[inline]
    fn push(&mut self, sample: f32) {
        self.samples[self.write_pos] = flush_denormal(sample.clamp(-STATE_LIMIT, STATE_LIMIT));
        self.write_pos = (self.write_pos + 1) & self.mask;
    }
}

#[derive(Debug, Clone)]
struct AllPassDiffuser {
    delay: FixedDelay,
}

impl AllPassDiffuser {
    fn new(delay_48k: usize, sample_rate: f32) -> Self {
        let frames =
            ((delay_48k as f32 * sample_rate / REFERENCE_SAMPLE_RATE_HZ).round() as usize).max(2);
        Self {
            delay: FixedDelay::new(frames),
        }
    }

    fn reset(&mut self) {
        self.delay.reset();
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let delayed = self.delay.read();
        let v = input + DIFFUSER_GAIN * delayed;
        self.delay.push(v);
        delayed - DIFFUSER_GAIN * v
    }
}

/// Zero-alloc dual-grain Hann-windowed `+12` semitone (`2x` speed) octave-up pitch shifter.
///
/// For a `+12` semitone shift (`ratio = 2.0`), the read pointer advances one frame
/// faster than the write pointer per sample, so the delay `d(p) = (1 - p) * L`
/// sweeps linearly from `L` down to `0` as grain phase `p` advances from `0` to `1`
/// at rate `1 / L` per sample. Two grains offset by `0.5` weighted by complementary
/// Hann windows `0.5 * (1 - cos(2*pi*p))` sum to constant unity window gain (`w_0 + w_1 == 1.0`).
#[derive(Debug, Clone)]
struct DualGrainOctaveShifter {
    buffer: Vec<f32>,
    mask: usize,
    grain_len: f32,
    phase_step: f64,
    phase: f64,
    write_pos: usize,
}

impl DualGrainOctaveShifter {
    fn new(sample_rate: f32) -> Self {
        let grain_frames = ((GRAIN_WINDOW_SECONDS * sample_rate).round() as usize).max(64);
        let capacity = (grain_frames * 2 + 8).next_power_of_two();
        Self {
            buffer: vec![0.0; capacity],
            mask: capacity - 1,
            grain_len: grain_frames as f32,
            phase_step: 1.0 / (grain_frames as f64),
            phase: 0.0,
            write_pos: 0,
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.phase = 0.0;
        self.write_pos = 0;
    }

    #[inline]
    fn read_fractional(&self, delay_frames: f32) -> f32 {
        let clamped = delay_frames.clamp(0.0, self.grain_len);
        let int_delay = clamped.floor() as usize;
        let frac = clamped - int_delay as f32;
        let latest = self.write_pos.wrapping_sub(1);
        let idx0 = latest.wrapping_sub(int_delay) & self.mask;
        let idx1 = latest.wrapping_sub(int_delay + 1) & self.mask;
        let s0 = self.buffer[idx0];
        let s1 = self.buffer[idx1];
        s0 + frac * (s1 - s0)
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        self.buffer[self.write_pos] = flush_denormal(input.clamp(-STATE_LIMIT, STATE_LIMIT));
        self.write_pos = (self.write_pos + 1) & self.mask;

        let p0 = self.phase as f32;
        let mut p1 = p0 + 0.5;
        if p1 >= 1.0 {
            p1 -= 1.0;
        }

        self.phase += self.phase_step;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }

        let d0 = (1.0 - p0) * self.grain_len;
        let d1 = (1.0 - p1) * self.grain_len;

        let w0 = 0.5 * (1.0 - (p0 * std::f32::consts::TAU).cos());
        let w1 = 1.0 - w0; // For p1 = p0 + 0.5, Hann window is exact complement 1 - w0.

        let g0 = self.read_fractional(d0);
        let g1 = self.read_fractional(d1);
        flush_denormal(g0 * w0 + g1 * w1)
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

#[derive(Debug, Clone, Copy, Default)]
struct OnePoleHighPass {
    lp_state: f32,
}

impl OnePoleHighPass {
    fn reset(&mut self) {
        self.lp_state = 0.0;
    }

    #[inline]
    fn process(&mut self, input: f32, alpha: f32) -> f32 {
        self.lp_state = flush_denormal(self.lp_state + alpha * (input - self.lp_state));
        flush_denormal(input - self.lp_state)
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

/// Soft saturation limiter inside the feedback loop so extreme inputs cannot accumulate.
#[inline]
fn soft_bound(sample: f32) -> f32 {
    const THRESHOLD: f32 = 2.0;
    if sample.abs() <= THRESHOLD {
        sample
    } else {
        THRESHOLD * (sample / THRESHOLD).tanh()
    }
}

/// Ethereal octave-up shimmer reverb implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct ShimmerReverb {
    params: ShimmerReverbParams,
    sample_rate: f32,
    diffusers: [[AllPassDiffuser; 2]; MAX_CHANNELS],
    fdn_lines: [FixedDelay; FDN_LINES],
    fdn_dampers: [OnePoleLowPass; FDN_LINES],
    fdn_high_pass: [OnePoleHighPass; FDN_LINES],
    shifters: [DualGrainOctaveShifter; MAX_CHANNELS],
    shifter_dampers: [OnePoleLowPass; MAX_CHANNELS],
    hp_alpha: f32,
    shimmer: SmoothedValue,
    decay_s: SmoothedValue,
    tone_hz: SmoothedValue,
    mix: SmoothedValue,
    applied_tone_hz: f32,
    cached_tone_alpha: f32,
    applied_decay_s: f32,
    cached_gains: [f32; FDN_LINES],
}

impl ShimmerReverb {
    /// Creates a shimmer reverb with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(ShimmerReverbParams::new())
    }

    /// Creates a shimmer reverb controlled by `params`. Allocates.
    pub fn with_params(params: ShimmerReverbParams) -> Self {
        let shimmer = params.shimmer.get();
        let decay = params.decay_s.get();
        let tone = params.tone_hz.get();
        let mix = params.mix.get();

        let mut rev = Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            diffusers: Self::alloc_diffusers(DEFAULT_SAMPLE_RATE_HZ),
            fdn_lines: Self::alloc_fdn_lines(DEFAULT_SAMPLE_RATE_HZ),
            fdn_dampers: [OnePoleLowPass::default(); FDN_LINES],
            fdn_high_pass: [OnePoleHighPass::default(); FDN_LINES],
            shifters: [
                DualGrainOctaveShifter::new(DEFAULT_SAMPLE_RATE_HZ),
                DualGrainOctaveShifter::new(DEFAULT_SAMPLE_RATE_HZ),
            ],
            shifter_dampers: [OnePoleLowPass::default(); MAX_CHANNELS],
            hp_alpha: cutoff_to_alpha(FEEDBACK_HP_HZ, DEFAULT_SAMPLE_RATE_HZ),
            shimmer: SmoothedValue::new(shimmer, SMOOTHING_SECONDS),
            decay_s: SmoothedValue::new(decay, SMOOTHING_SECONDS),
            tone_hz: SmoothedValue::new(tone, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, SMOOTHING_SECONDS),
            applied_tone_hz: -1.0,
            cached_tone_alpha: 1.0,
            applied_decay_s: -1.0,
            cached_gains: [0.0; FDN_LINES],
        };
        rev.update_tone_cache(tone);
        rev.update_decay_cache(decay);
        rev
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> ShimmerReverbParams {
        self.params.clone()
    }

    fn alloc_diffusers(sample_rate: f32) -> [[AllPassDiffuser; 2]; MAX_CHANNELS] {
        std::array::from_fn(|_| {
            [
                AllPassDiffuser::new(DIFFUSER_DELAYS_48K[0], sample_rate),
                AllPassDiffuser::new(DIFFUSER_DELAYS_48K[1], sample_rate),
            ]
        })
    }

    fn alloc_fdn_lines(sample_rate: f32) -> [FixedDelay; FDN_LINES] {
        let sr_ratio = sample_rate / REFERENCE_SAMPLE_RATE_HZ;
        std::array::from_fn(|i| {
            let frames = ((BASE_DELAYS_48K[i] as f32 * sr_ratio).round() as usize).max(2);
            FixedDelay::new(frames)
        })
    }

    #[inline]
    fn update_tone_cache(&mut self, tone_hz: f32) -> f32 {
        if (tone_hz - self.applied_tone_hz).abs() > 1.0 {
            self.applied_tone_hz = tone_hz;
            self.cached_tone_alpha =
                cutoff_to_alpha(tone_hz.clamp(TONE_MIN_HZ, TONE_MAX_HZ), self.sample_rate);
        }
        self.cached_tone_alpha
    }

    #[inline]
    fn update_decay_cache(&mut self, decay_s: f32) {
        if (decay_s - self.applied_decay_s).abs() <= 1e-4 {
            return;
        }
        self.applied_decay_s = decay_s;
        let decay = f64::from(decay_s.clamp(DECAY_MIN_S, DECAY_MAX_S));
        let sr = f64::from(self.sample_rate);

        for (i, line) in self.fdn_lines.iter().enumerate() {
            let delay_frames = line.delay_frames as f64;
            let exponent = -3.0 * delay_frames / (decay * sr);
            self.cached_gains[i] = 10.0_f64.powf(exponent).clamp(0.0, MAX_FEEDBACK_GAIN) as f32;
        }
    }

    fn follow_parameters(&mut self) {
        self.shimmer.set_target(self.params.shimmer.get());
        self.decay_s.set_target(self.params.decay_s.get());
        self.tone_hz.set_target(self.params.tone_hz.get());
        self.mix.set_target(self.params.mix.get());
    }
}

impl Default for ShimmerReverb {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for ShimmerReverb {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.diffusers = Self::alloc_diffusers(self.sample_rate);
        self.fdn_lines = Self::alloc_fdn_lines(self.sample_rate);
        self.shifters = [
            DualGrainOctaveShifter::new(self.sample_rate),
            DualGrainOctaveShifter::new(self.sample_rate),
        ];
        self.hp_alpha = cutoff_to_alpha(FEEDBACK_HP_HZ, self.sample_rate);

        self.shimmer.prepare(self.sample_rate);
        self.decay_s.prepare(self.sample_rate);
        self.tone_hz.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        let shimmer = self.params.shimmer.get();
        let decay = self.params.decay_s.get();
        let tone = self.params.tone_hz.get();
        self.shimmer.set_target(shimmer);
        self.decay_s.set_target(decay);
        self.tone_hz.set_target(tone);
        self.mix.set_target(self.params.mix.get());

        self.shimmer.snap_to_target();
        self.decay_s.snap_to_target();
        self.tone_hz.snap_to_target();
        self.mix.snap_to_target();

        self.applied_tone_hz = -1.0;
        self.applied_decay_s = -1.0;
        self.update_tone_cache(tone);
        self.update_decay_cache(decay);
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.shimmer.skip(frames);
            self.decay_s.skip(frames);
            self.tone_hz.skip(frames);
            return;
        }

        let hp_alpha = self.hp_alpha;
        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let shimmer = self.shimmer.next().clamp(SHIMMER_MIN, SHIMMER_MAX);
            let decay = self.decay_s.next();
            let tone_hz = self.tone_hz.next();
            let mix = self.mix.next();

            let tone_alpha = self.update_tone_cache(tone_hz);
            self.update_decay_cache(decay);

            let dry_left = sanitize_sample(left[frame]);
            let diff0_left = self.diffusers[0][0].process(dry_left);
            let diff_left = self.diffusers[0][1].process(diff0_left);

            let (dry_right, diff_right) = if has_right {
                let dr = sanitize_sample(right[frame]);
                let d0 = self.diffusers[1][0].process(dr);
                (dr, self.diffusers[1][1].process(d0))
            } else {
                (dry_left, diff_left)
            };

            let mut line_outputs = [0.0_f32; FDN_LINES];
            for (i, out) in line_outputs.iter_mut().enumerate() {
                *out = self.fdn_lines[i].read();
            }

            // Orthogonal left/right tank taps.
            let wet_left = (line_outputs[0] - line_outputs[1] + line_outputs[2] - line_outputs[3]
                + line_outputs[4]
                - line_outputs[5]
                + line_outputs[6]
                - line_outputs[7])
                * OUTPUT_TAP_GAIN;
            let wet_right = (line_outputs[0] + line_outputs[1] - line_outputs[2] - line_outputs[3]
                + line_outputs[4]
                + line_outputs[5]
                - line_outputs[6]
                - line_outputs[7])
                * OUTPUT_TAP_GAIN;

            // Dual-grain +12 semitone pitch shifter on the stereo tank taps, low-pass damped
            // by `tone_alpha` so consecutive octave shifts stay silky rather than piercing.
            let shifted_l =
                self.shifter_dampers[0].process(self.shifters[0].process(wet_left), tone_alpha);
            let shifted_r =
                self.shifter_dampers[1].process(self.shifters[1].process(wet_right), tone_alpha);

            let mut mixed = line_outputs;
            hadamard8(&mut mixed);

            let inject_left = diff_left * INPUT_INJECT_GAIN;
            let inject_right = diff_right * INPUT_INJECT_GAIN;
            // Convex combination of unshifted Hadamard line and octave-up shifted signal:
            // keeps loop gain strictly bounded by `cached_gains[i] < 1.0`.
            let shimmer_blend = shimmer * 0.55;
            let direct_blend = 1.0 - shimmer * 0.35;

            for (i, &mixed_sample) in mixed.iter().enumerate() {
                let shifted = if i % 2 == 0 { shifted_l } else { shifted_r };
                let combined =
                    mixed_sample * direct_blend + shifted * shimmer_blend * OUTPUT_TAP_GAIN;
                let damped = self.fdn_dampers[i].process(combined, tone_alpha);
                let cleaned = self.fdn_high_pass[i].process(damped, hp_alpha);
                let inject = if i % 2 == 0 {
                    inject_left
                } else {
                    inject_right
                };
                let next_state = soft_bound(inject + cleaned * self.cached_gains[i]);
                self.fdn_lines[i].push(next_state);
            }

            if mix > 0.0 {
                let out_wet_l = wet_left + shifted_l * (shimmer * 0.45);
                left[frame] = if mix >= 1.0 {
                    out_wet_l
                } else {
                    dry_left * (1.0 - mix) + out_wet_l * mix
                };

                if has_right {
                    let out_wet_r = wet_right + shifted_r * (shimmer * 0.45);
                    right[frame] = if mix >= 1.0 {
                        out_wet_r
                    } else {
                        dry_right * (1.0 - mix) + out_wet_r * mix
                    };
                }
            }
        }
    }

    fn reset(&mut self) {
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
        for hp in &mut self.fdn_high_pass {
            hp.reset();
        }
        for shifter in &mut self.shifters {
            shifter.reset();
        }
        for damper in &mut self.shifter_dampers {
            damper.reset();
        }
        self.shimmer.snap_to_target();
        self.decay_s.snap_to_target();
        self.tone_hz.snap_to_target();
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

    fn make_shimmer(
        shimmer: f32,
        decay_s: f32,
        tone_hz: f32,
        mix: f32,
        channels: usize,
    ) -> ShimmerReverb {
        let params = ShimmerReverbParams::new();
        params.shimmer.set(shimmer);
        params.decay_s.set(decay_s);
        params.tone_hz.set(tone_hz);
        params.mix.set(mix);
        let mut processor = ShimmerReverb::with_params(params);
        processor.prepare(&ProcessSpec { channels, ..SPEC });
        processor
    }

    fn run_mono(processor: &mut ShimmerReverb, input: &[f32], block_size: usize) -> Vec<f32> {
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

    fn goertzel_magnitude(signal: &[f32], target_freq_hz: f32) -> f32 {
        let mut real = 0.0_f64;
        let mut imag = 0.0_f64;
        for (i, &s) in signal.iter().enumerate() {
            let phase = TAU * f64::from(target_freq_hz) * i as f64 / f64::from(SAMPLE_RATE_HZ);
            real += f64::from(s) * phase.cos();
            imag += f64::from(s) * phase.sin();
        }
        (2.0 * real.hypot(imag) / signal.len() as f64) as f32
    }

    #[test]
    fn mix_zero_is_bit_exact_bypass() {
        let mut processor = make_shimmer(1.0, 5.0, 6_000.0, 0.0, 1);
        assert_eq!(processor.latency_frames(), 0);
        let mut input = sine(440.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut processor, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn shimmer_generates_octave_up_energy_in_reverb_tail() {
        // Feed a pure 300 Hz burst for 0.25 s, then measure 600 Hz (octave up) in the tail.
        let mut input = sine(300.0, 0.7, 12_000);
        input.resize(36_000, 0.0);

        let mut plain_rev = make_shimmer(0.0, 3.5, 8_000.0, 1.0, 1);
        let mut shimmer_rev = make_shimmer(1.0, 3.5, 8_000.0, 1.0, 1);

        let plain_out = run_mono(&mut plain_rev, &input, 480);
        let shimmer_out = run_mono(&mut shimmer_rev, &input, 480);

        let plain_octave = goertzel_magnitude(&plain_out[14_000..32_000], 600.0);
        let shimmer_octave = goertzel_magnitude(&shimmer_out[14_000..32_000], 600.0);
        assert!(
            shimmer_octave > plain_octave * 4.0 && shimmer_octave > 1.0e-3,
            "expected strong 600 Hz octave-up bloom with shimmer=1.0: plain={plain_octave}, shimmer={shimmer_octave}"
        );
    }

    #[test]
    fn longer_decay_s_sustains_tail_longer() {
        let mut input = vec![0.0_f32; 48_000];
        input[0] = 1.0;

        let mut short_rev = make_shimmer(0.5, DECAY_MIN_S, 6_000.0, 1.0, 1);
        let mut long_rev = make_shimmer(0.5, DECAY_MAX_S, 6_000.0, 1.0, 1);

        let short_out = run_mono(&mut short_rev, &input, 480);
        let long_out = run_mono(&mut long_rev, &input, 480);

        let energy = |s: &[f32]| s.iter().map(|&x| f64::from(x) * f64::from(x)).sum::<f64>();
        let late_short = energy(&short_out[30_000..]);
        let late_long = energy(&long_out[30_000..]);
        assert!(
            late_long > late_short * 20.0,
            "expected longer decay_s to have much more late tail energy: short={late_short}, long={late_long}"
        );
    }

    #[test]
    fn silence_in_gives_silence_out_and_tail_decays_cleanly() {
        let mut processor = make_shimmer(0.8, 0.8, 4_000.0, 1.0, 1);
        let silence = vec![0.0; 2_400];
        let out = run_mono(&mut processor, &silence, 240);
        assert!(out.iter().all(|&s| s == 0.0));

        let mut impulse = vec![0.0_f32; 480];
        impulse[0] = 0.8;
        run_mono(&mut processor, &impulse, 480);
        let tail = run_mono(&mut processor, &vec![0.0; 48_000], 480);
        assert!(tail.iter().all(|s| *s == 0.0 || s.is_normal()));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut processor = make_shimmer(SHIMMER_MAX, DECAY_MAX_S, TONE_MAX_HZ, 1.0, 2);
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
        .take(2_400)
        .collect();
        let mut buffer = AudioBuffer::new(2, 2_400);
        buffer.channel_mut(0).copy_from_slice(&input);
        buffer.channel_mut(1).copy_from_slice(&input);
        processor.process(&mut buffer);
        assert!(
            buffer
                .channel(0)
                .iter()
                .all(|s| s.is_finite() && s.abs() < 10.0)
        );
        assert!(
            buffer
                .channel(1)
                .iter()
                .all(|s| s.is_finite() && s.abs() < 10.0)
        );
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(350.0, 0.5, 2_000);
        let reference = run_mono(&mut make_shimmer(0.6, 3.0, 5_000.0, 0.5, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_shimmer(0.6, 3.0, 5_000.0, 0.5, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut processor = make_shimmer(0.1, 1.5, 3_000.0, 0.0, 1);
        let params = processor.params();
        let input = sine(260.0, 0.5, 4_800);
        let mut output = run_mono(&mut processor, &input[..1_200], 120);
        params.mix.set(0.75);
        params.shimmer.set(0.95);
        params.decay_s.set(6.0);
        params.tone_hz.set(8_500.0);
        output.extend(run_mono(&mut processor, &input[1_200..], 120));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.15, "largest step was {max_step}");
    }
}
