//! Bitcrusher combining bit-depth and sample-rate reduction (task 4.3).
//!
//! [`Bitcrusher`] applies zero-order-hold downsampling followed by uniform
//! mid-tread quantization, producing lo-fi, retro digital and robotic textures
//! (especially when paired with [`super::ring_mod::RingModulator`]).
//!
//! # Signal flow
//!
//! ```text
//! input ─┬──────────────────────────────────────────┬─► (mix) ─► output
//!        └─► [sample & hold] ─► [bit quantize] ─────┘
//! ```
//!
//! * **Latency:** `0` frames.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).
//! * **Click-free:** `bit_depth`, `sample_rate_hz` and `mix` glide linearly
//!   over [`SMOOTHING_SECONDS`].

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Lowest bit depth (`1.0` bit, three mid-tread levels: `-1`, `0`, `+1`).
pub const BIT_DEPTH_MIN: f32 = 1.0;
/// Highest bit depth (`24.0` bits).
pub const BIT_DEPTH_MAX: f32 = 24.0;
/// Default bit depth.
pub const BIT_DEPTH_DEFAULT: f32 = 8.0;
/// Lowest effective sample rate, in hertz.
pub const SAMPLE_RATE_MIN_HZ: f32 = 500.0;
/// Highest effective sample rate, in hertz (clamped to the host rate).
pub const SAMPLE_RATE_MAX_HZ: f32 = 192_000.0;
/// Default effective sample rate, in hertz.
pub const SAMPLE_RATE_DEFAULT_HZ: f32 = 8_000.0;
/// Default dry/wet mix (`0.0` = dry, `1.0` = fully crushed).
pub const DEFAULT_MIX: f32 = 1.0;
/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_HOST_SAMPLE_RATE_HZ: f32 = 48_000.0;
const INPUT_LIMIT: f32 = 1_000.0;

/// Lock-free parameters for [`Bitcrusher`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct BitcrusherParams {
    /// Target bit resolution (`BIT_DEPTH_MIN..=BIT_DEPTH_MAX`).
    pub bit_depth: FloatParam,
    /// Target sample-and-hold rate in hertz (`SAMPLE_RATE_MIN_HZ..=SAMPLE_RATE_MAX_HZ`).
    pub sample_rate_hz: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl BitcrusherParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            bit_depth: FloatParam::new(BIT_DEPTH_DEFAULT, BIT_DEPTH_MIN, BIT_DEPTH_MAX),
            sample_rate_hz: FloatParam::new(
                SAMPLE_RATE_DEFAULT_HZ,
                SAMPLE_RATE_MIN_HZ,
                SAMPLE_RATE_MAX_HZ,
            ),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for BitcrusherParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Bit-depth and sample-rate reducer implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Bitcrusher {
    params: BitcrusherParams,
    host_sample_rate: f32,
    hold_phase: f64,
    held: [f32; MAX_CHANNELS],
    bit_depth: SmoothedValue,
    sample_rate_hz: SmoothedValue,
    mix: SmoothedValue,
}

