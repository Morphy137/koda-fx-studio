//! Rhythmic amplitude modulation / desk-fan voice effect.
//!
//! [`Tremolo`] modulates the voice amplitude with a low-frequency oscillator
//! that morphs between a smoothed soft-square chop (`shape = 0.0`, classic
//! speaking-into-a-desk-fan effect) and a smooth sinusoidal tremolo/shiver
//! (`shape = 1.0`).
//!
//! # Signal flow
//!
//! ```text
//! input ─┬────────────────────────────────────────┬─► (mix) ─► output
//!        └─► × [1 - depth · (1 - LFO(shape))] ────┘
//! ```
//!
//! * **Latency:** `0` frames.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).
//! * **Click-free:** `shape`, `rate_hz`, `depth` and `mix` glide linearly over
//!   [`SMOOTHING_SECONDS`].

use std::f64::consts::TAU;

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Minimum LFO wave shape (`0.0` = desk-fan soft-square chop).
pub const SHAPE_MIN: f32 = 0.0;
/// Maximum LFO wave shape (`1.0` = smooth sine tremolo).
pub const SHAPE_MAX: f32 = 1.0;
/// Default LFO wave shape (`0.0` = fan).
pub const SHAPE_DEFAULT: f32 = 0.0;
/// Lowest modulation rate, in hertz.
pub const RATE_MIN_HZ: f32 = 2.0;
/// Highest modulation rate, in hertz.
pub const RATE_MAX_HZ: f32 = 25.0;
/// Default modulation rate, in hertz.
pub const RATE_DEFAULT_HZ: f32 = 11.0;
/// Minimum modulation depth (`0.0` = unity gain).
pub const DEPTH_MIN: f32 = 0.0;
/// Maximum modulation depth (`1.0` = full chop to silence at LFO trough).
pub const DEPTH_MAX: f32 = 1.0;
/// Default modulation depth.
pub const DEPTH_DEFAULT: f32 = 0.85;
/// Default dry/wet mix (`0.0` = dry, `1.0` = fully modulated).
pub const DEFAULT_MIX: f32 = 1.0;
/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const INPUT_LIMIT: f32 = 1_000.0;
const FAN_SHARPNESS: f32 = 4.0;

/// Lock-free parameters for [`Tremolo`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct TremoloParams {
    /// Waveform shape (`0.0` = fan soft-square, `1.0` = sine).
    pub shape: FloatParam,
    /// Modulation rate in hertz (`RATE_MIN_HZ..=RATE_MAX_HZ`).
    pub rate_hz: FloatParam,
    /// Modulation depth (`DEPTH_MIN..=DEPTH_MAX`).
    pub depth: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl TremoloParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            shape: FloatParam::new(SHAPE_DEFAULT, SHAPE_MIN, SHAPE_MAX),
            rate_hz: FloatParam::new(RATE_DEFAULT_HZ, RATE_MIN_HZ, RATE_MAX_HZ),
            depth: FloatParam::new(DEPTH_DEFAULT, DEPTH_MIN, DEPTH_MAX),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for TremoloParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Fan-chop and sinusoidal tremolo processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Tremolo {
    params: TremoloParams,
    sample_rate: f32,
    phase: f64,
    shape: SmoothedValue,
    rate_hz: SmoothedValue,
    depth: SmoothedValue,
    mix: SmoothedValue,
}

impl Tremolo {
    /// Creates a tremolo effect with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(TremoloParams::new())
    }

    /// Creates a tremolo effect controlled by `params`. Allocates.
    pub fn with_params(params: TremoloParams) -> Self {
        let initial_shape = params.shape.get();
        let initial_rate = params.rate_hz.get();
        let initial_depth = params.depth.get();
        let initial_mix = params.mix.get();
        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            phase: 0.0,
            shape: SmoothedValue::new(initial_shape, SMOOTHING_SECONDS),
            rate_hz: SmoothedValue::new(initial_rate, SMOOTHING_SECONDS),
            depth: SmoothedValue::new(initial_depth, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(initial_mix, SMOOTHING_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> TremoloParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.shape.set_target(self.params.shape.get());
        self.rate_hz.set_target(self.params.rate_hz.get());
        self.depth.set_target(self.params.depth.get());
        self.mix.set_target(self.params.mix.get());
    }
}

impl Default for Tremolo {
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
        DEFAULT_SAMPLE_RATE_HZ
    }
}

/// Evaluates the unipolar LFO in `0.0..=1.0` for `phase` in `0.0..1.0` and
/// `shape` in `0.0..=1.0` (`0.0` = smoothed soft-square fan chop, `1.0` = sine).
#[inline]
fn evaluate_lfo(phase: f64, shape: f32) -> f32 {
    let sine_bipolar = (phase * TAU).sin() as f32;
    let fan_bipolar = (sine_bipolar * FAN_SHARPNESS).tanh() / FAN_SHARPNESS.tanh();
    let shape = shape.clamp(0.0, 1.0);
    let bipolar = fan_bipolar + (sine_bipolar - fan_bipolar) * shape;
    (0.5 * (1.0 + bipolar)).clamp(0.0, 1.0)
}

