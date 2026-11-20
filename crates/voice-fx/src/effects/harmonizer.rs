//! Multi-voice pitch harmonizer with preset musical intervals and stereo spread.
//!
//! [`Harmonizer`] pairs up to two [`PitchFormantShifter`] instances with a
//! latency-matched dry delay line so the original voice and generated harmony
//! voices stay time-aligned.
//!
//! # Intervals (`interval` parameter, rounded to `0..=6`)
//!
//! | Code | Name          | Voice 1 (semitones) | Voice 2 (semitones) |
//! |------|---------------|---------------------|---------------------|
//! | `0`  | `octave_up`   | `+12`               | —                   |
//! | `1`  | `octave_down` | `-12`               | —                   |
//! | `2`  | `fifth_up`    | `+7`                | —                   |
//! | `3`  | `third_up`    | `+4`                | —                   |
//! | `4`  | `power_chord` | `+7`                | `-12`               |
//! | `5`  | `angel_choir` | `+4`                | `+7`                |
//! | `6`  | `demon_choir` | `-5`                | `-12`               |
//!
//! * **Latency:** matches [`PitchFormantShifter::latency_frames`] (40 ms at 48 kHz).
//! * **Dry alignment:** when `mix == 0.0` and no ramp is active, the output is
//!   the bit-exact input delayed by [`Processor::latency_frames`].

use std::fmt;

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

use crate::pitch::PitchFormantShifter;

/// Lowest interval preset index (`octave_up`).
pub const INTERVAL_MIN: f32 = 0.0;
/// Highest interval preset index (`demon_choir`).
pub const INTERVAL_MAX: f32 = 6.0;
/// Default interval preset index (`2.0` = `fifth_up`).
pub const INTERVAL_DEFAULT: f32 = 2.0;

/// Interval preset `0`: one octave up (`+12` semitones).
pub const INTERVAL_OCTAVE_UP: f32 = 0.0;
/// Interval preset `1`: one octave down (`-12` semitones).
pub const INTERVAL_OCTAVE_DOWN: f32 = 1.0;
/// Interval preset `2`: perfect fifth up (`+7` semitones).
pub const INTERVAL_FIFTH_UP: f32 = 2.0;
/// Interval preset `3`: major third up (`+4` semitones).
pub const INTERVAL_THIRD_UP: f32 = 3.0;
/// Interval preset `4`: power chord (`+7` and `-12` semitones).
pub const INTERVAL_POWER_CHORD: f32 = 4.0;
/// Interval preset `5`: angel choir (`+4` and `+7` semitones).
pub const INTERVAL_ANGEL_CHOIR: f32 = 5.0;
/// Interval preset `6`: demon choir (`-5` and `-12` semitones).
pub const INTERVAL_DEMON_CHOIR: f32 = 6.0;

/// Minimum stereo width (`0.0` = centred harmony voices).
pub const STEREO_WIDTH_MIN: f32 = 0.0;
/// Maximum stereo width (`1.0` = wide L/R harmony separation).
pub const STEREO_WIDTH_MAX: f32 = 1.0;
/// Default stereo width.
pub const STEREO_WIDTH_DEFAULT: f32 = 0.6;
/// Default dry/wet mix (`0.0` = dry only, `1.0` = harmony only).
pub const DEFAULT_MIX: f32 = 0.5;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const DEFAULT_MAX_BLOCK_FRAMES: usize = 1_024;
const INPUT_LIMIT: f32 = 16.0;
/// Subtle stereo micro-detune in semitones applied to the secondary doubler
/// voice when a single-voice interval is widened in stereo.
const SINGLE_VOICE_STEREO_DETUNE_SEMITONES: f32 = 0.10;

