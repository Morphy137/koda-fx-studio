//! Pitch wobble and cartoon/opera vibrato via a modulated fractional delay line.
//!
//! [`Wobble`] modulates a preallocated circular delay line with either:
//! * **`drunk` (`mode = 0.0`)** — the weighted sum of 3 incommensurate slow
//!   sines (`1 : √2 - 1 : 1/π`), creating a lazy, non-repeating pitch slur; or
//! * **`vibrato` (`mode = 1.0`)** — a clean periodic sinusoid for cartoon or
//!   operatic pitch vibrato.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬───────────────────────────────────────────────┬─► (mix) ─► output
//!        └─► [fractional delay line (LFO(mode, speed))] ─┘
//! ```
//!
//! * **Latency:** `0` frames on the dry path.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).
//! * **Click-free:** `mode`, `speed_hz`, `intensity` and `mix` glide linearly
//!   over [`SMOOTHING_SECONDS`].

use std::f64::consts::{FRAC_1_PI, SQRT_2, TAU};

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Minimum mode value (`0.0` = drunk irregular wobble).
pub const MODE_MIN: f32 = 0.0;
/// Maximum mode value (`1.0` = clean periodic vibrato).
pub const MODE_MAX: f32 = 1.0;
/// Default mode value (`0.0` = drunk).
pub const MODE_DEFAULT: f32 = 0.0;
/// Lowest LFO speed, in hertz.
pub const SPEED_MIN_HZ: f32 = 0.3;
/// Highest LFO speed, in hertz.
pub const SPEED_MAX_HZ: f32 = 10.0;
/// Default LFO speed, in hertz.
pub const SPEED_DEFAULT_HZ: f32 = 1.8;
/// Minimum wobble intensity (`0.0` = no pitch modulation).
pub const INTENSITY_MIN: f32 = 0.0;
/// Maximum wobble intensity (`1.0` = full excursion).
pub const INTENSITY_MAX: f32 = 1.0;
/// Default wobble intensity.
pub const INTENSITY_DEFAULT: f32 = 0.65;
/// Default dry/wet mix (`0.0` = dry, `1.0` = full wobble).
pub const DEFAULT_MIX: f32 = 1.0;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;
const BASE_DELAY_MS: f32 = 1.5;
const DRUNK_MAX_EXCURSION_MS: f32 = 9.0;
const VIBRATO_MAX_EXCURSION_MS: f32 = 3.5;
const MAX_DELAY_MS: f32 = 24.0;
const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;

/// Incommensurate frequency ratios for the 3-sine `drunk` modulator.
const DRUNK_RATIOS: [f64; 3] = [1.0, SQRT_2 - 1.0, FRAC_1_PI];
/// Normalised weights for the 3-sine `drunk` modulator (`sum == 1.0`).
const DRUNK_WEIGHTS: [f32; 3] = [0.52, 0.31, 0.17];

