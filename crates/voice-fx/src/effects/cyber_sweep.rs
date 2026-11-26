//! Metallic jet flanger and 6-stage all-pass phaser sweep effect.
//!
//! [`CyberSweep`] offers two modulated phase/comb sweep architectures selected
//! by `mode`:
//!
//! * **Flanger (`mode < 0.5`):** LFO-modulated fractional delay line (`0.3..8.0`
//!   ms) with bounded feedback (`0.0..=0.85`), creating metallic jet-plane comb
//!   filtering.
//! * **Phaser (`mode >= 0.5`):** 6-stage cascaded first-order all-pass filter
//!   network swept logarithmically by the LFO with bounded feedback, producing
//!   deep synthetic cybernetic phase notches.
//!
//! # Signal flow
//!
//! ```text
//! Flanger (mode < 0.5):
//! input ─┬──────────────────────────────────────┬─► (mix) ─► output
//!        └─► (+) ─► [0.3..8.0 ms mod delay] ─┬──┘
//!             ▲                              │
//!             └──────── × feedback ◄─────────┘
//!
//! Phaser (mode >= 0.5):
//! input ─┬──────────────────────────────────────┬─► (mix) ─► output
//!        └─► (+) ─► [6x 1st-order all-pass] ─┬──┘
//!             ▲                              │
//!             └──────── × feedback ◄─────────┘
//! ```
//!
//! * **Latency:** `0` frames.
//! * **Silence guarantee:** silence in yields silence out once feedback decays.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).

use fs_dsp::util::{
    LinearSegment, RingDelayLine, cos_turns, flush_denormal, sanitize_sample, sanitize_sample_rate,
};
use std::f64::consts::PI;

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Mode value selecting the comb flanger (`mode < 0.5`).
pub const MODE_FLANGER: f32 = 0.0;
/// Mode value selecting the 6-stage all-pass phaser (`mode >= 0.5`).
pub const MODE_PHASER: f32 = 1.0;
/// Default mode (`MODE_FLANGER`).
pub const MODE_DEFAULT: f32 = MODE_FLANGER;

/// Lowest LFO sweep rate, in hertz.
pub const RATE_MIN_HZ: f32 = 0.05;
/// Highest LFO sweep rate, in hertz.
pub const RATE_MAX_HZ: f32 = 6.0;
/// Default LFO sweep rate, in hertz.
pub const RATE_DEFAULT_HZ: f32 = 0.6;

/// Minimum modulation depth (`0.0` = static comb / all-pass).
pub const DEPTH_MIN: f32 = 0.0;
/// Maximum modulation depth (`1.0` = full sweep range).
pub const DEPTH_MAX: f32 = 1.0;
/// Default modulation depth.
pub const DEPTH_DEFAULT: f32 = 0.75;

/// Minimum feedback amount (`0.0` = feed-forward only).
pub const FEEDBACK_MIN: f32 = 0.0;
/// Maximum feedback amount (bounded strictly below unity for stability).
pub const FEEDBACK_MAX: f32 = 0.85;
/// Default feedback amount.
pub const FEEDBACK_DEFAULT: f32 = 0.55;

/// Default dry/wet mix (`0.0` = dry, `1.0` = full wet sweep).
pub const DEFAULT_MIX: f32 = 0.7;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;
const FLANGER_MIN_DELAY_MS: f32 = 0.3;
const FLANGER_MAX_DELAY_MS: f32 = 8.0;
const PHASER_STAGES: usize = 6;
const PHASER_MIN_FREQ_HZ: f32 = 220.0;
const PHASER_MAX_FREQ_HZ: f32 = 3_800.0;
const STEREO_PHASE_OFFSET: f64 = 0.25;
const STATE_LIMIT: f32 = 8_000.0;
/// Frames between two evaluations of the sweep; values in between are interpolated.
const MODULATION_INTERVAL_FRAMES: usize = 16;

