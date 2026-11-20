//! Multi-voice chorus and unison doubler effect.
//!
//! [`Chorus`] thickens the voice using 2 to 4 quadrature-LFO modulated
//! fractional delay taps with cubic Hermite interpolation and stereo spread.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬──────────────────────────────────────────────────────┬─► (mix) ─► output
//!        └─► [delay line] ─► [2..4 quadrature LFO taps + pan] ──┘
//! ```
//!
//! * **Latency:** `0` frames (dry audio passes straight through).
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass) while the delay lines continue tracking the
//!   input so ramping `mix` up never reads stale silence.
//! * **Click-free:** `voices`, `depth_ms`, `rate_hz` and `mix` glide linearly
//!   over [`SMOOTHING_SECONDS`].

use std::f64::consts::TAU;

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Minimum number of chorus voices.
pub const VOICES_MIN: f32 = 2.0;
/// Maximum number of chorus voices.
pub const VOICES_MAX: f32 = 4.0;
/// Default number of chorus voices.
pub const VOICES_DEFAULT: f32 = 3.0;
/// Shortest modulation depth (peak-to-peak excursion), in milliseconds.
pub const DEPTH_MIN_MS: f32 = 0.5;
/// Longest modulation depth (peak-to-peak excursion), in milliseconds.
pub const DEPTH_MAX_MS: f32 = 12.0;
/// Default modulation depth, in milliseconds.
pub const DEPTH_DEFAULT_MS: f32 = 4.0;
/// Slowest LFO rate, in hertz.
pub const RATE_MIN_HZ: f32 = 0.1;
/// Fastest LFO rate, in hertz.
pub const RATE_MAX_HZ: f32 = 5.0;
/// Default LFO rate, in hertz.
pub const RATE_DEFAULT_HZ: f32 = 0.8;
/// Default dry/wet mix (`0.0` = dry, `1.0` = chorus only).
pub const DEFAULT_MIX: f32 = 0.5;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const MAX_VOICES: usize = 4;
const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;
const MAX_TOTAL_DELAY_MS: f32 = 36.0;
const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;

/// Staggered base centre delays per voice (in milliseconds) so voices never
/// collapse onto identical delay times.
const VOICE_BASE_DELAY_MS: [f32; MAX_VOICES] = [6.5, 10.0, 14.0, 18.0];
/// Quadrature LFO phase offsets in cycles (`0°`, `90°`, `180°`, `270°`).
const VOICE_PHASE_OFFSETS: [f64; MAX_VOICES] = [0.0, 0.25, 0.50, 0.75];
/// Stereo pan positions (`-1.0` = left, `+1.0` = right) for each chorus voice.
const VOICE_STEREO_PAN: [f32; MAX_VOICES] = [-0.75, 0.75, -0.35, 0.35];