/// Lock-free parameters for [`Wobble`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct WobbleParams {
    /// Modulator character (`0.0` = drunk 3-sine slur, `1.0` = periodic vibrato).
    pub mode: FloatParam,
    /// Base modulation speed in hertz (`SPEED_MIN_HZ..=SPEED_MAX_HZ`).
    pub speed_hz: FloatParam,
    /// Modulation depth (`INTENSITY_MIN..=INTENSITY_MAX`).
    pub intensity: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl WobbleParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            mode: FloatParam::new(MODE_DEFAULT, MODE_MIN, MODE_MAX),
            speed_hz: FloatParam::new(SPEED_DEFAULT_HZ, SPEED_MIN_HZ, SPEED_MAX_HZ),
            intensity: FloatParam::new(INTENSITY_DEFAULT, INTENSITY_MIN, INTENSITY_MAX),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for WobbleParams {
    fn default() -> Self {
        Self::new()
    }
}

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
            ((MAX_DELAY_MS * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize).max(4);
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

    #[inline]
    fn push(&mut self, sample: f32) {
        self.samples[self.write_pos] = flush_denormal(sample);
        self.write_pos = (self.write_pos + 1) & self.mask;
    }

    /// Reads at `delay_frames` before the most recently pushed sample (`write_pos - 1`)
    /// using 4-point cubic Hermite interpolation.
    #[inline]
    fn read_cubic(&self, delay_frames: f32) -> f32 {
        let latest = self.write_pos.wrapping_sub(1);
        let clamped = delay_frames.clamp(1.0, (self.max_delay_frames - 2) as f32);
        let int_delay = clamped.floor() as usize;
        let frac = clamped - int_delay as f32;

        let xm1 = self.samples[latest.wrapping_sub(int_delay - 1) & self.mask];
        let x0 = self.samples[latest.wrapping_sub(int_delay) & self.mask];
        let x1 = self.samples[latest.wrapping_sub(int_delay + 1) & self.mask];
        let x2 = self.samples[latest.wrapping_sub(int_delay + 2) & self.mask];

        let c0 = x0;
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        flush_denormal(((c3 * frac + c2) * frac + c1) * frac + c0)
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

/// Drunk pitch-wobble and vibrato processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Wobble {
    params: WobbleParams,
    sample_rate: f32,
    lines: [FractionalDelayLine; MAX_CHANNELS],
    phases: [f64; 3],
    mode: SmoothedValue,
    speed_hz: SmoothedValue,
    intensity: SmoothedValue,
    mix: SmoothedValue,
}

impl Wobble {
    /// Creates a wobble processor with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(WobbleParams::new())
    }

    /// Creates a wobble processor controlled by `params`. Allocates.
    pub fn with_params(params: WobbleParams) -> Self {
        let initial_mode = params.mode.get();
        let initial_speed = params.speed_hz.get();
        let initial_intensity = params.intensity.get();
        let initial_mix = params.mix.get();

        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            lines: [
                FractionalDelayLine::new(DEFAULT_SAMPLE_RATE_HZ),
                FractionalDelayLine::new(DEFAULT_SAMPLE_RATE_HZ),
            ],
            phases: [0.0; 3],
            mode: SmoothedValue::new(initial_mode, SMOOTHING_SECONDS),
            speed_hz: SmoothedValue::new(initial_speed, SMOOTHING_SECONDS),
            intensity: SmoothedValue::new(initial_intensity, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(initial_mix, SMOOTHING_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> WobbleParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.mode.set_target(self.params.mode.get());
        self.speed_hz.set_target(self.params.speed_hz.get());
        self.intensity.set_target(self.params.intensity.get());
        self.mix.set_target(self.params.mix.get());
    }

    #[inline]
    fn step_lfo(&mut self, mode: f32, speed_hz: f32, inv_sample_rate: f64) -> f32 {
        let s0 = (self.phases[0] * TAU).sin() as f32;
        let s1 = (self.phases[1] * TAU).sin() as f32;
        let s2 = (self.phases[2] * TAU).sin() as f32;

        for (phase, &ratio) in self.phases.iter_mut().zip(&DRUNK_RATIOS) {
            *phase += f64::from(speed_hz) * ratio * inv_sample_rate;
            if *phase >= 1.0 {
                *phase -= phase.floor();
            }
        }

        let drunk = s0 * DRUNK_WEIGHTS[0] + s1 * DRUNK_WEIGHTS[1] + s2 * DRUNK_WEIGHTS[2];
        let vibrato = s0;
        let mode = mode.clamp(0.0, 1.0);
        drunk + (vibrato - drunk) * mode
    }
}

impl Default for Wobble {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Wobble {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.lines = [
            FractionalDelayLine::new(self.sample_rate),
            FractionalDelayLine::new(self.sample_rate),
        ];

        self.mode.prepare(self.sample_rate);
        self.speed_hz.prepare(self.sample_rate);
        self.intensity.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.follow_parameters();
        self.mode.snap_to_target();
        self.speed_hz.snap_to_target();
        self.intensity.snap_to_target();
        self.mix.snap_to_target();
        self.phases = [0.0; 3];
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.mode.skip(frames);
            self.speed_hz.skip(frames);
            self.intensity.skip(frames);
            return;
        }

        let inv_sample_rate = 1.0 / f64::from(self.sample_rate);
        let frames_per_ms = self.sample_rate / MILLISECONDS_PER_SECOND;
        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let mode = self.mode.next().clamp(MODE_MIN, MODE_MAX);
            let speed_hz = self.speed_hz.next().clamp(SPEED_MIN_HZ, SPEED_MAX_HZ);
            let intensity = self.intensity.next().clamp(INTENSITY_MIN, INTENSITY_MAX);
            let mix = self.mix.next();

            let lfo = self.step_lfo(mode, speed_hz, inv_sample_rate);
            let max_excursion_ms =
                DRUNK_MAX_EXCURSION_MS + (VIBRATO_MAX_EXCURSION_MS - DRUNK_MAX_EXCURSION_MS) * mode;
            let excursion_ms = intensity * max_excursion_ms;
            let delay_ms = BASE_DELAY_MS + excursion_ms * (1.0 + lfo);
            let delay_frames = delay_ms * frames_per_ms;

            let dry_left = sanitize_sample(left[frame]);
            self.lines[0].push(dry_left);
            let wet_left = self.lines[0].read_cubic(delay_frames);

            if mix > 0.0 {
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
            }

            if has_right {
                let dry_right = sanitize_sample(right[frame]);
                self.lines[1].push(dry_right);
                let wet_right = self.lines[1].read_cubic(delay_frames);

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
        for line in &mut self.lines {
            line.reset();
        }
        self.phases = [0.0; 3];
        self.mode.snap_to_target();
        self.speed_hz.snap_to_target();
        self.intensity.snap_to_target();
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

    fn make_wobble(mode: f32, speed_hz: f32, intensity: f32, mix: f32, channels: usize) -> Wobble {
        let params = WobbleParams::new();
        params.mode.set(mode);
        params.speed_hz.set(speed_hz);
        params.intensity.set(intensity);
        params.mix.set(mix);
        let mut wobble = Wobble::with_params(params);
        wobble.prepare(&ProcessSpec { channels, ..SPEC });
        wobble
    }

    fn run_mono(processor: &mut Wobble, input: &[f32], block_size: usize) -> Vec<f32> {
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
        let mut wobble = make_wobble(0.0, 2.0, 0.8, 0.0, 1);
        assert_eq!(wobble.latency_frames(), 0);
        let mut input = sine(440.0, 0.7, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut wobble, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn drunk_and_vibrato_modes_modulate_pitch_and_differ_in_periodicity() {
        let input = sine(440.0, 0.7, 24_000);
        let mut drunk = make_wobble(0.0, 4.0, 0.8, 1.0, 1);
        let mut vibrato = make_wobble(1.0, 4.0, 0.8, 1.0, 1);

        let drunk_out = run_mono(&mut drunk, &input, 480);
        let vibrato_out = run_mono(&mut vibrato, &input, 480);

        // At 4 Hz LFO (period = 12,000 samples) and 440 Hz tone (exact multiple of 4 Hz),
        // pure periodic vibrato repeats after 12,000 samples once the delay line has filled,
        // whereas the 3 incommensurate sines of drunk mode do not repeat after 12,000 samples.
        let period = 12_000;
        let mut vib_period_diff = 0.0_f32;
        let mut drunk_period_diff = 0.0_f32;
        for i in 2_000..10_000 {
            vib_period_diff = vib_period_diff.max((vibrato_out[i] - vibrato_out[i + period]).abs());
            drunk_period_diff = drunk_period_diff.max((drunk_out[i] - drunk_out[i + period]).abs());
        }

        assert!(
            vib_period_diff < 1e-4,
            "expected vibrato to be strictly periodic at LFO period, diff was {vib_period_diff}"
        );
        assert!(
            drunk_period_diff > 0.2,
            "expected drunk mode to be non-periodic over a single base LFO cycle, diff was {drunk_period_diff}"
        );
    }

    #[test]
    fn silence_in_gives_silence_out_after_tail() {
        let mut wobble = make_wobble(0.0, 3.0, 1.0, 1.0, 1);
        let silence = vec![0.0_f32; 2_000];
        let initial_out = run_mono(&mut wobble, &silence, 250);
        assert!(initial_out.iter().all(|&s| s == 0.0));

        run_mono(&mut wobble, &sine(300.0, 0.8, 2_400), 240);
        let post_out = run_mono(&mut wobble, &vec![0.0_f32; 4_800], 240);
        assert!(post_out.iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(post_out[post_out.len() - 480..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut wobble = make_wobble(0.5, SPEED_MAX_HZ, INTENSITY_MAX, 1.0, 1);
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
        .take(2_000)
        .collect();
        let output = run_mono(&mut wobble, &input, 200);
        assert!(
            output
                .iter()
                .all(|s| s.is_finite() && s.abs() <= INPUT_LIMIT * 2.0)
        );
    }

    #[test]
    fn stereo_processes_both_channels_coherently() {
        let mut mono = make_wobble(1.0, 5.0, 0.6, 1.0, 1);
        let mut stereo = make_wobble(1.0, 5.0, 0.6, 1.0, 2);
        let signal = sine(350.0, 0.6, 960);

        let mut mono_buf = AudioBuffer::new(1, 960);
        mono_buf.channel_mut(0).copy_from_slice(&signal);
        mono.process(&mut mono_buf);

        let mut stereo_buf = AudioBuffer::new(2, 960);
        stereo_buf.channel_mut(0).copy_from_slice(&signal);
        for (dst, &s) in stereo_buf.channel_mut(1).iter_mut().zip(&signal) {
            *dst = -0.5 * s;
        }
        stereo.process(&mut stereo_buf);

        assert_eq!(stereo_buf.channel(0), mono_buf.channel(0));
        for (&l, &r) in stereo_buf
            .channel(0)
            .iter()
            .zip(stereo_buf.channel(1).iter())
        {
            assert!((r + 0.5 * l).abs() < 1e-5);
        }
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(500.0, 0.5, 2_000);
        let reference = run_mono(&mut make_wobble(0.2, 2.5, 0.7, 0.8, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_wobble(0.2, 2.5, 0.7, 0.8, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut wobble = make_wobble(0.0, 1.5, 0.3, 0.0, 1);
        let params = wobble.params();
        let input = sine(220.0, 0.5, 4_000);
        let mut output = run_mono(&mut wobble, &input[..1_000], 100);
        params.mix.set(1.0);
        params.mode.set(1.0);
        params.speed_hz.set(6.0);
        params.intensity.set(0.9);
        output.extend(run_mono(&mut wobble, &input[1_000..], 100));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.08, "largest step was {max_step}");
    }
}
