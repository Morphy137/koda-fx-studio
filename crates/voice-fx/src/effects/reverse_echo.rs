//! Backwards / time-reversed echo effect (`ReverseEcho`).
//!
//! [`ReverseEcho`] records incoming audio plus damped feedback into a circular
//! buffer preallocated in `prepare` (sized for up to [`TIME_MAX_MS`] at the
//! host sample rate) and plays back two overlapping `time_ms`-long grains in
//! **reverse** (`read_pos` walks backwards at `-1x` relative to real time, i.e.
//! delay behind `write_pos` grows at `+2` frames per sample from `1` up to
//! `2 * L`), crossfaded with complementary Hann windows offset by `0.5` so every
//! backwards echo repeat is smooth and click-free.
//!
//! * **Latency:** `0` frames on the dry path.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).

use std::f64::consts::TAU;

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Shortest reverse grain duration, in milliseconds.
pub const TIME_MIN_MS: f32 = 120.0;
/// Longest reverse grain duration, in milliseconds.
pub const TIME_MAX_MS: f32 = 800.0;
/// Default reverse grain duration, in milliseconds.
pub const TIME_DEFAULT_MS: f32 = 320.0;
/// Minimum feedback amount (`0.0` = single reversed echo).
pub const FEEDBACK_MIN: f32 = 0.0;
/// Maximum feedback amount (strictly bounded below unity).
pub const FEEDBACK_MAX: f32 = 0.75;
/// Default feedback amount.
pub const FEEDBACK_DEFAULT: f32 = 0.35;
/// Default dry/wet mix (`0.0` = dry, `1.0` = wet only).
pub const DEFAULT_MIX: f32 = 0.55;

/// Smoothing duration for grain time changes, in seconds.
pub const TIME_SMOOTHING_SECONDS: f32 = 0.045;
/// Smoothing duration for feedback and mix changes, in seconds.
pub const PARAM_SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;
/// Feedback low-pass damping cutoff so repeated backwards tails warm up gracefully.
const FEEDBACK_DAMPING_HZ: f32 = 4_800.0;

const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;
const STATE_LIMIT: f32 = 25_000.0;

/// Lock-free parameters for [`ReverseEcho`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct ReverseEchoParams {
    /// Reverse grain duration in milliseconds (`TIME_MIN_MS..=TIME_MAX_MS`).
    pub time_ms: FloatParam,
    /// Feedback amount (`FEEDBACK_MIN..=FEEDBACK_MAX`).
    pub feedback: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl ReverseEchoParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            time_ms: FloatParam::new(TIME_DEFAULT_MS, TIME_MIN_MS, TIME_MAX_MS),
            feedback: FloatParam::new(FEEDBACK_DEFAULT, FEEDBACK_MIN, FEEDBACK_MAX),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for ReverseEchoParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
struct ReverseGrainBuffer {
    samples: Vec<f32>,
    mask: usize,
    max_delay_frames: usize,
    write_pos: usize,
    damper_state: f32,
}