/// Lock-free parameters for [`CyberSweep`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct CyberSweepParams {
    /// Mode selector (`0.0..=1.0`, `< 0.5` = flanger, `>= 0.5` = phaser).
    pub mode: FloatParam,
    /// LFO modulation frequency in hertz (`RATE_MIN_HZ..=RATE_MAX_HZ`).
    pub rate_hz: FloatParam,
    /// LFO sweep depth (`0.0..=1.0`).
    pub depth: FloatParam,
    /// Resonance feedback (`0.0..=0.85`).
    pub feedback: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl CyberSweepParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            mode: FloatParam::new(MODE_DEFAULT, MODE_FLANGER, MODE_PHASER),
            rate_hz: FloatParam::new(RATE_DEFAULT_HZ, RATE_MIN_HZ, RATE_MAX_HZ),
            depth: FloatParam::new(DEPTH_DEFAULT, DEPTH_MIN, DEPTH_MAX),
            feedback: FloatParam::new(FEEDBACK_DEFAULT, FEEDBACK_MIN, FEEDBACK_MAX),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for CyberSweepParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
struct CombDelayLine {
    line: RingDelayLine,
    max_delay_frames: usize,
}

impl CombDelayLine {
    fn new(sample_rate: f32) -> Self {
        let max_delay_frames =
            ((FLANGER_MAX_DELAY_MS * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize + 2)
                .max(4);
        Self {
            line: RingDelayLine::new(max_delay_frames + 4),
            max_delay_frames,
        }
    }

    fn reset(&mut self) {
        self.line.reset();
    }

    #[inline]
    fn read_interpolated(&self, delay_frames: f32) -> f32 {
        let clamped = delay_frames.clamp(0.1, self.max_delay_frames as f32);
        flush_denormal(self.line.read_linear(clamped))
    }

    #[inline]
    fn push(&mut self, sample: f32) {
        self.line
            .push(flush_denormal(sample.clamp(-STATE_LIMIT, STATE_LIMIT)));
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct FirstOrderAllPass {
    x1: f32,
    y1: f32,
}

impl FirstOrderAllPass {
    fn reset(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }

    #[inline]
    fn process(&mut self, input: f32, coeff: f32) -> f32 {
        let y = flush_denormal(coeff * (input - self.y1) + self.x1);
        self.x1 = input;
        self.y1 = y.clamp(-STATE_LIMIT, STATE_LIMIT);
        self.y1
    }
}

#[derive(Debug, Clone)]
struct ChannelState {
    flanger_line: CombDelayLine,
    flanger_fb: f32,
    phaser_stages: [FirstOrderAllPass; PHASER_STAGES],
    phaser_fb: f32,
}

impl ChannelState {
    fn new(sample_rate: f32) -> Self {
        Self {
            flanger_line: CombDelayLine::new(sample_rate),
            flanger_fb: 0.0,
            phaser_stages: [FirstOrderAllPass::default(); PHASER_STAGES],
            phaser_fb: 0.0,
        }
    }

    fn prepare(&mut self, sample_rate: f32) {
        self.flanger_line = CombDelayLine::new(sample_rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.flanger_line.reset();
        self.flanger_fb = 0.0;
        for stage in &mut self.phaser_stages {
            stage.reset();
        }
        self.phaser_fb = 0.0;
    }

    #[inline]
    fn process_flanger(&mut self, input: f32, delay_frames: f32, feedback: f32) -> f32 {
        let delayed = self.flanger_line.read_interpolated(delay_frames);
        let state_in = (input + self.flanger_fb * feedback).clamp(-STATE_LIMIT, STATE_LIMIT);
        self.flanger_line.push(state_in);
        self.flanger_fb = delayed;
        delayed
    }

    #[inline]
    fn process_phaser(&mut self, input: f32, coeff: f32, feedback: f32) -> f32 {
        // Soft-limit high feedback loops so deep resonant sweeps stay smooth and musical.
        let fb_signal = (self.phaser_fb * feedback).clamp(-4.0, 4.0);
        let mut x = flush_denormal(input + fb_signal);
        for stage in &mut self.phaser_stages {
            x = stage.process(x, coeff);
        }
        self.phaser_fb = flush_denormal(x);
        x
    }
}

#[inline]
fn allpass_coeff(frequency_hz: f32, sample_rate: f32) -> f32 {
    let clamped_freq = frequency_hz.clamp(20.0, sample_rate * 0.45);
    let tan_w = (PI * f64::from(clamped_freq) / f64::from(sample_rate)).tan();
    ((tan_w - 1.0) / (tan_w + 1.0)).clamp(-0.995, 0.995) as f32
}

/// Per-channel modulation value at `lfo_turns`: the all-pass coefficient in phaser
/// mode, or the delay in frames in flanger mode.
fn sweep_target(is_phaser: bool, lfo_turns: f64, depth: f32, sample_rate: f32) -> f32 {
    // Unipolar LFO in [0.0, 1.0].
    let lfo = 0.5 * (1.0 - cos_turns(lfo_turns));
    // Depth blends around a musical center point when depth == 0.0.
    let sweep = 0.25 * (1.0 - depth) + lfo * depth;
    if is_phaser {
        let log_min_freq = PHASER_MIN_FREQ_HZ.ln();
        let log_freq_span = PHASER_MAX_FREQ_HZ.ln() - log_min_freq;
        allpass_coeff((log_min_freq + sweep * log_freq_span).exp(), sample_rate)
    } else {
        let delay_ms = FLANGER_MIN_DELAY_MS + sweep * (FLANGER_MAX_DELAY_MS - FLANGER_MIN_DELAY_MS);
        delay_ms * (sample_rate / MILLISECONDS_PER_SECOND)
    }
}

/// Flanger and 6-stage phaser processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct CyberSweep {
    params: CyberSweepParams,
    sample_rate: f32,
    channels: [ChannelState; MAX_CHANNELS],
    lfo_phase: f64,
    rate_hz: SmoothedValue,
    depth: SmoothedValue,
    feedback: SmoothedValue,
    mix: SmoothedValue,
    modulation: [LinearSegment; MAX_CHANNELS],
    modulation_countdown: usize,
    /// Mode the segments were computed for; `None` until the first frame.
    modulation_mode: Option<bool>,
}

impl CyberSweep {
    /// Creates a cyber sweep processor with default parameters at 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(CyberSweepParams::new())
    }

    /// Creates a cyber sweep processor controlled by `params`. Allocates.
    pub fn with_params(params: CyberSweepParams) -> Self {
        let rate = params.rate_hz.get();
        let depth = params.depth.get();
        let feedback = params.feedback.get().clamp(FEEDBACK_MIN, FEEDBACK_MAX);
        let mix = params.mix.get();

        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            channels: [
                ChannelState::new(DEFAULT_SAMPLE_RATE_HZ),
                ChannelState::new(DEFAULT_SAMPLE_RATE_HZ),
            ],
            lfo_phase: 0.0,
            rate_hz: SmoothedValue::new(rate, SMOOTHING_SECONDS),
            depth: SmoothedValue::new(depth, SMOOTHING_SECONDS),
            feedback: SmoothedValue::new(feedback, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, SMOOTHING_SECONDS),
            modulation: [LinearSegment::default(); MAX_CHANNELS],
            modulation_countdown: 0,
            modulation_mode: None,
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> CyberSweepParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.rate_hz.set_target(self.params.rate_hz.get());
        self.depth.set_target(self.params.depth.get());
        self.feedback
            .set_target(self.params.feedback.get().clamp(FEEDBACK_MIN, FEEDBACK_MAX));
        self.mix.set_target(self.params.mix.get());
    }
}

impl Default for CyberSweep {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for CyberSweep {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        for channel in &mut self.channels {
            channel.prepare(self.sample_rate);
        }

        self.rate_hz.prepare(self.sample_rate);
        self.depth.prepare(self.sample_rate);
        self.feedback.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.rate_hz.set_target(self.params.rate_hz.get());
        self.depth.set_target(self.params.depth.get());
        self.feedback
            .set_target(self.params.feedback.get().clamp(FEEDBACK_MIN, FEEDBACK_MAX));
        self.mix.set_target(self.params.mix.get());

        self.rate_hz.snap_to_target();
        self.depth.snap_to_target();
        self.feedback.snap_to_target();
        self.mix.snap_to_target();

        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.rate_hz.skip(frames);
            self.depth.skip(frames);
            self.feedback.skip(frames);
            return;
        }

        let is_phaser = self.params.mode.get() >= 0.5;
        let inv_sr = 1.0 / f64::from(self.sample_rate);
        if self.modulation_mode != Some(is_phaser) {
            // A mode change swaps the meaning of the segments: recompute at once.
            self.modulation_mode = None;
            self.modulation_countdown = 0;
        }

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let rate_hz = self.rate_hz.next().clamp(RATE_MIN_HZ, RATE_MAX_HZ);
            let depth = self.depth.next().clamp(DEPTH_MIN, DEPTH_MAX);
            let feedback = self.feedback.next().clamp(FEEDBACK_MIN, FEEDBACK_MAX);
            let mix = self.mix.next();

            if self.modulation_countdown == 0 {
                let ahead = self.lfo_phase
                    + MODULATION_INTERVAL_FRAMES as f64 * f64::from(rate_hz) * inv_sr;
                // The right channel runs in quadrature.
                let offsets = [0.0, STEREO_PHASE_OFFSET];
                for (segment, offset) in self.modulation.iter_mut().zip(offsets) {
                    if self.modulation_mode.is_none() {
                        let now = self.lfo_phase + offset;
                        segment.snap(sweep_target(is_phaser, now, depth, self.sample_rate));
                    }
                    segment.aim(
                        sweep_target(is_phaser, ahead + offset, depth, self.sample_rate),
                        MODULATION_INTERVAL_FRAMES,
                    );
                }
                self.modulation_mode = Some(is_phaser);
                self.modulation_countdown = MODULATION_INTERVAL_FRAMES;
            }
            self.modulation_countdown -= 1;
            let modulation_left = self.modulation[0].advance();
            let modulation_right = self.modulation[1].advance();
            self.lfo_phase = (self.lfo_phase + f64::from(rate_hz) * inv_sr).fract();

            let dry_left = sanitize_sample(left[frame]);
            let wet_left = if is_phaser {
                self.channels[0].process_phaser(dry_left, modulation_left, feedback)
            } else {
                self.channels[0].process_flanger(dry_left, modulation_left, feedback)
            };

            if mix > 0.0 {
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
            }

            if has_right {
                let dry_right = sanitize_sample(right[frame]);
                let wet_right = if is_phaser {
                    self.channels[1].process_phaser(dry_right, modulation_right, feedback)
                } else {
                    self.channels[1].process_flanger(dry_right, modulation_right, feedback)
                };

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
        for channel in &mut self.channels {
            channel.reset();
        }
        self.lfo_phase = 0.0;
        self.modulation_countdown = 0;
        self.modulation_mode = None;
        self.rate_hz.snap_to_target();
        self.depth.snap_to_target();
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
    use std::f64::consts::TAU;

    const SAMPLE_RATE_HZ: f32 = 48_000.0;
    const MAX_FRAMES: usize = 480;
    const SPEC: ProcessSpec = ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: MAX_FRAMES,
        channels: 1,
    };

    fn make_sweep(
        mode: f32,
        rate_hz: f32,
        depth: f32,
        feedback: f32,
        mix: f32,
        channels: usize,
    ) -> CyberSweep {
        let params = CyberSweepParams::new();
        params.mode.set(mode);
        params.rate_hz.set(rate_hz);
        params.depth.set(depth);
        params.feedback.set(feedback);
        params.mix.set(mix);
        let mut sweep = CyberSweep::with_params(params);
        sweep.prepare(&ProcessSpec { channels, ..SPEC });
        sweep
    }

    fn run_mono(processor: &mut CyberSweep, input: &[f32], block_size: usize) -> Vec<f32> {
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
        let mut sweep = make_sweep(MODE_FLANGER, 1.0, 1.0, 0.85, 0.0, 1);
        assert_eq!(sweep.latency_frames(), 0);
        let mut input = sine(440.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut sweep, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn flanger_and_phaser_produce_distinct_swept_spectra() {
        let input: Vec<f32> = (0..12_000)
            .map(|i| {
                let t = i as f64 / f64::from(SAMPLE_RATE_HZ);
                (0.4 * (TAU * 250.0 * t).sin()
                    + 0.3 * (TAU * 750.0 * t).sin()
                    + 0.2 * (TAU * 1_800.0 * t).sin()) as f32
            })
            .collect();

        let mut flanger = make_sweep(MODE_FLANGER, 0.8, 0.8, 0.6, 0.5, 1);
        let mut phaser = make_sweep(MODE_PHASER, 0.8, 0.8, 0.6, 0.5, 1);

        let flanger_out = run_mono(&mut flanger, &input, 480);
        let phaser_out = run_mono(&mut phaser, &input, 480);

        assert_ne!(flanger_out, input);
        assert_ne!(phaser_out, input);
        assert_ne!(flanger_out, phaser_out);
    }

    #[test]
    fn phaser_allpass_cascade_creates_moving_notch_when_mixed() {
        // Static phaser (depth = 0) at 50% mix creates notches at the all-pass break frequency.
        let mut phaser = make_sweep(MODE_PHASER, 0.5, 0.0, 0.5, 0.5, 1);
        let low = sine(120.0, 0.5, 9_600);
        let mid = sine(650.0, 0.5, 9_600);

        let low_out = run_mono(&mut phaser, &low, 480);
        phaser.reset();
        let mid_out = run_mono(&mut phaser, &mid, 480);

        let rms =
            |s: &[f32]| -> f32 { (s.iter().map(|&x| x * x).sum::<f32>() / s.len() as f32).sqrt() };
        assert!((rms(&low_out[2_400..]) - rms(&mid_out[2_400..])).abs() > 0.04);
    }

    #[test]
    fn silence_in_gives_silence_out_after_tail() {
        for mode in [MODE_FLANGER, MODE_PHASER] {
            let mut sweep = make_sweep(mode, 1.2, 0.8, 0.75, 1.0, 1);
            run_mono(&mut sweep, &sine(500.0, 0.8, 2_400), 240);
            let silence = vec![0.0_f32; 48_000];
            let output = run_mono(&mut sweep, &silence, 480);
            assert!(output.iter().all(|s| *s == 0.0 || s.is_normal()));
            assert!(output[output.len() - 480..].iter().all(|&s| s == 0.0));
        }
    }

    #[test]
    fn max_feedback_and_extreme_inputs_stay_finite_and_bounded() {
        for mode in [MODE_FLANGER, MODE_PHASER] {
            let mut sweep = make_sweep(mode, RATE_MAX_HZ, 1.0, 1.5, 1.0, 1);
            assert_eq!(sweep.params().feedback.get(), FEEDBACK_MAX);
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
            .take(6_000)
            .collect();
            let output = run_mono(&mut sweep, &input, 240);
            assert!(
                output
                    .iter()
                    .all(|s| s.is_finite() && s.abs() <= STATE_LIMIT)
            );
        }
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(440.0, 0.5, 2_400);
        for mode in [MODE_FLANGER, MODE_PHASER] {
            let reference = run_mono(&mut make_sweep(mode, 0.9, 0.75, 0.55, 0.7, 1), &input, 480);
            for block in [1, 7, 64, 333] {
                let output = run_mono(
                    &mut make_sweep(mode, 0.9, 0.75, 0.55, 0.7, 1),
                    &input,
                    block,
                );
                assert_eq!(output, reference, "mode {mode} block size {block}");
            }
        }
    }

    #[test]
    fn stereo_channels_have_wide_quadrature_modulation() {
        let mut stereo = make_sweep(MODE_FLANGER, 1.0, 0.8, 0.5, 0.7, 2);
        let signal = sine(600.0, 0.5, 960);
        let mut buf = AudioBuffer::new(2, 960);
        buf.channel_mut(0).copy_from_slice(&signal);
        buf.channel_mut(1).copy_from_slice(&signal);
        stereo.process(&mut buf);

        assert_ne!(buf.channel(0), buf.channel(1));
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut sweep = make_sweep(MODE_PHASER, 0.4, 0.5, 0.3, 0.0, 1);
        let params = sweep.params();
        let input = sine(240.0, 0.5, 4_800);
        let mut output = run_mono(&mut sweep, &input[..1_000], 100);
        params.mix.set(0.8);
        params.rate_hz.set(2.5);
        params.depth.set(0.95);
        params.feedback.set(0.75);
        output.extend(run_mono(&mut sweep, &input[1_000..], 100));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.15, "largest step was {max_step}");
    }
}
