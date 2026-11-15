//! Echo / delay effect with feedback damping and stereo ping-pong (task 4.6).
//!
//! [`Delay`] uses pre-allocated circular delay lines sized in `prepare` for the
//! maximum delay time ([`TIME_MAX_MS`]). Feedback is strictly bounded below
//! unity ([`FEEDBACK_MAX`]) and passes through a one-pole low-pass damping
//! filter so repeats warm up over time and can never grow without limit.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬──────────────────────────────────────┬─► (mix) ─► output
//!        └─► (+) ─► [delay line] ─┬─────────────┘
//!             ▲                   ▼
//!             └── × feedback ◄─ [damping LP]
//! ```
//!
//! * **Ping-pong:** when `ping_pong` is enabled **and** the stream has 2
//!   channels, the input is summed to mono into the left delay line and
//!   feedback alternates between left and right (`L -> R -> L -> R`). On mono
//!   streams (1 channel), `ping_pong` has no cross-channel effect.
//! * **Latency:** `0` frames (dry audio passes straight through).
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass) while the delay lines continue ticking safely
//!   so stale echoes never freeze in memory.

use std::f64::consts::TAU;

use fs_dsp::param::{BoolParam, FloatParam};
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Shortest delay time, in milliseconds.
pub const TIME_MIN_MS: f32 = 1.0;
/// Longest delay time, in milliseconds.
pub const TIME_MAX_MS: f32 = 2_000.0;
/// Default delay time, in milliseconds.
pub const TIME_DEFAULT_MS: f32 = 250.0;
/// Minimum feedback amount (`0.0` = single echo).
pub const FEEDBACK_MIN: f32 = 0.0;
/// Maximum feedback amount (strictly `< 1.0` so output stays bounded).
pub const FEEDBACK_MAX: f32 = 0.95;
/// Default feedback amount.
pub const FEEDBACK_DEFAULT: f32 = 0.4;
/// Lowest feedback damping low-pass cutoff, in hertz.
pub const DAMPING_MIN_HZ: f32 = 500.0;
/// Highest feedback damping low-pass cutoff, in hertz.
pub const DAMPING_MAX_HZ: f32 = 20_000.0;
/// Default feedback damping low-pass cutoff, in hertz.
pub const DAMPING_DEFAULT_HZ: f32 = 5_000.0;
/// Default dry/wet mix (`0.0` = dry, `1.0` = wet only).
pub const DEFAULT_MIX: f32 = 0.3;

/// Smoothing duration for delay time changes, in seconds.
pub const TIME_SMOOTHING_SECONDS: f32 = 0.050;
/// Smoothing duration for feedback, damping and mix changes, in seconds.
pub const PARAM_SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;
const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;
const STATE_LIMIT: f32 = 25_000.0;

/// Lock-free parameters for [`Delay`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct DelayParams {
    /// Echo delay time in milliseconds (`TIME_MIN_MS..=TIME_MAX_MS`).
    pub time_ms: FloatParam,
    /// Feedback gain (`FEEDBACK_MIN..=FEEDBACK_MAX`).
    pub feedback: FloatParam,
    /// Feedback low-pass damping cutoff in hertz (`DAMPING_MIN_HZ..=DAMPING_MAX_HZ`).
    pub damping_hz: FloatParam,
    /// Alternates echoes L/R when the stream has 2 channels.
    pub ping_pong: BoolParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl DelayParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            time_ms: FloatParam::new(TIME_DEFAULT_MS, TIME_MIN_MS, TIME_MAX_MS),
            feedback: FloatParam::new(FEEDBACK_DEFAULT, FEEDBACK_MIN, FEEDBACK_MAX),
            damping_hz: FloatParam::new(DAMPING_DEFAULT_HZ, DAMPING_MIN_HZ, DAMPING_MAX_HZ),
            ping_pong: BoolParam::new(false),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for DelayParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
struct DelayLine {
    samples: Vec<f32>,
    mask: usize,
    max_delay_frames: usize,
    write_pos: usize,
}