impl ReverseGrainBuffer {
    fn new(sample_rate: f32) -> Self {
        // A reverse grain of length L sweeps its read delay from 1 to 2*L frames behind write_pos.
        let max_grain_frames =
            ((TIME_MAX_MS * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize).max(4);
        let max_delay_frames = max_grain_frames * 2 + 4;
        let capacity = (max_delay_frames + 4).next_power_of_two();
        Self {
            samples: vec![0.0; capacity],
            mask: capacity - 1,
            max_delay_frames,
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
    fn read_fractional(&self, delay_frames: f32) -> f32 {
        let clamped = delay_frames.clamp(1.0, self.max_delay_frames as f32);
        let int_delay = clamped.floor() as usize;
        let frac = clamped - int_delay as f32;
        let idx0 = self.write_pos.wrapping_sub(int_delay) & self.mask;
        let idx1 = self.write_pos.wrapping_sub(int_delay + 1) & self.mask;
        let s0 = self.samples[idx0];
        let s1 = self.samples[idx1];
        s0 + frac * (s1 - s0)
    }

    /// Reads the dual-grain Hann-windowed reverse echo at `grain_phase in [0, 1)`
    /// for a grain of `grain_frames` samples, and pushes `input + feedback * damped_wet`.
    #[inline]
    fn process_sample(
        &mut self,
        input: f32,
        grain_phase: f32,
        grain_frames: f32,
        feedback: f32,
        damp_alpha: f32,
    ) -> f32 {
        let p0 = grain_phase;
        let mut p1 = p0 + 0.5;
        if p1 >= 1.0 {
            p1 -= 1.0;
        }

        // As p advances from 0 -> 1 at rate 1/L per sample, delay d(p) = 1 + 2 * p * L
        // increases by +2 frames per sample, so the absolute read index write_pos - d(p)
        // steps by 1 - 2 = -1 frame per sample (exact -1x time-reversed playback!).
        let d0 = 1.0 + 2.0 * p0 * grain_frames;
        let d1 = 1.0 + 2.0 * p1 * grain_frames;

        let w0 = 0.5 * (1.0 - (p0 * std::f32::consts::TAU).cos());
        let w1 = 1.0 - w0; // Exact Hann window complement for 0.5 phase offset.

        let g0 = self.read_fractional(d0);
        let g1 = self.read_fractional(d1);
        let wet = flush_denormal(g0 * w0 + g1 * w1);

        self.damper_state =
            flush_denormal(self.damper_state + damp_alpha * (wet - self.damper_state));
        let to_write = (input + self.damper_state * feedback).clamp(-STATE_LIMIT, STATE_LIMIT);
        self.samples[self.write_pos] = flush_denormal(to_write);
        self.write_pos = (self.write_pos + 1) & self.mask;

        wet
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

/// Dual-grain Hann-windowed reverse echo processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct ReverseEcho {
    params: ReverseEchoParams,
    sample_rate: f32,
    grain_phase: f64,
    damp_alpha: f32,
    buffers: [ReverseGrainBuffer; MAX_CHANNELS],
    time_ms: SmoothedValue,
    feedback: SmoothedValue,
    mix: SmoothedValue,
}

impl ReverseEcho {
    /// Creates a reverse echo with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(ReverseEchoParams::new())
    }

    /// Creates a reverse echo controlled by `params`. Allocates.
    pub fn with_params(params: ReverseEchoParams) -> Self {
        let time = params.time_ms.get();
        let feedback = params.feedback.get().clamp(FEEDBACK_MIN, FEEDBACK_MAX);
        let mix = params.mix.get();

        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            grain_phase: 0.0,
            damp_alpha: cutoff_to_alpha(FEEDBACK_DAMPING_HZ, DEFAULT_SAMPLE_RATE_HZ),
            buffers: [
                ReverseGrainBuffer::new(DEFAULT_SAMPLE_RATE_HZ),
                ReverseGrainBuffer::new(DEFAULT_SAMPLE_RATE_HZ),
            ],
            time_ms: SmoothedValue::new(time, TIME_SMOOTHING_SECONDS),
            feedback: SmoothedValue::new(feedback, PARAM_SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, PARAM_SMOOTHING_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> ReverseEchoParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.time_ms.set_target(self.params.time_ms.get());
        self.feedback
            .set_target(self.params.feedback.get().clamp(FEEDBACK_MIN, FEEDBACK_MAX));
        self.mix.set_target(self.params.mix.get());
    }
}

impl Default for ReverseEcho {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for ReverseEcho {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.damp_alpha = cutoff_to_alpha(FEEDBACK_DAMPING_HZ, self.sample_rate);
        self.buffers = [
            ReverseGrainBuffer::new(self.sample_rate),
            ReverseGrainBuffer::new(self.sample_rate),
        ];

        self.time_ms.prepare(self.sample_rate);
        self.feedback.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.time_ms.set_target(self.params.time_ms.get());
        self.feedback
            .set_target(self.params.feedback.get().clamp(FEEDBACK_MIN, FEEDBACK_MAX));
        self.mix.set_target(self.params.mix.get());

        self.time_ms.snap_to_target();
        self.feedback.snap_to_target();
        self.mix.snap_to_target();

        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.time_ms.skip(frames);
            self.feedback.skip(frames);
            return;
        }

        let frames_per_ms = self.sample_rate / MILLISECONDS_PER_SECOND;
        let damp_alpha = self.damp_alpha;
        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let time_ms = self.time_ms.next().clamp(TIME_MIN_MS, TIME_MAX_MS);
            let grain_frames = (time_ms * frames_per_ms).max(32.0);
            let feedback = self.feedback.next().clamp(FEEDBACK_MIN, FEEDBACK_MAX);
            let mix = self.mix.next();

            let phase = self.grain_phase as f32;
            self.grain_phase += 1.0 / f64::from(grain_frames);
            if self.grain_phase >= 1.0 {
                self.grain_phase -= self.grain_phase.floor();
            }

            let dry_left = sanitize_sample(left[frame]);
            let wet_left =
                self.buffers[0].process_sample(dry_left, phase, grain_frames, feedback, damp_alpha);

            if mix > 0.0 {
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
            }

            if has_right {
                let dry_right = sanitize_sample(right[frame]);
                let wet_right = self.buffers[1].process_sample(
                    dry_right,
                    phase,
                    grain_frames,
                    feedback,
                    damp_alpha,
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
        self.grain_phase = 0.0;
        for buf in &mut self.buffers {
            buf.reset();
        }
        self.time_ms.snap_to_target();
        self.feedback.snap_to_target();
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

    fn make_reverse_echo(time_ms: f32, feedback: f32, mix: f32, channels: usize) -> ReverseEcho {
        let params = ReverseEchoParams::new();
        params.time_ms.set(time_ms);
        params.feedback.set(feedback);
        params.mix.set(mix);
        let mut processor = ReverseEcho::with_params(params);
        processor.prepare(&ProcessSpec { channels, ..SPEC });
        processor
    }

    fn run_mono(processor: &mut ReverseEcho, input: &[f32], block_size: usize) -> Vec<f32> {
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

    #[test]
    fn mix_zero_is_bit_exact_bypass() {
        let mut processor = make_reverse_echo(320.0, 0.5, 0.0, 1);
        assert_eq!(processor.latency_frames(), 0);
        let mut input = sine(440.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut processor, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn reverses_time_order_of_early_vs_late_pulses_within_grain() {
        // Grain length = 200 ms = 9600 frames.
        // Feed pulse A (+0.8) at frame 1500..1600, and pulse B (-0.8) at frame 3500..3600.
        // In reversed playback during the second half of the grain (frames 4800..9600),
        // pulse B (recorded later, around t=3550) is encountered BEFORE pulse A (recorded earlier, around t=1550):
        // specifically, write_pos - d0 == 3550 when t - (1 + 2*t) == 3550 (Wait: for grain 1 with p1 = p0 - 0.5,
        // write_pos - d1 = t - (1 + 2*(t/L - 0.5)*L) = L - 1 - t).
        // So at t = L - 1 - 3550 = 6049, grain 1 hits pulse B (-0.8)!
        // And at t = L - 1 - 1550 = 8049, grain 1 hits pulse A (+0.8)!
        let mut processor = make_reverse_echo(200.0, 0.0, 1.0, 1);
        let mut input = vec![0.0_f32; 9_600];
        for s in &mut input[1_500..1_600] {
            *s = 0.8;
        }
        for s in &mut input[3_500..3_600] {
            *s = -0.8;
        }

        let output = run_mono(&mut processor, &input, 480);
        // Around frame 6050, pulse B (-0.8) appears first in reverse!
        let min_around_6050 = output[5_950..6_150].iter().copied().fold(0.0_f32, f32::min);
        // Around frame 8050, pulse A (+0.8) appears second in reverse!
        let max_around_8050 = output[7_950..8_150].iter().copied().fold(0.0_f32, f32::max);

        assert!(
            min_around_6050 < -0.10,
            "expected late negative pulse B to play back first around frame 6050, min={min_around_6050}"
        );
        assert!(
            max_around_8050 > 0.25,
            "expected early positive pulse A to play back second around frame 8050, max={max_around_8050}"
        );
    }

    #[test]
    fn feedback_sustains_additional_reverse_echo_repeats() {
        let mut input = vec![0.0_f32; 24_000];
        for (i, s) in input[..2_400].iter_mut().enumerate() {
            *s = ((i as f32 * 0.08).sin()) * 0.6;
        }

        let mut single = make_reverse_echo(150.0, 0.0, 1.0, 1);
        let mut multi = make_reverse_echo(150.0, 0.7, 1.0, 1);

        let single_out = run_mono(&mut single, &input, 480);
        let multi_out = run_mono(&mut multi, &input, 480);

        let late_energy = |s: &[f32]| s.iter().map(|&x| x * x).sum::<f32>();
        assert_eq!(late_energy(&single_out[16_000..]), 0.0);
        assert!(
            late_energy(&multi_out[16_000..]) > 1e-2,
            "expected feedback repeats after 2*L"
        );
    }

    #[test]
    fn silence_in_gives_silence_out_and_tail_decays_cleanly() {
        let mut processor = make_reverse_echo(150.0, 0.5, 1.0, 1);
        let silence = vec![0.0; 2_400];
        let out = run_mono(&mut processor, &silence, 240);
        assert!(out.iter().all(|&s| s == 0.0));

        run_mono(&mut processor, &sine(400.0, 0.7, 2_400), 240);
        let tail = run_mono(&mut processor, &vec![0.0; 96_000], 480);
        assert!(tail.iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(tail[tail.len() - 480..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut processor = make_reverse_echo(TIME_MAX_MS, FEEDBACK_MAX, 1.0, 2);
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
        let input = sine(360.0, 0.5, 2_000);
        let reference = run_mono(&mut make_reverse_echo(220.0, 0.4, 0.6, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_reverse_echo(220.0, 0.4, 0.6, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut processor = make_reverse_echo(200.0, 0.2, 0.0, 1);
        let params = processor.params();
        let input = sine(220.0, 0.5, 4_800);
        let mut output = run_mono(&mut processor, &input[..1_200], 120);
        params.mix.set(0.8);
        params.time_ms.set(450.0);
        params.feedback.set(0.65);
        output.extend(run_mono(&mut processor, &input[1_200..], 120));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.12, "largest step was {max_step}");
    }
}