impl Bitcrusher {
    /// Creates a bitcrusher with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(BitcrusherParams::new())
    }

    /// Creates a bitcrusher controlled by `params`. Allocates.
    pub fn with_params(params: BitcrusherParams) -> Self {
        let initial_bits = params.bit_depth.get();
        let initial_rate = params.sample_rate_hz.get();
        let initial_mix = params.mix.get();
        Self {
            params,
            host_sample_rate: DEFAULT_HOST_SAMPLE_RATE_HZ,
            hold_phase: 1.0,
            held: [0.0; MAX_CHANNELS],
            bit_depth: SmoothedValue::new(initial_bits, SMOOTHING_SECONDS),
            sample_rate_hz: SmoothedValue::new(initial_rate, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(initial_mix, SMOOTHING_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> BitcrusherParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.bit_depth.set_target(self.params.bit_depth.get());
        self.sample_rate_hz
            .set_target(self.params.sample_rate_hz.get());
        self.mix.set_target(self.params.mix.get());
    }
}

impl Default for Bitcrusher {
    fn default() -> Self {
        Self::new()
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
        DEFAULT_HOST_SAMPLE_RATE_HZ
    }
}

/// Uniform mid-tread quantization so `0.0` always maps to `0.0`.
#[inline]
fn quantize(sample: f32, bit_depth: f32) -> f32 {
    let levels = 2.0_f64.powf(f64::from(bit_depth) - 1.0);
    ((f64::from(sample) * levels).round() / levels) as f32
}

impl Processor for Bitcrusher {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.host_sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.bit_depth.prepare(self.host_sample_rate);
        self.sample_rate_hz.prepare(self.host_sample_rate);
        self.mix.prepare(self.host_sample_rate);

        self.bit_depth.set_target(self.params.bit_depth.get());
        self.sample_rate_hz
            .set_target(self.params.sample_rate_hz.get());
        self.mix.set_target(self.params.mix.get());

        self.bit_depth.snap_to_target();
        self.sample_rate_hz.snap_to_target();
        self.mix.snap_to_target();
        self.hold_phase = 1.0;
        self.held = [0.0; MAX_CHANNELS];
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.bit_depth.skip(frames);
            self.sample_rate_hz.skip(frames);
            return;
        }

        let inv_host_rate = 1.0 / f64::from(self.host_sample_rate);
        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let bits = self.bit_depth.next();
            let target_rate = self.sample_rate_hz.next();
            let mix = self.mix.next();

            let dry_left = sanitize_sample(left[frame]);
            let dry_right = if has_right {
                sanitize_sample(right[frame])
            } else {
                0.0
            };

            let ratio = (f64::from(target_rate) * inv_host_rate).clamp(0.0, 1.0);
            if ratio >= 1.0 {
                self.held[0] = dry_left;
                self.held[1] = dry_right;
                self.hold_phase = 1.0;
            } else {
                self.hold_phase += ratio;
                if self.hold_phase >= 1.0 {
                    self.hold_phase -= self.hold_phase.floor();
                    self.held[0] = dry_left;
                    self.held[1] = dry_right;
                }
            }

            if mix == 0.0 {
                continue;
            }

            let wet_left = quantize(self.held[0], bits);
            left[frame] = if mix >= 1.0 {
                wet_left
            } else {
                dry_left * (1.0 - mix) + wet_left * mix
            };

            if let Some(right_sample) = right.get_mut(frame) {
                let wet_right = quantize(self.held[1], bits);
                *right_sample = if mix >= 1.0 {
                    wet_right
                } else {
                    dry_right * (1.0 - mix) + wet_right * mix
                };
            }
        }
    }

    fn reset(&mut self) {
        self.hold_phase = 1.0;
        self.held = [0.0; MAX_CHANNELS];
        self.bit_depth.snap_to_target();
        self.sample_rate_hz.snap_to_target();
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

    fn make_crusher(bits: f32, rate_hz: f32, mix: f32, channels: usize) -> Bitcrusher {
        let params = BitcrusherParams::new();
        params.bit_depth.set(bits);
        params.sample_rate_hz.set(rate_hz);
        params.mix.set(mix);
        let mut processor = Bitcrusher::with_params(params);
        processor.prepare(&ProcessSpec { channels, ..SPEC });
        processor
    }

    fn run_mono(processor: &mut Bitcrusher, input: &[f32], block_size: usize) -> Vec<f32> {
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
        let mut processor = make_crusher(2.0, 1_000.0, 0.0, 1);
        assert_eq!(processor.latency_frames(), 0);
        let mut input = sine(440.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut processor, &input, 100);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn bit_depth_reduction_quantizes_to_expected_grid() {
        // 2 bits -> half-levels = 2 -> step size = 0.5
        let mut processor = make_crusher(2.0, SAMPLE_RATE_HZ, 1.0, 1);
        let input = sine(300.0, 0.99, 1_000);
        let output = run_mono(&mut processor, &input, 200);
        for &sample in &output {
            let scaled = sample * 2.0;
            assert!(
                (scaled - scaled.round()).abs() < 1e-6,
                "sample {sample} not on 2-bit grid"
            );
        }
        assert!(output.contains(&0.5));
        assert!(output.contains(&-0.5));
    }

    #[test]
    fn sample_rate_reduction_holds_samples() {
        // 48 kHz -> 4.8 kHz = hold 10 frames per step.
        let mut processor = make_crusher(24.0, 4_800.0, 1.0, 1);
        let input: Vec<f32> = (0..100).map(|i| i as f32 / 100.0).collect();
        let output = run_mono(&mut processor, &input, 50);

        for chunk in output.chunks(10) {
            let first = chunk[0];
            assert!(
                chunk.iter().all(|&s| (s - first).abs() < 1e-6),
                "expected held constant step, got {chunk:?}"
            );
        }
    }

    #[test]
    fn silence_in_gives_silence_out() {
        let mut processor = make_crusher(4.0, 2_000.0, 1.0, 1);
        let silence = vec![0.0; 1_000];
        let output = run_mono(&mut processor, &silence, 250);
        assert!(output.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut processor = make_crusher(BIT_DEPTH_MIN, SAMPLE_RATE_MIN_HZ, 1.0, 1);
        let input = vec![
            1.0,
            -1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1.0e20,
            -1.0e20,
        ];
        let output = run_mono(&mut processor, &input, 7);
        assert!(
            output
                .iter()
                .all(|s| s.is_finite() && s.abs() <= INPUT_LIMIT)
        );
    }

    #[test]
    fn stereo_channels_stay_independent_for_held_values() {
        let mut mono = make_crusher(6.0, 6_000.0, 1.0, 1);
        let mut stereo = make_crusher(6.0, 6_000.0, 1.0, 2);
        let signal = sine(350.0, 0.7, 480);

        let mut mono_buf = AudioBuffer::new(1, 480);
        mono_buf.channel_mut(0).copy_from_slice(&signal);
        mono.process(&mut mono_buf);

        let mut stereo_buf = AudioBuffer::new(2, 480);
        stereo_buf.channel_mut(0).copy_from_slice(&signal);
        for (dst, &s) in stereo_buf.channel_mut(1).iter_mut().zip(&signal) {
            *dst = -s * 0.5;
        }
        stereo.process(&mut stereo_buf);

        assert_eq!(stereo_buf.channel(0), mono_buf.channel(0));
        assert!(stereo_buf.channel(1).iter().any(|&s| s.abs() > 0.1));
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(500.0, 0.6, 2_000);
        let reference = run_mono(&mut make_crusher(5.0, 7_500.0, 0.8, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_crusher(5.0, 7_500.0, 0.8, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut processor = make_crusher(24.0, SAMPLE_RATE_HZ, 0.0, 1);
        let params = processor.params();
        let input = sine(180.0, 0.5, 4_000);
        let mut output = run_mono(&mut processor, &input[..1_000], 100);
        params.mix.set(1.0);
        params.bit_depth.set(4.0);
        params.sample_rate_hz.set(6_000.0);
        output.extend(run_mono(&mut processor, &input[1_000..], 100));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.2, "largest step was {max_step}");
    }
}