impl Processor for Tremolo {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.shape.prepare(self.sample_rate);
        self.rate_hz.prepare(self.sample_rate);
        self.depth.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.follow_parameters();
        self.shape.snap_to_target();
        self.rate_hz.snap_to_target();
        self.depth.snap_to_target();
        self.mix.snap_to_target();
        self.phase = 0.0;
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.shape.skip(frames);
            self.rate_hz.skip(frames);
            self.depth.skip(frames);
            return;
        }

        let inv_sample_rate = 1.0 / f64::from(self.sample_rate);
        let (left, right) = buffer.split_stereo_mut();
        for (frame, left_sample) in left.iter_mut().enumerate().take(frames) {
            let shape = self.shape.next();
            let rate_hz = self.rate_hz.next();
            let depth = self.depth.next().clamp(DEPTH_MIN, DEPTH_MAX);
            let mix = self.mix.next();

            let lfo = evaluate_lfo(self.phase, shape);
            let gain = 1.0 - depth * (1.0 - lfo);

            self.phase += f64::from(rate_hz) * inv_sample_rate;
            if self.phase >= 1.0 {
                self.phase -= self.phase.floor();
            }

            if mix == 0.0 {
                continue;
            }

            let dry_left = sanitize_sample(*left_sample);
            let wet_left = dry_left * gain;
            *left_sample = if mix >= 1.0 {
                wet_left
            } else {
                dry_left * (1.0 - mix) + wet_left * mix
            };

            if let Some(right_sample) = right.get_mut(frame) {
                let dry_right = sanitize_sample(*right_sample);
                let wet_right = dry_right * gain;
                *right_sample = if mix >= 1.0 {
                    wet_right
                } else {
                    dry_right * (1.0 - mix) + wet_right * mix
                };
            }
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.shape.snap_to_target();
        self.rate_hz.snap_to_target();
        self.depth.snap_to_target();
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

    fn make_tremolo(shape: f32, rate_hz: f32, depth: f32, mix: f32, channels: usize) -> Tremolo {
        let params = TremoloParams::new();
        params.shape.set(shape);
        params.rate_hz.set(rate_hz);
        params.depth.set(depth);
        params.mix.set(mix);
        let mut processor = Tremolo::with_params(params);
        processor.prepare(&ProcessSpec { channels, ..SPEC });
        processor
    }

    fn run_mono(processor: &mut Tremolo, input: &[f32], block_size: usize) -> Vec<f32> {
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
        let mut processor = make_tremolo(0.0, 12.0, 1.0, 0.0, 1);
        assert_eq!(processor.latency_frames(), 0);
        let mut input = sine(440.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut processor, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn fan_and_sine_shapes_modulate_amplitude_differently() {
        let dc_input = vec![1.0_f32; 4_800];
        let mut fan = make_tremolo(0.0, 10.0, 1.0, 1.0, 1);
        let mut smooth_sine = make_tremolo(1.0, 10.0, 1.0, 1.0, 1);

        let fan_out = run_mono(&mut fan, &dc_input, 240);
        let sine_out = run_mono(&mut smooth_sine, &dc_input, 240);

        // Both sweep between ~0.0 and ~1.0 at depth = 1.0.
        let fan_min = fan_out.iter().copied().fold(f32::INFINITY, f32::min);
        let fan_max = fan_out.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let sine_min = sine_out.iter().copied().fold(f32::INFINITY, f32::min);
        let sine_max = sine_out.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(fan_min < 0.01 && fan_max > 0.99);
        assert!(sine_min < 0.01 && sine_max > 0.99);

        // Fan spends significantly more frames near the extremes (<0.1 or >0.9) than sine.
        let count_extremes = |s: &[f32]| s.iter().filter(|&&v| !(0.1..=0.9).contains(&v)).count();
        assert!(
            count_extremes(&fan_out) > count_extremes(&sine_out) + 1_000,
            "fan should spend more time near on/off rails than sine"
        );
    }

    #[test]
    fn depth_zero_passes_signal_at_unity_gain() {
        let mut processor = make_tremolo(0.0, 15.0, 0.0, 1.0, 1);
        let input = sine(330.0, 0.75, 1_200);
        let output = run_mono(&mut processor, &input, 200);
        for (o, i) in output.iter().zip(&input) {
            assert!((o - i).abs() < 1e-6);
        }
    }

    #[test]
    fn silence_in_gives_silence_out() {
        let mut processor = make_tremolo(0.0, 11.0, 0.85, 1.0, 1);
        run_mono(&mut processor, &sine(400.0, 0.7, 960), 240);
        let silence = vec![0.0_f32; 2_000];
        let output = run_mono(&mut processor, &silence, 240);
        assert!(output.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut processor = make_tremolo(0.5, RATE_MAX_HZ, DEPTH_MAX, 1.0, 1);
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
    fn stereo_processes_both_channels_coherently() {
        let mut mono = make_tremolo(0.2, 8.0, 0.9, 1.0, 1);
        let mut stereo = make_tremolo(0.2, 8.0, 0.9, 1.0, 2);
        let signal = sine(440.0, 0.6, 480);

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
        for (&l, &r) in stereo_buf
            .channel(0)
            .iter()
            .zip(stereo_buf.channel(1).iter())
        {
            assert!((r + 0.5 * l).abs() < 1e-6);
        }
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(520.0, 0.6, 2_000);
        let reference = run_mono(&mut make_tremolo(0.3, 9.5, 0.8, 0.75, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_tremolo(0.3, 9.5, 0.8, 0.75, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut processor = make_tremolo(0.0, 5.0, 0.5, 0.0, 1);
        let params = processor.params();
        let input = sine(200.0, 0.5, 4_000);
        let mut output = run_mono(&mut processor, &input[..1_000], 100);
        params.mix.set(1.0);
        params.shape.set(1.0);
        params.rate_hz.set(20.0);
        params.depth.set(1.0);
        output.extend(run_mono(&mut processor, &input[1_000..], 100));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.06, "largest step was {max_step}");
    }
}