/// Lock-free parameters for [`Harmonizer`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct HarmonizerParams {
    /// Interval preset selector (`0.0..=6.0`, default `2.0` = `fifth_up`).
    pub interval: FloatParam,
    /// Stereo spread of the harmony voices (`0.0..=1.0`, default `0.6`).
    pub stereo_width: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`, default `0.5`).
    pub mix: FloatParam,
}

impl HarmonizerParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            interval: FloatParam::new(INTERVAL_DEFAULT, INTERVAL_MIN, INTERVAL_MAX),
            stereo_width: FloatParam::new(STEREO_WIDTH_DEFAULT, STEREO_WIDTH_MIN, STEREO_WIDTH_MAX),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for HarmonizerParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct IntervalSpec {
    voice_a_semitones: f32,
    voice_b_semitones: f32,
    dual_chord: bool,
}

#[inline]
fn decode_interval(raw: f32) -> IntervalSpec {
    let code = if raw.is_finite() {
        raw.round().clamp(INTERVAL_MIN, INTERVAL_MAX) as u8
    } else {
        2
    };
    match code {
        0 => IntervalSpec {
            voice_a_semitones: 12.0,
            voice_b_semitones: 12.0 - SINGLE_VOICE_STEREO_DETUNE_SEMITONES,
            dual_chord: false,
        },
        1 => IntervalSpec {
            voice_a_semitones: -12.0,
            voice_b_semitones: -12.0 + SINGLE_VOICE_STEREO_DETUNE_SEMITONES,
            dual_chord: false,
        },
        2 => IntervalSpec {
            voice_a_semitones: 7.0,
            voice_b_semitones: 7.0 - SINGLE_VOICE_STEREO_DETUNE_SEMITONES,
            dual_chord: false,
        },
        3 => IntervalSpec {
            voice_a_semitones: 4.0,
            voice_b_semitones: 4.0 - SINGLE_VOICE_STEREO_DETUNE_SEMITONES,
            dual_chord: false,
        },
        4 => IntervalSpec {
            voice_a_semitones: 7.0,
            voice_b_semitones: -12.0,
            dual_chord: true,
        },
        5 => IntervalSpec {
            voice_a_semitones: 4.0,
            voice_b_semitones: 7.0,
            dual_chord: true,
        },
        _ => IntervalSpec {
            voice_a_semitones: -5.0,
            voice_b_semitones: -12.0,
            dual_chord: true,
        },
    }
}

/// Fixed-length delay line aligning the dry voice with [`PitchFormantShifter`].
#[derive(Debug, Clone)]
struct DryDelayLine {
    samples: Vec<f32>,
    write_pos: usize,
}

impl DryDelayLine {
    fn new(latency_frames: usize) -> Self {
        Self {
            samples: vec![0.0; latency_frames],
            write_pos: 0,
        }
    }

    fn resize(&mut self, latency_frames: usize) {
        self.samples.resize(latency_frames, 0.0);
        self.reset();
    }

    fn reset(&mut self) {
        self.samples.fill(0.0);
        self.write_pos = 0;
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let len = self.samples.len();
        if len == 0 {
            return input;
        }
        let delayed = self.samples[self.write_pos];
        self.samples[self.write_pos] = input;
        self.write_pos += 1;
        if self.write_pos >= len {
            self.write_pos = 0;
        }
        delayed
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
    if sample_rate.is_finite() && (8_000.0..=192_000.0).contains(&sample_rate) {
        sample_rate
    } else {
        DEFAULT_SAMPLE_RATE_HZ
    }
}

/// Multi-voice harmonizer processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
pub struct Harmonizer {
    params: HarmonizerParams,
    sample_rate: f32,
    channels: usize,
    shifter_a: PitchFormantShifter,
    shifter_b: PitchFormantShifter,
    scratch_a: AudioBuffer,
    scratch_b: AudioBuffer,
    dry_delays: [DryDelayLine; MAX_CHANNELS],
    stereo_width: SmoothedValue,
    voice_b_weight: SmoothedValue,
    mix: SmoothedValue,
}

impl fmt::Debug for Harmonizer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Harmonizer")
            .field("params", &self.params)
            .field("sample_rate", &self.sample_rate)
            .field("channels", &self.channels)
            .field("latency_frames", &self.latency_frames())
            .finish()
    }
}

impl Harmonizer {
    /// Creates a harmonizer with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(HarmonizerParams::new())
    }

    /// Creates a harmonizer controlled by `params`. Allocates.
    pub fn with_params(params: HarmonizerParams) -> Self {
        let initial_width = params.stereo_width.get();
        let initial_mix = params.mix.get();
        let spec = decode_interval(params.interval.get());
        let initial_b_weight = if spec.dual_chord { 1.0 } else { 0.0 };

        let mut harmonizer = Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            channels: 1,
            shifter_a: PitchFormantShifter::new(),
            shifter_b: PitchFormantShifter::new(),
            scratch_a: AudioBuffer::new(MAX_CHANNELS, DEFAULT_MAX_BLOCK_FRAMES),
            scratch_b: AudioBuffer::new(MAX_CHANNELS, DEFAULT_MAX_BLOCK_FRAMES),
            dry_delays: [DryDelayLine::new(0), DryDelayLine::new(0)],
            stereo_width: SmoothedValue::new(initial_width, SMOOTHING_SECONDS),
            voice_b_weight: SmoothedValue::new(initial_b_weight, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(initial_mix, SMOOTHING_SECONDS),
        };
        harmonizer.prepare(&ProcessSpec {
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            max_block_frames: DEFAULT_MAX_BLOCK_FRAMES,
            channels: 1,
        });
        harmonizer
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> HarmonizerParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self, stereo_stream: bool) {
        let interval = decode_interval(self.params.interval.get());
        self.shifter_a
            .params()
            .pitch_semitones
            .set(interval.voice_a_semitones);
        self.shifter_b
            .params()
            .pitch_semitones
            .set(interval.voice_b_semitones);

        let width_target = self
            .params
            .stereo_width
            .get()
            .clamp(STEREO_WIDTH_MIN, STEREO_WIDTH_MAX);
        self.stereo_width.set_target(width_target);

        let b_weight_target = if interval.dual_chord {
            1.0
        } else if stereo_stream {
            width_target
        } else {
            0.0
        };
        self.voice_b_weight.set_target(b_weight_target);
        self.mix.set_target(self.params.mix.get().clamp(0.0, 1.0));
    }

    fn process_chunk(&mut self, buffer: &mut AudioBuffer, start: usize, len: usize) {
        let ch_count = buffer.channel_count().min(MAX_CHANNELS);
        self.scratch_a.set_frames(len);
        self.scratch_b.set_frames(len);

        for ch in 0..ch_count {
            let src = &buffer.channel(ch)[start..start + len];
            let dst_a = self.scratch_a.channel_mut(ch);
            let dst_b = self.scratch_b.channel_mut(ch);
            for i in 0..len {
                let clean = sanitize_sample(src[i]);
                dst_a[i] = clean;
                dst_b[i] = clean;
            }
        }
        for ch in ch_count..self.scratch_a.channel_count() {
            self.scratch_a.channel_mut(ch).fill(0.0);
            self.scratch_b.channel_mut(ch).fill(0.0);
        }

        self.shifter_a.process(&mut self.scratch_a);
        self.shifter_b.process(&mut self.scratch_b);

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for i in 0..len {
            let frame = start + i;
            let width = self.stereo_width.next();
            let w_b = self.voice_b_weight.next();
            let mix = self.mix.next();

            let raw_left = left[frame];
            let clean_left = if raw_left.is_finite() {
                raw_left.clamp(-INPUT_LIMIT, INPUT_LIMIT)
            } else {
                0.0
            };
            let dry_left = self.dry_delays[0].process(clean_left);

            let a_l = self.scratch_a.channel(0)[i];
            let b_l = self.scratch_b.channel(0)[i];

            if has_right {
                let raw_right = right[frame];
                let clean_right = if raw_right.is_finite() {
                    raw_right.clamp(-INPUT_LIMIT, INPUT_LIMIT)
                } else {
                    0.0
                };
                let dry_right = self.dry_delays[1].process(clean_right);

                let a_r = self.scratch_a.channel(1)[i];
                let b_r = self.scratch_b.channel(1)[i];

                if mix <= 0.0 {
                    left[frame] = dry_left;
                    right[frame] = dry_right;
                    continue;
                }

                // Pan voice A towards Left and voice B towards Right by `width`.
                let pan = width * 0.75;
                let gain_a_l = 1.0_f32;
                let gain_b_l = (1.0 - pan) * w_b;
                let norm_l = 1.0 / (gain_a_l * gain_a_l + gain_b_l * gain_b_l).sqrt().max(1.0);

                let gain_a_r = 1.0 - pan;
                let gain_b_r = w_b;
                let norm_r = 1.0 / (gain_a_r * gain_a_r + gain_b_r * gain_b_r).sqrt().max(1.0);

                let wet_left = (a_l * gain_a_l + b_l * gain_b_l) * norm_l;
                let wet_right = (a_r * gain_a_r + b_r * gain_b_r) * norm_r;

                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
                right[frame] = if mix >= 1.0 {
                    wet_right
                } else {
                    dry_right * (1.0 - mix) + wet_right * mix
                };
            } else {
                if mix <= 0.0 {
                    left[frame] = dry_left;
                    continue;
                }
                let norm = 1.0 / (1.0 + w_b * w_b).sqrt();
                let wet_left = (a_l + b_l * w_b) * norm;
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
            }
        }
    }
}

impl Default for Harmonizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Harmonizer {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.channels = spec.channels.clamp(1, MAX_CHANNELS);
        let max_frames = spec.max_block_frames.max(1);
        let sanitized_spec = ProcessSpec {
            sample_rate: self.sample_rate,
            max_block_frames: max_frames,
            channels: self.channels,
        };

        self.follow_parameters(self.channels > 1);
        self.shifter_a.prepare(&sanitized_spec);
        self.shifter_b.prepare(&sanitized_spec);
        self.scratch_a = AudioBuffer::new(self.channels, max_frames);
        self.scratch_b = AudioBuffer::new(self.channels, max_frames);

        let latency = self.shifter_a.latency_frames();
        for delay in &mut self.dry_delays {
            delay.resize(latency);
        }

        self.stereo_width.prepare(self.sample_rate);
        self.voice_b_weight.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.follow_parameters(self.channels > 1);
        self.stereo_width.snap_to_target();
        self.voice_b_weight.snap_to_target();
        self.mix.snap_to_target();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        let total_frames = buffer.frames();
        if total_frames == 0 {
            return;
        }
        let stereo_stream = buffer.channel_count() > 1;
        self.follow_parameters(stereo_stream);

        let chunk_cap = self.scratch_a.capacity().max(1);
        let mut start = 0;
        while start < total_frames {
            let len = (total_frames - start).min(chunk_cap);
            self.process_chunk(buffer, start, len);
            start += len;
        }
    }

    fn reset(&mut self) {
        self.shifter_a.reset();
        self.shifter_b.reset();
        for delay in &mut self.dry_delays {
            delay.reset();
        }
        self.follow_parameters(self.channels > 1);
        self.stereo_width.snap_to_target();
        self.voice_b_weight.snap_to_target();
        self.mix.snap_to_target();
    }

    fn latency_frames(&self) -> usize {
        self.shifter_a.latency_frames()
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

    fn make_harmonizer(interval: f32, stereo_width: f32, mix: f32, channels: usize) -> Harmonizer {
        let params = HarmonizerParams::new();
        params.interval.set(interval);
        params.stereo_width.set(stereo_width);
        params.mix.set(mix);
        let mut harmonizer = Harmonizer::with_params(params);
        harmonizer.prepare(&ProcessSpec { channels, ..SPEC });
        harmonizer
    }

    fn run_mono(processor: &mut Harmonizer, input: &[f32], block_size: usize) -> Vec<f32> {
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
    fn mix_zero_outputs_bit_exact_latency_aligned_dry_signal() {
        let mut harmonizer = make_harmonizer(INTERVAL_FIFTH_UP, 0.6, 0.0, 1);
        let latency = harmonizer.latency_frames();
        assert_eq!(latency, 1_920);

        let mut input = sine(220.0, 0.8, latency + 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut harmonizer, &input, 128);

        assert!(output[..latency].iter().all(|&s| s == 0.0));
        for idx in latency..input.len() {
            assert_eq!(
                output[idx].to_bits(),
                input[idx - latency].to_bits(),
                "mismatch at frame {idx}"
            );
        }
    }

    #[test]
    fn octave_up_shifts_voiced_sine_frequency_to_double() {
        let mut harmonizer = make_harmonizer(INTERVAL_OCTAVE_UP, 0.0, 1.0, 1);
        let input = sine(200.0, 0.8, 25_600);
        let output = run_mono(&mut harmonizer, &input, 128);

        let start = 6_400;
        let slice = &output[start..];
        let mut positive_crossings = 0usize;
        let mut prev = slice[0];
        for &sample in &slice[1..] {
            if prev <= 0.0 && sample > 0.0 {
                positive_crossings += 1;
            }
            prev = sample;
        }
        let measured_hz = positive_crossings as f32 * SAMPLE_RATE_HZ / slice.len() as f32;
        assert!(
            (measured_hz - 400.0).abs() < 20.0,
            "expected ~400 Hz for octave_up, got {measured_hz} Hz"
        );
    }

    #[test]
    fn all_interval_modes_produce_distinct_active_harmonies() {
        let input = sine(220.0, 0.7, 14_400);
        let mut outputs = Vec::new();
        for mode in 0..=6 {
            let mut harmonizer = make_harmonizer(mode as f32, 0.6, 1.0, 1);
            let out = run_mono(&mut harmonizer, &input, 240);
            let tail = &out[7_200..];
            let energy: f32 = tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32;
            assert!(
                energy > 0.02,
                "mode {mode} produced too little energy: {energy}"
            );
            outputs.push(tail.to_vec());
        }

        // Verify adjacent interval presets produce distinct waveforms.
        for pair in outputs.windows(2) {
            let diff: f32 = pair[0]
                .iter()
                .zip(&pair[1])
                .map(|(a, b)| (a - b).abs())
                .sum::<f32>()
                / pair[0].len() as f32;
            assert!(
                diff > 0.02,
                "adjacent modes were not distinct (diff={diff})"
            );
        }
    }

    #[test]
    fn stereo_width_separates_left_and_right_channels_on_chords() {
        let input = sine(220.0, 0.7, 9_600);

        let run_stereo_width = |width: f32| -> (Vec<f32>, Vec<f32>) {
            let mut harmonizer = make_harmonizer(INTERVAL_ANGEL_CHOIR, width, 1.0, 2);
            let mut buf = AudioBuffer::new(2, MAX_FRAMES);
            let mut out_l = Vec::with_capacity(input.len());
            let mut out_r = Vec::with_capacity(input.len());
            for chunk in input.chunks(240) {
                buf.set_frames(chunk.len());
                buf.channel_mut(0).copy_from_slice(chunk);
                buf.channel_mut(1).copy_from_slice(chunk);
                harmonizer.process(&mut buf);
                out_l.extend_from_slice(buf.channel(0));
                out_r.extend_from_slice(buf.channel(1));
            }
            (out_l, out_r)
        };

        let (narrow_l, narrow_r) = run_stereo_width(0.0);
        assert_eq!(narrow_l[4_800..], narrow_r[4_800..]);

        let (wide_l, wide_r) = run_stereo_width(1.0);
        let lr_diff: f32 = wide_l[4_800..]
            .iter()
            .zip(&wide_r[4_800..])
            .map(|(l, r)| (l - r).abs())
            .sum::<f32>()
            / 4_800.0;
        assert!(
            lr_diff > 0.05,
            "expected wide L/R difference, got {lr_diff}"
        );
    }

    #[test]
    fn silence_in_gives_silence_out() {
        let mut harmonizer = make_harmonizer(INTERVAL_POWER_CHORD, 0.8, 1.0, 1);
        let silence = vec![0.0_f32; 9_600];
        let output = run_mono(&mut harmonizer, &silence, 240);
        assert!(output.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn extreme_and_non_finite_inputs_stay_finite_and_bounded() {
        let mut harmonizer = make_harmonizer(INTERVAL_DEMON_CHOIR, 1.0, 0.8, 1);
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
        .take(4_800)
        .collect();
        let output = run_mono(&mut harmonizer, &input, 240);
        assert!(output.iter().all(|s| s.is_finite() && s.abs() <= 32.0));
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut harmonizer = make_harmonizer(INTERVAL_FIFTH_UP, 0.2, 0.2, 1);
        let params = harmonizer.params();
        let input = sine(200.0, 0.5, 9_600);
        let mut output = run_mono(&mut harmonizer, &input[..4_800], 120);
        params.mix.set(0.9);
        params.stereo_width.set(1.0);
        params.interval.set(INTERVAL_ANGEL_CHOIR);
        output.extend(run_mono(&mut harmonizer, &input[4_800..], 120));

        let max_step = output[3_000..]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.25, "largest step was {max_step}");
    }
}