impl DelayLine {
    fn new(sample_rate: f32) -> Self {
        let max_delay_frames =
            ((TIME_MAX_MS * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize).max(2);
        // +2 frames gives headroom for linear interpolation at max_delay_frames.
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
    fn push(&mut self, sample: f32) {
        self.samples[self.write_pos] = flush_denormal(sample.clamp(-STATE_LIMIT, STATE_LIMIT));
        self.write_pos = (self.write_pos + 1) & self.mask;
    }
}

/// One-pole low-pass filter (`|H(z)| <= 1.0` everywhere, guaranteed passive).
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
fn damping_alpha(cutoff_hz: f32, sample_rate: f32) -> f32 {
    if cutoff_hz >= sample_rate * 0.49 {
        return 1.0;
    }
    let omega =
        TAU * f64::from(cutoff_hz.clamp(DAMPING_MIN_HZ, DAMPING_MAX_HZ)) / f64::from(sample_rate);
    (1.0 - (-omega).exp()).clamp(0.0, 1.0) as f32
}

/// Delay / echo processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Delay {
    params: DelayParams,
    sample_rate: f32,
    lines: [DelayLine; MAX_CHANNELS],
    dampers: [OnePoleLowPass; MAX_CHANNELS],
    time_ms: SmoothedValue,
    feedback: SmoothedValue,
    damping_hz: SmoothedValue,
    mix: SmoothedValue,
    applied_damping_hz: f32,
    cached_alpha: f32,
}

impl Delay {
    /// Creates a delay with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(DelayParams::new())
    }

    /// Creates a delay controlled by `params`. Allocates.
    pub fn with_params(params: DelayParams) -> Self {
        let time = params.time_ms.get();
        let feedback = params.feedback.get().clamp(FEEDBACK_MIN, FEEDBACK_MAX);
        let damping = params.damping_hz.get();
        let mix = params.mix.get();
        let alpha = damping_alpha(damping, DEFAULT_SAMPLE_RATE_HZ);

        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            lines: [
                DelayLine::new(DEFAULT_SAMPLE_RATE_HZ),
                DelayLine::new(DEFAULT_SAMPLE_RATE_HZ),
            ],
            dampers: [OnePoleLowPass::default(); MAX_CHANNELS],
            time_ms: SmoothedValue::new(time, TIME_SMOOTHING_SECONDS),
            feedback: SmoothedValue::new(feedback, PARAM_SMOOTHING_SECONDS),
            damping_hz: SmoothedValue::new(damping, PARAM_SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, PARAM_SMOOTHING_SECONDS),
            applied_damping_hz: damping,
            cached_alpha: alpha,
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> DelayParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.time_ms.set_target(self.params.time_ms.get());
        self.feedback
            .set_target(self.params.feedback.get().clamp(FEEDBACK_MIN, FEEDBACK_MAX));
        self.damping_hz.set_target(self.params.damping_hz.get());
        self.mix.set_target(self.params.mix.get());
    }

    #[inline]
    fn alpha_for(&mut self, damping_hz: f32) -> f32 {
        if (damping_hz - self.applied_damping_hz).abs() > 1e-3 {
            self.applied_damping_hz = damping_hz;
            self.cached_alpha = damping_alpha(damping_hz, self.sample_rate);
        }
        self.cached_alpha
    }
}

impl Default for Delay {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Delay {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.lines = [
            DelayLine::new(self.sample_rate),
            DelayLine::new(self.sample_rate),
        ];

        self.time_ms.prepare(self.sample_rate);
        self.feedback.prepare(self.sample_rate);
        self.damping_hz.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.time_ms.set_target(self.params.time_ms.get());
        self.feedback
            .set_target(self.params.feedback.get().clamp(FEEDBACK_MIN, FEEDBACK_MAX));
        let damping = self.params.damping_hz.get();
        self.damping_hz.set_target(damping);
        self.mix.set_target(self.params.mix.get());

        self.time_ms.snap_to_target();
        self.feedback.snap_to_target();
        self.damping_hz.snap_to_target();
        self.mix.snap_to_target();

        self.applied_damping_hz = damping;
        self.cached_alpha = damping_alpha(damping, self.sample_rate);
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        let ping_pong = self.params.ping_pong.get();
        let frames_per_ms = self.sample_rate / MILLISECONDS_PER_SECOND;
        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();
        let stereo_ping_pong = ping_pong && has_right;

