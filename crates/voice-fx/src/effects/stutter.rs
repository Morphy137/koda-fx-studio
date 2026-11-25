//! Envelope-aware glitch stutter effect.
//!
//! [`Stutter`] monitors incoming voice energy and, when speech exceeds a quiet
//! threshold, probabilistically captures a vocal slice of length `slice_ms`
//! (using a deterministic `xorshift64` generator) and repeats it `repeats`
//! times with 2 ms anti-click crossfades at every boundary.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬───────────────────────────────────────────────────────┬─► (mix) ─► output
//!        ├─► [envelope >= threshold] ─► [xorshift64 < chance]    │
//!        └─► [slice capture (slice_ms)] ─► [repeat × N (2ms xf)] ┘
//! ```
//!
//! * **Latency:** `0` frames on the dry path (and `0` frames during capture).
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).
//! * **Silence:** silence in never crosses the speech trigger threshold and
//!   yields exact silence out.

use fs_dsp::envelope::{flush_denormal, linked_level, one_pole, time_constant_coefficient};
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Minimum stutter trigger probability per candidate slice window (`0.0` = never).
pub const CHANCE_MIN: f32 = 0.0;
/// Maximum stutter trigger probability per candidate slice window (`1.0` = always).
pub const CHANCE_MAX: f32 = 1.0;
/// Default stutter trigger probability.
pub const CHANCE_DEFAULT: f32 = 0.55;
/// Shortest captured vocal slice duration, in milliseconds.
pub const SLICE_MIN_MS: f32 = 30.0;
/// Longest captured vocal slice duration, in milliseconds.
pub const SLICE_MAX_MS: f32 = 180.0;
/// Default captured vocal slice duration, in milliseconds.
pub const SLICE_DEFAULT_MS: f32 = 75.0;
/// Minimum repeat count once a slice is captured.
pub const REPEATS_MIN: f32 = 2.0;
/// Maximum repeat count once a slice is captured.
pub const REPEATS_MAX: f32 = 6.0;
/// Default repeat count.
pub const REPEATS_DEFAULT: f32 = 3.0;
/// Default dry/wet mix (`0.0` = dry, `1.0` = full stutter).
pub const DEFAULT_MIX: f32 = 1.0;

/// Anti-click crossfade duration at slice boundaries, in milliseconds.
pub const CROSSFADE_MS: f32 = 2.0;
/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;
const SPEECH_THRESHOLD: f32 = 0.015;
const ENVELOPE_ATTACK_MS: f32 = 2.0;
const ENVELOPE_RELEASE_MS: f32 = 20.0;
const INPUT_LIMIT: f32 = 1_000.0;
const RNG_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// Lock-free parameters for [`Stutter`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct StutterParams {
    /// Probability of triggering a stutter on active speech (`CHANCE_MIN..=CHANCE_MAX`).
    pub chance: FloatParam,
    /// Captured vocal slice length in milliseconds (`SLICE_MIN_MS..=SLICE_MAX_MS`).
    pub slice_ms: FloatParam,
    /// Number of slice repeats (`REPEATS_MIN..=REPEATS_MAX`).
    pub repeats: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl StutterParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            chance: FloatParam::new(CHANCE_DEFAULT, CHANCE_MIN, CHANCE_MAX),
            slice_ms: FloatParam::new(SLICE_DEFAULT_MS, SLICE_MIN_MS, SLICE_MAX_MS),
            repeats: FloatParam::new(REPEATS_DEFAULT, REPEATS_MIN, REPEATS_MAX),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for StutterParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StutterState {
    Idle {
        cooldown_frames: usize,
    },
    Capturing {
        slice_len: usize,
        captured: usize,
        target_repeats: usize,
    },
    Repeating {
        slice_len: usize,
        cursor: usize,
        repeat_index: usize,
        total_repeats: usize,
    },
}

/// Deterministic `xorshift64` PRNG (zero OS calls, zero allocations).
#[derive(Debug, Clone, Copy)]
struct XorShift64 {
    state: u64,
}

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 1 } else { seed },
        }
    }

    fn reset(&mut self) {
        self.state = RNG_SEED;
    }

    #[inline]
    fn next_unit(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        // Map top 24 bits to [0.0, 1.0).
        ((x >> 40) as u32) as f32 * (1.0 / 16_777_216.0)
    }
}

/// Envelope-aware glitch stutter processor implementing [`Processor`].
///
/// Preallocates its slice buffers in [`Processor::prepare`] for the maximum
/// slice length ([`SLICE_MAX_MS`]).
#[derive(Debug)]
pub struct Stutter {
    params: StutterParams,
    sample_rate: f32,
    slice_buffers: [Vec<f32>; MAX_CHANNELS],
    max_slice_frames: usize,
    fade_frames: usize,
    state: StutterState,
    rng: XorShift64,
    envelope: f32,
    attack_coeff: f32,
    release_coeff: f32,
    mix: SmoothedValue,
}