/// Lock-free parameters for [`Chorus`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct ChorusParams {
    /// Active chorus voice count (`VOICES_MIN..=VOICES_MAX`, default `3.0`).
    pub voices: FloatParam,
    /// Modulation depth in milliseconds (`DEPTH_MIN_MS..=DEPTH_MAX_MS`, default `4.0`).
    pub depth_ms: FloatParam,
    /// LFO modulation rate in hertz (`RATE_MIN_HZ..=RATE_MAX_HZ`, default `0.8`).
    pub rate_hz: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`, default `0.5`).
    pub mix: FloatParam,
}

impl ChorusParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            voices: FloatParam::new(VOICES_DEFAULT, VOICES_MIN, VOICES_MAX),
            depth_ms: FloatParam::new(DEPTH_DEFAULT_MS, DEPTH_MIN_MS, DEPTH_MAX_MS),
            rate_hz: FloatParam::new(RATE_DEFAULT_HZ, RATE_MIN_HZ, RATE_MAX_HZ),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for ChorusParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Circular fractional delay line with 4-point cubic Hermite interpolation.
#[derive(Debug, Clone)]
struct FractionalDelayLine {
    samples: Vec<f32>,
    mask: usize,
    max_delay_frames: usize,
    write_pos: usize,
}

impl FractionalDelayLine {
    fn new(sample_rate: f32) -> Self {
        let max_delay_frames =
            ((MAX_TOTAL_DELAY_MS * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize).max(4);
        // +4 frames headroom for 4-point cubic Hermite interpolation.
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

    /// Reads an interpolated sample `delay_frames` before the most recently
    /// pushed sample (`write_pos - 1`).
    #[inline]
    fn read_cubic(&self, delay_frames: f32) -> f32 {
        let clamped = delay_frames.clamp(1.0, (self.max_delay_frames - 2) as f32);
        let int_delay = clamped.floor() as usize;
        let frac = clamped - int_delay as f32;

        // `write_pos` points to the next slot to be written, so `write_pos - 1`
        // is 0 frames of delay, and `write_pos - 1 - int_delay` is `int_delay`.
        let latest = self.write_pos.wrapping_sub(1);
        let idx_m1 = latest.wrapping_sub(int_delay.saturating_sub(1)) & self.mask;
        let idx_0 = latest.wrapping_sub(int_delay) & self.mask;
        let idx_1 = latest.wrapping_sub(int_delay + 1) & self.mask;
        let idx_2 = latest.wrapping_sub(int_delay + 2) & self.mask;

        let ym1 = self.samples[idx_m1];
        let y0 = self.samples[idx_0];
        let y1 = self.samples[idx_1];
        let y2 = self.samples[idx_2];

        let c0 = y0;
        let c1 = 0.5 * (y1 - ym1);
        let c2 = ym1 - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
        let c3 = 0.5 * (y2 - ym1) + 1.5 * (y0 - y1);

        flush_denormal(((c3 * frac + c2) * frac + c1) * frac + c0)
    }

    #[inline]
    fn push(&mut self, sample: f32) {
        self.samples[self.write_pos] = flush_denormal(sample);
        self.write_pos = (self.write_pos + 1) & self.mask;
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

/// Multi-voice chorus and unison doubler processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Chorus {
    params: ChorusParams,
    sample_rate: f32,
    lines: [FractionalDelayLine; MAX_CHANNELS],
    lfo_phase: f64,
    voices: SmoothedValue,
    depth_ms: SmoothedValue,
    rate_hz: SmoothedValue,
    mix: SmoothedValue,
}

impl Chorus {
    /// Creates a chorus with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(ChorusParams::new())
    }

    /// Creates a chorus controlled by `params`. Allocates.
    pub fn with_params(params: ChorusParams) -> Self {
        let initial_voices = params.voices.get().clamp(VOICES_MIN, VOICES_MAX);
        let initial_depth = params.depth_ms.get().clamp(DEPTH_MIN_MS, DEPTH_MAX_MS);
        let initial_rate = params.rate_hz.get().clamp(RATE_MIN_HZ, RATE_MAX_HZ);
        let initial_mix = params.mix.get().clamp(0.0, 1.0);

        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            lines: [
                FractionalDelayLine::new(DEFAULT_SAMPLE_RATE_HZ),
                FractionalDelayLine::new(DEFAULT_SAMPLE_RATE_HZ),
            ],
            lfo_phase: 0.0,
            voices: SmoothedValue::new(initial_voices, SMOOTHING_SECONDS),
            depth_ms: SmoothedValue::new(initial_depth, SMOOTHING_SECONDS),
            rate_hz: SmoothedValue::new(initial_rate, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(initial_mix, SMOOTHING_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> ChorusParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.voices
            .set_target(self.params.voices.get().clamp(VOICES_MIN, VOICES_MAX));
        self.depth_ms
            .set_target(self.params.depth_ms.get().clamp(DEPTH_MIN_MS, DEPTH_MAX_MS));
        self.rate_hz
            .set_target(self.params.rate_hz.get().clamp(RATE_MIN_HZ, RATE_MAX_HZ));
        self.mix.set_target(self.params.mix.get().clamp(0.0, 1.0));
    }
}

impl Default for Chorus {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Chorus {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.lines = [
            FractionalDelayLine::new(self.sample_rate),
            FractionalDelayLine::new(self.sample_rate),
        ];

        self.voices.prepare(self.sample_rate);
        self.depth_ms.prepare(self.sample_rate);
        self.rate_hz.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.follow_parameters();
        self.voices.snap_to_target();
        self.depth_ms.snap_to_target();
        self.rate_hz.snap_to_target();
        self.mix.snap_to_target();
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        let frames_per_ms = self.sample_rate / MILLISECONDS_PER_SECOND;
        let inv_sample_rate = 1.0 / f64::from(self.sample_rate);
        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let voice_count = self.voices.next();
            let depth_ms = self.depth_ms.next();
            let rate_hz = self.rate_hz.next();
            let mix = self.mix.next();

            let dry_left = sanitize_sample(left[frame]);
            self.lines[0].push(dry_left);

            let dry_right = if has_right {
                let s = sanitize_sample(right[frame]);
                self.lines[1].push(s);
                s
            } else {
                0.0
            };

            let phase = self.lfo_phase;
            self.lfo_phase += f64::from(rate_hz) * inv_sample_rate;
            if self.lfo_phase >= 1.0 {
                self.lfo_phase -= self.lfo_phase.floor();
            }

            if mix <= 0.0 {
                continue;
            }

            let half_depth_ms = 0.5 * depth_ms;

            if has_right {
                let mut sum_l = 0.0_f32;
                let mut sum_r = 0.0_f32;
                let mut weight_energy_l = 0.0_f32;
                let mut weight_energy_r = 0.0_f32;

                for v in 0..MAX_VOICES {
                    let voice_weight = (voice_count - v as f32).clamp(0.0, 1.0);
                    if voice_weight <= 0.0 {
                        continue;
                    }

                    let phase_l = (phase + VOICE_PHASE_OFFSETS[v]).fract();
                    // Right channel taps are offset by 90 degrees (quadrature)
                    // relative to Left taps for natural stereo width.
                    let phase_r = (phase_l + 0.25).fract();

                    let mod_l = (TAU * phase_l).sin() as f32;
                    let mod_r = (TAU * phase_r).sin() as f32;

                    let delay_l_frames =
                        (VOICE_BASE_DELAY_MS[v] + half_depth_ms * (1.0 + mod_l)) * frames_per_ms;
                    let delay_r_frames =
                        (VOICE_BASE_DELAY_MS[v] + half_depth_ms * (1.0 + mod_r)) * frames_per_ms;

                    let tap_l = self.lines[0].read_cubic(delay_l_frames);
                    let tap_r = self.lines[1].read_cubic(delay_r_frames);

                    let pan = VOICE_STEREO_PAN[v];
                    let pan_l = (0.5 * (1.0 - pan)).sqrt() * voice_weight;
                    let pan_r = (0.5 * (1.0 + pan)).sqrt() * voice_weight;

                    sum_l += tap_l * pan_l + tap_r * (pan_r * 0.35);
                    sum_r += tap_r * pan_r + tap_l * (pan_l * 0.35);
                    weight_energy_l += pan_l * pan_l + (pan_r * 0.35).powi(2);
                    weight_energy_r += pan_r * pan_r + (pan_l * 0.35).powi(2);
                }

                let wet_left = sum_l / weight_energy_l.sqrt().max(1.0e-6);
                let wet_right = sum_r / weight_energy_r.sqrt().max(1.0e-6);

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
                let mut sum = 0.0_f32;
                let mut weight_energy = 0.0_f32;

                for v in 0..MAX_VOICES {
                    let voice_weight = (voice_count - v as f32).clamp(0.0, 1.0);
                    if voice_weight <= 0.0 {
                        continue;
                    }
                    let voice_phase = (phase + VOICE_PHASE_OFFSETS[v]).fract();
                    let lfo = (TAU * voice_phase).sin() as f32;
                    let delay_frames =
                        (VOICE_BASE_DELAY_MS[v] + half_depth_ms * (1.0 + lfo)) * frames_per_ms;
                    let tap = self.lines[0].read_cubic(delay_frames);
                    sum += tap * voice_weight;
                    weight_energy += voice_weight * voice_weight;
                }

                let wet = sum / weight_energy.sqrt().max(1.0e-6);
                left[frame] = if mix >= 1.0 {
                    wet
                } else {
                    dry_left * (1.0 - mix) + wet * mix
                };
            }
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.reset();
        }
        self.lfo_phase = 0.0;
        self.voices.snap_to_target();
        self.depth_ms.snap_to_target();
        self.rate_hz.snap_to_target();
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

    fn make_chorus(voices: f32, depth_ms: f32, rate_hz: f32, mix: f32, channels: usize) -> Chorus {
        let params = ChorusParams::new();
        params.voices.set(voices);
        params.depth_ms.set(depth_ms);
        params.rate_hz.set(rate_hz);
        params.mix.set(mix);
        let mut chorus = Chorus::with_params(params);
        chorus.prepare(&ProcessSpec { channels, ..SPEC });
        chorus
    }

    fn run_mono(processor: &mut Chorus, input: &[f32], block_size: usize) -> Vec<f32> {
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
        let mut chorus = make_chorus(4.0, 8.0, 2.0, 0.0, 1);
        assert_eq!(chorus.latency_frames(), 0);
        let mut input = sine(440.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut chorus, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn lfo_modulated_delay_thickens_and_modulates_signal() {
        let mut chorus = make_chorus(3.0, 6.0, 1.5, 0.5, 1);
        let input = sine(330.0, 0.6, 12_000);
        let output = run_mono(&mut chorus, &input, 240);

        // After the delay line fills (~20 ms = 960 frames), wet+dry chorus must
        // differ from the dry input and have healthy energy.
        let diff_energy: f32 = output[2_000..]
            .iter()
            .zip(&input[2_000..])
            .map(|(o, i)| (o - i).powi(2))
            .sum::<f32>()
            / 10_000.0;
        assert!(
            diff_energy > 0.01,
            "chorus did not modulate signal (diff_energy={diff_energy})"
        );
    }

    #[test]
    fn voice_count_changes_the_chorus_density() {
        let input = sine(400.0, 0.6, 9_600);
        let out_2 = run_mono(&mut make_chorus(2.0, 5.0, 1.2, 1.0, 1), &input, 240);
        let out_3 = run_mono(&mut make_chorus(3.0, 5.0, 1.2, 1.0, 1), &input, 240);
        let out_4 = run_mono(&mut make_chorus(4.0, 5.0, 1.2, 1.0, 1), &input, 240);

        let diff_2_3: f32 = out_2[2_000..]
            .iter()
            .zip(&out_3[2_000..])
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / 7_600.0;
        let diff_3_4: f32 = out_3[2_000..]
            .iter()
            .zip(&out_4[2_000..])
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / 7_600.0;
        assert!(diff_2_3 > 0.02, "2 vs 3 voices diff was {diff_2_3}");
        assert!(diff_3_4 > 0.02, "3 vs 4 voices diff was {diff_3_4}");
    }

    #[test]
    fn stereo_spread_decorrelates_left_and_right_channels() {
        let mut stereo = make_chorus(4.0, 6.0, 1.2, 1.0, 2);
        let signal = sine(300.0, 0.6, 4_800);
        let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
        let mut out_l = Vec::with_capacity(signal.len());
        let mut out_r = Vec::with_capacity(signal.len());

        for chunk in signal.chunks(240) {
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            buffer.channel_mut(1).copy_from_slice(chunk);
            stereo.process(&mut buffer);
            out_l.extend_from_slice(buffer.channel(0));
            out_r.extend_from_slice(buffer.channel(1));
        }

        let lr_diff: f32 = out_l[2_000..]
            .iter()
            .zip(&out_r[2_000..])
            .map(|(l, r)| (l - r).abs())
            .sum::<f32>()
            / 2_800.0;
        assert!(
            lr_diff > 0.05,
            "expected stereo spread between L and R, got {lr_diff}"
        );
    }

    #[test]
    fn silence_in_gives_silence_out_after_tail() {
        let mut chorus = make_chorus(4.0, DEPTH_MAX_MS, 2.0, 1.0, 1);
        run_mono(&mut chorus, &sine(500.0, 0.8, 2_400), 240);
        let silence = vec![0.0_f32; 9_600];
        let output = run_mono(&mut chorus, &silence, 240);
        assert!(output.iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(output[output.len() - 1_000..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut chorus = make_chorus(VOICES_MAX, DEPTH_MAX_MS, RATE_MAX_HZ, 1.0, 1);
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
        let output = run_mono(&mut chorus, &input, 200);
        assert!(output.iter().all(|s| s.is_finite() && s.abs() <= 4_000.0));
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(440.0, 0.5, 2_000);
        let reference = run_mono(&mut make_chorus(3.0, 4.0, 0.8, 0.5, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_chorus(3.0, 4.0, 0.8, 0.5, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut chorus = make_chorus(2.0, 2.0, 0.5, 0.0, 1);
        let params = chorus.params();
        let input = sine(220.0, 0.5, 4_800);
        let mut output = run_mono(&mut chorus, &input[..1_200], 120);
        params.mix.set(0.8);
        params.voices.set(4.0);
        params.depth_ms.set(9.0);
        params.rate_hz.set(2.5);
        output.extend(run_mono(&mut chorus, &input[1_200..], 120));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.12, "largest step was {max_step}");
    }
}