        for frame in 0..frames {
            let delay_frames = self.time_ms.next() * frames_per_ms;
            let feedback = self.feedback.next().clamp(FEEDBACK_MIN, FEEDBACK_MAX);
            let damping_hz = self.damping_hz.next();
            let alpha = self.alpha_for(damping_hz);
            let mix = self.mix.next();

            let dry_left = sanitize_sample(left[frame]);
            let delayed_left = self.lines[0].read_interpolated(delay_frames);

            if has_right {
                let dry_right = sanitize_sample(right[frame]);
                let delayed_right = self.lines[1].read_interpolated(delay_frames);

                if stereo_ping_pong {
                    let mono_in = 0.5 * (dry_left + dry_right);
                    let fb_left = self.dampers[0].process(delayed_right, alpha) * feedback;
                    let fb_right = self.dampers[1].process(delayed_left, alpha) * feedback;
                    self.lines[0].push(mono_in + fb_left);
                    self.lines[1].push(fb_right);
                } else {
                    let fb_left = self.dampers[0].process(delayed_left, alpha) * feedback;
                    let fb_right = self.dampers[1].process(delayed_right, alpha) * feedback;
                    self.lines[0].push(dry_left + fb_left);
                    self.lines[1].push(dry_right + fb_right);
                }

                if mix > 0.0 {
                    left[frame] = if mix >= 1.0 {
                        delayed_left
                    } else {
                        dry_left * (1.0 - mix) + delayed_left * mix
                    };
                    right[frame] = if mix >= 1.0 {
                        delayed_right
                    } else {
                        dry_right * (1.0 - mix) + delayed_right * mix
                    };
                }
            } else {
                let fb_left = self.dampers[0].process(delayed_left, alpha) * feedback;
                self.lines[0].push(dry_left + fb_left);

                if mix > 0.0 {
                    left[frame] = if mix >= 1.0 {
                        delayed_left
                    } else {
                        dry_left * (1.0 - mix) + delayed_left * mix
                    };
                }
            }
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.reset();
        }
        for damper in &mut self.dampers {
            damper.reset();
        }
        self.time_ms.snap_to_target();
        self.feedback.snap_to_target();
        self.damping_hz.snap_to_target();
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

    fn make_delay(
        time_ms: f32,
        feedback: f32,
        damping_hz: f32,
        ping_pong: bool,
        mix: f32,
        channels: usize,
    ) -> Delay {
        let params = DelayParams::new();
        params.time_ms.set(time_ms);
        params.feedback.set(feedback);
        params.damping_hz.set(damping_hz);
        params.ping_pong.set(ping_pong);
        params.mix.set(mix);
        let mut delay = Delay::with_params(params);
        delay.prepare(&ProcessSpec { channels, ..SPEC });
        delay
    }