impl Stutter {
    /// Creates a stutter processor with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(StutterParams::new())
    }

    /// Creates a stutter processor controlled by `params`. Allocates.
    pub fn with_params(params: StutterParams) -> Self {
        let max_slice_frames = max_frames_for_rate(DEFAULT_SAMPLE_RATE_HZ);
        let fade_frames = fade_frames_for_rate(DEFAULT_SAMPLE_RATE_HZ);
        let initial_mix = params.mix.get();
        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            slice_buffers: [vec![0.0; max_slice_frames], vec![0.0; max_slice_frames]],
            max_slice_frames,
            fade_frames,
            state: StutterState::Idle { cooldown_frames: 0 },
            rng: XorShift64::new(RNG_SEED),
            envelope: 0.0,
            attack_coeff: time_constant_coefficient(ENVELOPE_ATTACK_MS, DEFAULT_SAMPLE_RATE_HZ),
            release_coeff: time_constant_coefficient(ENVELOPE_RELEASE_MS, DEFAULT_SAMPLE_RATE_HZ),
            mix: SmoothedValue::new(initial_mix, SMOOTHING_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> StutterParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.mix.set_target(self.params.mix.get());
    }

    #[inline]
    fn slice_frames_for(&self, slice_ms: f32) -> usize {
        let clamped_ms = slice_ms.clamp(SLICE_MIN_MS, SLICE_MAX_MS);
        let frames = (clamped_ms * self.sample_rate / MILLISECONDS_PER_SECOND).round() as usize;
        frames.clamp(4, self.max_slice_frames)
    }

    #[inline]
    fn step_frame(
        &mut self,
        dry: [f32; MAX_CHANNELS],
        chance: f32,
        slice_ms: f32,
        repeats: f32,
    ) -> [f32; MAX_CHANNELS] {
        let level = linked_level(dry[0], dry[1]);
        let coeff = if level > self.envelope {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.envelope = flush_denormal(one_pole(self.envelope, level, coeff));

        // If the live input is completely silent and the envelope has decayed
        // below a whisper floor, abort any active repeat so silence in yields silence out.
        if level == 0.0 && self.envelope < SPEECH_THRESHOLD * 0.1 {
            self.state = StutterState::Idle { cooldown_frames: 0 };
            return dry;
        }

        match self.state {
            StutterState::Idle { cooldown_frames } => {
                if cooldown_frames > 0 {
                    self.state = StutterState::Idle {
                        cooldown_frames: cooldown_frames - 1,
                    };
                    return dry;
                }
                if self.envelope >= SPEECH_THRESHOLD && chance > 0.0 {
                    let slice_len = self.slice_frames_for(slice_ms);
                    let roll = self.rng.next_unit();
                    if roll < chance {
                        let target_repeats = (repeats.round() as usize)
                            .clamp(REPEATS_MIN as usize, REPEATS_MAX as usize);
                        self.slice_buffers[0][0] = dry[0];
                        self.slice_buffers[1][0] = dry[1];
                        self.state = StutterState::Capturing {
                            slice_len,
                            captured: 1,
                            target_repeats,
                        };
                    } else {
                        self.state = StutterState::Idle {
                            cooldown_frames: slice_len,
                        };
                    }
                }
                dry
            }
            StutterState::Capturing {
                slice_len,
                captured,
                target_repeats,
            } => {
                self.slice_buffers[0][captured] = dry[0];
                self.slice_buffers[1][captured] = dry[1];
                let next_captured = captured + 1;
                if next_captured >= slice_len {
                    self.state = StutterState::Repeating {
                        slice_len,
                        cursor: 0,
                        repeat_index: 0,
                        total_repeats: target_repeats,
                    };
                } else {
                    self.state = StutterState::Capturing {
                        slice_len,
                        captured: next_captured,
                        target_repeats,
                    };
                }
                dry
            }
            StutterState::Repeating {
                slice_len,
                cursor,
                repeat_index,
                total_repeats,
            } => {
                let fade = self.fade_frames.min(slice_len / 2).max(1);
                let s0 = self.slice_buffers[0][cursor];
                let s1 = self.slice_buffers[1][cursor];

                // Apply 2 ms anti-click crossfades at the start and end of each slice repeat.
                let wet = if cursor < fade {
                    let t = cursor as f32 / fade as f32;
                    if repeat_index == 0 {
                        // First repeat crossfades smoothly from live dry into the slice start.
                        [dry[0] * (1.0 - t) + s0 * t, dry[1] * (1.0 - t) + s1 * t]
                    } else {
                        [s0 * t, s1 * t]
                    }
                } else if cursor >= slice_len - fade {
                    let remaining = (slice_len - 1 - cursor) as f32 / fade as f32;
                    if repeat_index + 1 == total_repeats {
                        // Final repeat crossfades smoothly back to the live dry signal.
                        [
                            s0 * remaining + dry[0] * (1.0 - remaining),
                            s1 * remaining + dry[1] * (1.0 - remaining),
                        ]
                    } else {
                        [s0 * remaining, s1 * remaining]
                    }
                } else {
                    [s0, s1]
                };

                let next_cursor = cursor + 1;
                if next_cursor >= slice_len {
                    let next_repeat = repeat_index + 1;
                    if next_repeat >= total_repeats {
                        self.state = StutterState::Idle {
                            cooldown_frames: slice_len,
                        };
                    } else {
                        self.state = StutterState::Repeating {
                            slice_len,
                            cursor: 0,
                            repeat_index: next_repeat,
                            total_repeats,
                        };
                    }
                } else {
                    self.state = StutterState::Repeating {
                        slice_len,
                        cursor: next_cursor,
                        repeat_index,
                        total_repeats,
                    };
                }
                wet
            }
        }
    }
}

impl Default for Stutter {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
fn max_frames_for_rate(sample_rate: f32) -> usize {
    ((SLICE_MAX_MS * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize).max(8)
}

#[inline]
fn fade_frames_for_rate(sample_rate: f32) -> usize {
    ((CROSSFADE_MS * sample_rate / MILLISECONDS_PER_SECOND).round() as usize).max(1)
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

impl Processor for Stutter {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.max_slice_frames = max_frames_for_rate(self.sample_rate);
        self.fade_frames = fade_frames_for_rate(self.sample_rate);
        self.slice_buffers = [
            vec![0.0; self.max_slice_frames],
            vec![0.0; self.max_slice_frames],
        ];
        self.attack_coeff = time_constant_coefficient(ENVELOPE_ATTACK_MS, self.sample_rate);
        self.release_coeff = time_constant_coefficient(ENVELOPE_RELEASE_MS, self.sample_rate);
        self.mix.prepare(self.sample_rate);
        self.follow_parameters();
        self.mix.snap_to_target();
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            return;
        }

        let chance = self.params.chance.get().clamp(CHANCE_MIN, CHANCE_MAX);
        let slice_ms = self.params.slice_ms.get().clamp(SLICE_MIN_MS, SLICE_MAX_MS);
        let repeats = self.params.repeats.get().clamp(REPEATS_MIN, REPEATS_MAX);

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let mix = self.mix.next();
            let dry_left = sanitize_sample(left[frame]);
            let dry_right = if has_right {
                sanitize_sample(right[frame])
            } else {
                0.0
            };

            let wet = self.step_frame([dry_left, dry_right], chance, slice_ms, repeats);
            if mix == 0.0 {
                continue;
            }

            left[frame] = if mix >= 1.0 {
                wet[0]
            } else {
                dry_left * (1.0 - mix) + wet[0] * mix
            };

            if let Some(right_sample) = right.get_mut(frame) {
                *right_sample = if mix >= 1.0 {
                    wet[1]
                } else {
                    dry_right * (1.0 - mix) + wet[1] * mix
                };
            }
        }
    }

    fn reset(&mut self) {
        for buf in &mut self.slice_buffers {
            buf.fill(0.0);
        }
        self.state = StutterState::Idle { cooldown_frames: 0 };
        self.rng.reset();
        self.envelope = 0.0;
        self.mix.snap_to_target();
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

    fn make_stutter(
        chance: f32,
        slice_ms: f32,
        repeats: f32,
        mix: f32,
        channels: usize,
    ) -> Stutter {
        let params = StutterParams::new();
        params.chance.set(chance);
        params.slice_ms.set(slice_ms);
        params.repeats.set(repeats);
        params.mix.set(mix);
        let mut stutter = Stutter::with_params(params);
        stutter.prepare(&ProcessSpec { channels, ..SPEC });
        stutter
    }

    fn run_mono(processor: &mut Stutter, input: &[f32], block_size: usize) -> Vec<f32> {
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

    fn ramp_signal(frames: usize) -> Vec<f32> {
        // Distinct time-varyingvoiced signal so repeated slices differ unmistakably from live input.
        (0..frames)
            .map(|i| {
                let t = i as f64 / f64::from(SAMPLE_RATE_HZ);
                let freq = 150.0 + 400.0 * t;
                let amp = 0.25 + 0.5 * (i as f32 / frames as f32);
                amp * (TAU * freq * t).sin() as f32
            })
            .collect()
    }

    #[test]
    fn mix_zero_is_bit_exact_bypass() {
        let mut stutter = make_stutter(1.0, 50.0, 4.0, 0.0, 1);
        assert_eq!(stutter.latency_frames(), 0);
        let mut input = ramp_signal(1_200);
        input[0] = -0.0;
        let output = run_mono(&mut stutter, &input, 120);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn captures_and_repeats_slice_when_speech_exceeds_threshold() {
        // 40 ms slice = 1920 frames; 3 repeats.
        let mut stutter = make_stutter(1.0, 40.0, 3.0, 1.0, 1);
        let input = ramp_signal(12_000);
        let output = run_mono(&mut stutter, &input, 240);

        // Find the first frame where the repeating phase starts diverging from the live ramp.
        let first_diff = output
            .iter()
            .zip(&input)
            .position(|(o, i)| (o - i).abs() > 1e-4)
            .expect("stutter should trigger and replace live signal with captured slice");

        let slice_len = 1_920;
        let fade = fade_frames_for_rate(SAMPLE_RATE_HZ);
        let capture_start = first_diff - slice_len;

        // Interior samples of repeat 0, repeat 1, and repeat 2 must match the captured slice!
        for rep in 0..3 {
            let rep_start = first_diff + rep * slice_len;
            for offset in (fade + 4)..(slice_len - fade - 4) {
                let expected = input[capture_start + offset];
                let actual = output[rep_start + offset];
                assert!(
                    (actual - expected).abs() < 1e-5,
                    "repeat {rep} offset {offset}: expected {expected}, got {actual}"
                );
            }
        }
    }

    #[test]
    fn chance_zero_never_triggers_stutter() {
        let mut stutter = make_stutter(0.0, 60.0, 4.0, 1.0, 1);
        let input = ramp_signal(6_000);
        let output = run_mono(&mut stutter, &input, 240);
        assert_eq!(output, input);
    }

    #[test]
    fn silence_in_gives_silence_out() {
        let mut stutter = make_stutter(1.0, 50.0, 3.0, 1.0, 1);
        let silence = vec![0.0_f32; 4_800];
        let output = run_mono(&mut stutter, &silence, 240);
        assert!(output.iter().all(|&s| s == 0.0));

        // After active speech stops and envelope decays, silence in yields exact silence out.
        run_mono(&mut stutter, &ramp_signal(2_400), 240);
        let post_silence = run_mono(&mut stutter, &vec![0.0_f32; 9_600], 240);
        assert!(post_silence.iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(
            post_silence[post_silence.len() - 480..]
                .iter()
                .all(|&s| s == 0.0)
        );
    }

    #[test]
    fn deterministic_xorshift64_reproduces_identical_sequence_after_reset() {
        let mut stutter = make_stutter(0.55, 45.0, 3.0, 1.0, 1);
        let input = ramp_signal(14_400);
        let first = run_mono(&mut stutter, &input, 240);
        stutter.reset();
        let second = run_mono(&mut stutter, &input, 240);
        assert_eq!(first, second);
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut stutter = make_stutter(1.0, SLICE_MAX_MS, REPEATS_MAX, 1.0, 1);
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
        let output = run_mono(&mut stutter, &input, 200);
        assert!(
            output
                .iter()
                .all(|s| s.is_finite() && s.abs() <= INPUT_LIMIT)
        );
    }

    #[test]
    fn stereo_captures_and_repeats_both_channels() {
        let mut stereo = make_stutter(1.0, 40.0, 2.0, 1.0, 2);
        let left_in = ramp_signal(4_800);
        let right_in: Vec<f32> = left_in.iter().map(|&s| -0.5 * s).collect();

        let mut buf = AudioBuffer::new(2, 480);
        let mut out_l = Vec::new();
        let mut out_r = Vec::new();
        for (cl, cr) in left_in.chunks(240).zip(right_in.chunks(240)) {
            buf.set_frames(cl.len());
            buf.channel_mut(0).copy_from_slice(cl);
            buf.channel_mut(1).copy_from_slice(cr);
            stereo.process(&mut buf);
            out_l.extend_from_slice(buf.channel(0));
            out_r.extend_from_slice(buf.channel(1));
        }

        for (&l, &r) in out_l.iter().zip(out_r.iter()) {
            assert!((r + 0.5 * l).abs() < 1e-5);
        }
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = ramp_signal(5_000);
        let reference = run_mono(&mut make_stutter(0.7, 50.0, 3.0, 0.85, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_stutter(0.7, 50.0, 3.0, 0.85, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }
}
