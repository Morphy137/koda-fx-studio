//! Ring modulator for robotic and Dalek-style voice effects (task 4.3).
//!
//! [`RingModulator`] multiplies the input signal by an internal sinusoidal
//! carrier oscillator, producing sum and difference frequencies (`|f_in ± f_c|`)
//! while suppressing the original pitch.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬─────────────────────────────┬─► (mix) ─► output
//!        └─► × sin(2π · f_c · t) ──────┘
//! ```
//!
//! * **Latency:** `0` frames.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).
//! * **Click-free:** `carrier_hz` and `mix` glide linearly over
//!   [`SMOOTHING_SECONDS`].

use std::f64::consts::TAU;

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Lowest carrier frequency, in hertz.
pub const CARRIER_MIN_HZ: f32 = 10.0;
/// Highest carrier frequency, in hertz.
pub const CARRIER_MAX_HZ: f32 = 2_000.0;
/// Default carrier frequency, in hertz (classic robot/Dalek range).
pub const CARRIER_DEFAULT_HZ: f32 = 50.0;
/// Default dry/wet mix (`0.0` = dry, `1.0` = fully modulated).
pub const DEFAULT_MIX: f32 = 1.0;
/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const INPUT_LIMIT: f32 = 1_000.0;

/// Lock-free parameters for [`RingModulator`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct RingModParams {
    /// Carrier oscillator frequency in hertz (`CARRIER_MIN_HZ..=CARRIER_MAX_HZ`).
    pub carrier_hz: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl RingModParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            carrier_hz: FloatParam::new(CARRIER_DEFAULT_HZ, CARRIER_MIN_HZ, CARRIER_MAX_HZ),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for RingModParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Sinusoidal ring modulator implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct RingModulator {
    params: RingModParams,
    sample_rate: f32,
    phase: f64,
    carrier_hz: SmoothedValue,
    mix: SmoothedValue,
}

impl RingModulator {
    /// Creates a ring modulator with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(RingModParams::new())
    }

    /// Creates a ring modulator controlled by `params`. Allocates.
    pub fn with_params(params: RingModParams) -> Self {
        let initial_carrier = params.carrier_hz.get();
        let initial_mix = params.mix.get();
        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            phase: 0.0,
            carrier_hz: SmoothedValue::new(initial_carrier, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(initial_mix, SMOOTHING_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> RingModParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.carrier_hz.set_target(self.params.carrier_hz.get());
        self.mix.set_target(self.params.mix.get());
    }
}

impl Default for RingModulator {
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

impl Processor for RingModulator {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.carrier_hz.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);
        self.carrier_hz.set_target(self.params.carrier_hz.get());
        self.mix.set_target(self.params.mix.get());
        self.carrier_hz.snap_to_target();
        self.mix.snap_to_target();
        self.phase = 0.0;
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.carrier_hz.skip(frames);
            return;
        }

        let inv_sample_rate = 1.0 / f64::from(self.sample_rate);
        let (left, right) = buffer.split_stereo_mut();
        for (frame, left_sample) in left.iter_mut().enumerate().take(frames) {
            let carrier_hz = self.carrier_hz.next();
            let mix = self.mix.next();
            let carrier = (self.phase * TAU).sin() as f32;

            self.phase += f64::from(carrier_hz) * inv_sample_rate;
            if self.phase >= 1.0 {
                self.phase -= self.phase.floor();
            }

            if mix == 0.0 {
                continue;
            }

            let dry_left = sanitize_sample(*left_sample);
            let wet_left = dry_left * carrier;
            *left_sample = if mix >= 1.0 {
                wet_left
            } else {
                dry_left * (1.0 - mix) + wet_left * mix
            };

            if let Some(right_sample) = right.get_mut(frame) {
                let dry_right = sanitize_sample(*right_sample);
                let wet_right = dry_right * carrier;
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
        self.carrier_hz.snap_to_target();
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

    fn make_ring_mod(carrier_hz: f32, mix: f32, channels: usize) -> RingModulator {
        let params = RingModParams::new();
        params.carrier_hz.set(carrier_hz);
        params.mix.set(mix);
        let mut processor = RingModulator::with_params(params);
        processor.prepare(&ProcessSpec { channels, ..SPEC });
        processor
    }

    fn run_mono(processor: &mut RingModulator, input: &[f32], block_size: usize) -> Vec<f32> {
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

    fn tone_amplitude(signal: &[f32], frequency_hz: f32) -> f32 {
        let mut real = 0.0_f64;
        let mut imag = 0.0_f64;
        for (i, &s) in signal.iter().enumerate() {
            let phase = TAU * f64::from(frequency_hz) * i as f64 / f64::from(SAMPLE_RATE_HZ);
            real += f64::from(s) * phase.cos();
            imag += f64::from(s) * phase.sin();
        }
        (2.0 * real.hypot(imag) / signal.len() as f64) as f32
    }

    #[test]
    fn mix_zero_is_bit_exact_bypass() {
        let mut processor = make_ring_mod(120.0, 0.0, 1);
        assert_eq!(processor.latency_frames(), 0);
        let mut input = sine(440.0, 0.7, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut processor, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn produces_sum_and_difference_frequencies() {
        let mut processor = make_ring_mod(250.0, 1.0, 1);
        let input = sine(1_000.0, 1.0, 4_800);
        let output = run_mono(&mut processor, &input, 480);

        let diff_amp = tone_amplitude(&output, 750.0);
        let sum_amp = tone_amplitude(&output, 1_250.0);
        let carrier_leak = tone_amplitude(&output, 250.0);
        let input_leak = tone_amplitude(&output, 1_000.0);

        assert!(
            (diff_amp - 0.5).abs() < 0.01,
            "expected ~0.5 at 750 Hz, got {diff_amp}"
        );
        assert!(
            (sum_amp - 0.5).abs() < 0.01,
            "expected ~0.5 at 1250 Hz, got {sum_amp}"
        );
        assert!(
            carrier_leak < 1e-4,
            "unexpected carrier leak: {carrier_leak}"
        );
        assert!(input_leak < 1e-4, "unexpected input leak: {input_leak}");
    }

    #[test]
    fn silence_in_gives_silence_out() {
        let mut processor = make_ring_mod(80.0, 1.0, 1);
        run_mono(&mut processor, &sine(500.0, 0.8, 1_000), 240);
        let silence = vec![0.0; 2_000];
        let output = run_mono(&mut processor, &silence, 240);
        assert!(output.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut processor = make_ring_mod(CARRIER_MAX_HZ, 1.0, 1);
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
        let mut mono = make_ring_mod(90.0, 1.0, 1);
        let mut stereo = make_ring_mod(90.0, 1.0, 2);
        let signal = sine(440.0, 0.5, 480);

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
        let input = sine(600.0, 0.6, 2_000);
        let reference = run_mono(&mut make_ring_mod(75.0, 0.7, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_ring_mod(75.0, 0.7, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut processor = make_ring_mod(30.0, 0.0, 1);
        let params = processor.params();
        let input = sine(200.0, 0.5, 4_000);
        let mut output = run_mono(&mut processor, &input[..1_000], 100);
        params.mix.set(1.0);
        params.carrier_hz.set(300.0);
        output.extend(run_mono(&mut processor, &input[1_000..], 100));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.06, "largest step was {max_step}");
    }
}