    fn run_mono(processor: &mut Delay, input: &[f32], block_size: usize) -> Vec<f32> {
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

    fn run_stereo(
        processor: &mut Delay,
        left: &[f32],
        right: &[f32],
        block_size: usize,
    ) -> (Vec<f32>, Vec<f32>) {
        let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
        let mut out_l = Vec::with_capacity(left.len());
        let mut out_r = Vec::with_capacity(right.len());
        for (cl, cr) in left.chunks(block_size).zip(right.chunks(block_size)) {
            buffer.set_frames(cl.len());
            buffer.channel_mut(0).copy_from_slice(cl);
            buffer.channel_mut(1).copy_from_slice(cr);
            processor.process(&mut buffer);
            out_l.extend_from_slice(buffer.channel(0));
            out_r.extend_from_slice(buffer.channel(1));
        }
        (out_l, out_r)
    }

    #[test]
    fn mix_zero_is_bit_exact_bypass() {
        let mut delay = make_delay(100.0, 0.8, 5_000.0, false, 0.0, 1);
        assert_eq!(delay.latency_frames(), 0);
        let mut input: Vec<f32> = (0..1_000).map(|i| (i as f32 * 0.05).sin()).collect();
        input[0] = -0.0;
        let output = run_mono(&mut delay, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn echoes_arrive_at_exact_set_time() {
        // 100 ms at 48 kHz = 4800 frames; high damping cutoff so impulse stays sharp.
        let mut delay = make_delay(100.0, 0.5, DAMPING_MAX_HZ, false, 1.0, 1);
        let mut input = vec![0.0_f32; 16_000];
        input[0] = 1.0;
        let output = run_mono(&mut delay, &input, 480);

        assert!(
            (output[4_800] - 1.0).abs() < 1e-5,
            "echo 1 was {}",
            output[4_800]
        );
        assert!(
            (output[9_600] - 0.5).abs() < 0.05,
            "echo 2 was {}",
            output[9_600]
        );
        assert!(
            (output[14_400] - 0.25).abs() < 0.05,
            "echo 3 was {}",
            output[14_400]
        );
    }

    #[test]
    fn damping_attenuates_high_frequencies_in_repeats() {
        let mut dark = make_delay(50.0, 0.8, 800.0, false, 1.0, 1);
        let mut bright = make_delay(50.0, 0.8, DAMPING_MAX_HZ, false, 1.0, 1);

        // Alternating +1/-1 (Nyquist) burst of 480 frames, then silence through multiple echoes.
        let mut input = vec![0.0_f32; 12_000];
        for (i, sample) in input.iter_mut().take(480).enumerate() {
            *sample = if i % 2 == 0 { 0.5 } else { -0.5 };
        }

        let dark_out = run_mono(&mut dark, &input, 480);
        let bright_out = run_mono(&mut bright, &input, 480);

        let energy = |s: &[f32]| s.iter().map(|&x| x * x).sum::<f32>();
        assert!(
            energy(&dark_out[4_800..]) < energy(&bright_out[4_800..]) * 0.2,
            "damping did not sufficiently attenuate Nyquist repeats"
        );
    }

    #[test]
    fn ping_pong_alternates_channels_only_in_stereo() {
        // Stereo ping-pong: impulse on both channels bounces L -> R -> L.
        let mut stereo = make_delay(50.0, 0.5, DAMPING_MAX_HZ, true, 1.0, 2);
        let mut input = vec![0.0_f32; 8_000];
        input[0] = 1.0;
        let (out_l, out_r) = run_stereo(&mut stereo, &input, &input, 480);

        assert!(out_l[2_400].abs() > 0.9);
        assert!(out_r[2_400].abs() < 1e-6);
        assert!(out_l[4_800].abs() < 1e-6);
        assert!(out_r[4_800].abs() > 0.4);
        assert!(out_l[7_200].abs() > 0.2);
        assert!(out_r[7_200].abs() < 1e-6);

        // Mono with ping_pong = true still works as standard mono delay.
        let mut mono = make_delay(50.0, 0.5, DAMPING_MAX_HZ, true, 1.0, 1);
        let mono_out = run_mono(&mut mono, &input, 480);
        assert!(mono_out[2_400].abs() > 0.9);
        assert!(mono_out[4_800].abs() > 0.4);
    }

    #[test]
    fn silence_in_gives_silence_out_after_tail() {
        let mut delay = make_delay(20.0, 0.5, 4_000.0, false, 1.0, 1);
        let mut burst = vec![0.0_f32; 480];
        burst[0] = 1.0;
        run_mono(&mut delay, &burst, 480);

        // Wait ~2 seconds for feedback 0.5 every 20 ms (~100 bounces -> 2^-100) to hit denormal floor.
        let silence = vec![0.0_f32; 96_000];
        let output = run_mono(&mut delay, &silence, 480);
        assert!(output.iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(output[output.len() - 480..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_max_feedback_stay_finite_and_bounded() {
        let mut delay = make_delay(10.0, 1.5, DAMPING_MAX_HZ, false, 1.0, 1);
        assert_eq!(delay.params().feedback.get(), FEEDBACK_MAX);
        let input = vec![1.0_f32; 24_000];
        let output = run_mono(&mut delay, &input, 480);
        let theoretical_bound = 1.0 / (1.0 - FEEDBACK_MAX) + 1e-3;
        assert!(
            output
                .iter()
                .all(|&s| s.is_finite() && s.abs() <= theoretical_bound),
            "output exceeded bound"
        );

        let extreme = vec![f32::NAN, f32::INFINITY, -f32::INFINITY, 1.0e20];
        let extreme_out = run_mono(&mut delay, &extreme, 4);
        assert!(
            extreme_out
                .iter()
                .all(|s| s.is_finite() && s.abs() <= STATE_LIMIT)
        );
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input: Vec<f32> = (0..2_000).map(|i| (i as f32 * 0.11).sin() * 0.5).collect();
        let reference = run_mono(
            &mut make_delay(40.0, 0.6, 4_000.0, false, 0.5, 1),
            &input,
            480,
        );
        for block in [1, 7, 64, 333] {
            let output = run_mono(
                &mut make_delay(40.0, 0.6, 4_000.0, false, 0.5, 1),
                &input,
                block,
            );
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut delay = make_delay(50.0, 0.4, 5_000.0, false, 0.0, 1);
        let params = delay.params();
        let input: Vec<f32> = (0..4_800)
            .map(|i| 0.5 * (TAU * 220.0 * i as f64 / f64::from(SAMPLE_RATE_HZ)).sin() as f32)
            .collect();
        let mut output = run_mono(&mut delay, &input[..1_000], 100);
        params.mix.set(0.7);
        params.time_ms.set(120.0);
        params.feedback.set(0.75);
        output.extend(run_mono(&mut delay, &input[1_000..], 100));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.08, "largest step was {max_step}");
    }
}
