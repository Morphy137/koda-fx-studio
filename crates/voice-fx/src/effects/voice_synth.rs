//! Pitch-tracked retro chiptune voice synthesizer.
//!
//! [`VoiceSynth`] tracks the fundamental pitch of incoming speech or singing
//! with [`crate::pitch::detect::PitchDetector`] and drives a band-limited
//! retro chiptune oscillator (PolyBLEP square, PolyBLEP sawtooth, or triangle)
//! shaped by a fast, smooth amplitude envelope follower and a mild low-pass
//! filter.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬─────────────────────────────────────────────────────────────┬─► (mix) ─► output
//!        ├─► [PitchDetector] ─► [pitch glide × 2^octave] ─► [PolyBLEP] ┤
//!        └─► [fast envelope follower] ────────────────────► (×) ─► [LP]┘
//! ```
//!
//! * **Latency:** `0` frames on the dry path.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).
//! * **Silence:** silence in drives the envelope follower to `0.0`, yielding
//!   exact silence out.

use std::f64::consts::TAU;

use fs_dsp::envelope::{flush_denormal, linked_level, one_pole, time_constant_coefficient};
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

use crate::pitch::detect::PitchDetector;

/// Minimum waveform selection (`0.0` = PolyBLEP square).
pub const WAVEFORM_MIN: f32 = 0.0;
/// Maximum waveform selection (`2.0` = triangle, with `1.0` = PolyBLEP saw).
pub const WAVEFORM_MAX: f32 = 2.0;
/// Default waveform selection (`0.0` = square).
pub const WAVEFORM_DEFAULT: f32 = 0.0;
/// Lowest octave shift (`-1.0` = one octave down).
pub const OCTAVE_MIN: f32 = -1.0;
/// Highest octave shift (`+1.0` = one octave up).
pub const OCTAVE_MAX: f32 = 1.0;
/// Default octave shift (`0.0` = unison).
pub const OCTAVE_DEFAULT: f32 = 0.0;
/// Default dry/wet mix (`0.0` = dry, `1.0` = synth only).
pub const DEFAULT_MIX: f32 = 0.9;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const DEFAULT_BASE_PITCH_HZ: f32 = 150.0;
const PITCH_GLIDE_MS: f32 = 8.0;
const ENVELOPE_ATTACK_MS: f32 = 3.0;
const ENVELOPE_RELEASE_MS: f32 = 15.0;
const ENVELOPE_FLOOR: f32 = 1.0e-6;
const LOW_PASS_CUTOFF_HZ: f32 = 6_500.0;
const SYNTH_GAIN: f32 = 1.15;
const INPUT_LIMIT: f32 = 1_000.0;

/// Lock-free parameters for [`VoiceSynth`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct VoiceSynthParams {
    /// Oscillator waveform (`0.0` = square, `1.0` = saw, `2.0` = triangle).
    pub waveform: FloatParam,
    /// Pitch shift in octaves (`OCTAVE_MIN..=OCTAVE_MAX`).
    pub octave: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl VoiceSynthParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            waveform: FloatParam::new(WAVEFORM_DEFAULT, WAVEFORM_MIN, WAVEFORM_MAX),
            octave: FloatParam::new(OCTAVE_DEFAULT, OCTAVE_MIN, OCTAVE_MAX),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for VoiceSynthParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Two-sample polynomial band-limited step correction for a rising discontinuity.
#[inline]
fn poly_blep(phase: f32, increment: f32) -> f32 {
    if increment <= 0.0 {
        return 0.0;
    }
    if phase < increment {
        let t = phase / increment;
        t + t - t * t - 1.0
    } else if phase > 1.0 - increment {
        let t = (phase - 1.0) / increment;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

#[inline]
fn one_pole_lp_alpha(cutoff_hz: f32, sample_rate: f32) -> f32 {
    if cutoff_hz >= sample_rate * 0.49 {
        return 1.0;
    }
    let omega = TAU * f64::from(cutoff_hz) / f64::from(sample_rate);
    (1.0 - (-omega).exp()).clamp(0.0, 1.0) as f32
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

/// Retro chiptune voice synthesizer implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct VoiceSynth {
    params: VoiceSynthParams,
    sample_rate: f32,
    detector: PitchDetector,
    phase: f32,
    tracked_pitch_hz: f32,
    has_locked_pitch: bool,
    pitch_glide_coeff: f32,
    envelope: f32,
    attack_coeff: f32,
    release_coeff: f32,
    lp_state: f32,
    lp_alpha: f32,
    waveform: SmoothedValue,
    octave: SmoothedValue,
    mix: SmoothedValue,
}

impl VoiceSynth {
    /// Creates a voice synth with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(VoiceSynthParams::new())
    }

    /// Creates a voice synth controlled by `params`. Allocates.
    pub fn with_params(params: VoiceSynthParams) -> Self {
        let initial_waveform = params.waveform.get();
        let initial_octave = params.octave.get();
        let initial_mix = params.mix.get();
        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            detector: PitchDetector::new(DEFAULT_SAMPLE_RATE_HZ),
            phase: 0.0,
            tracked_pitch_hz: DEFAULT_BASE_PITCH_HZ,
            has_locked_pitch: false,
            pitch_glide_coeff: time_constant_coefficient(PITCH_GLIDE_MS, DEFAULT_SAMPLE_RATE_HZ),
            envelope: 0.0,
            attack_coeff: time_constant_coefficient(ENVELOPE_ATTACK_MS, DEFAULT_SAMPLE_RATE_HZ),
            release_coeff: time_constant_coefficient(ENVELOPE_RELEASE_MS, DEFAULT_SAMPLE_RATE_HZ),
            lp_state: 0.0,
            lp_alpha: one_pole_lp_alpha(LOW_PASS_CUTOFF_HZ, DEFAULT_SAMPLE_RATE_HZ),
            waveform: SmoothedValue::new(initial_waveform, SMOOTHING_SECONDS),
            octave: SmoothedValue::new(initial_octave, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(initial_mix, SMOOTHING_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> VoiceSynthParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.waveform.set_target(self.params.waveform.get());
        self.octave.set_target(self.params.octave.get());
        self.mix.set_target(self.params.mix.get());
    }

    #[inline]
    fn synthesize_waveform(&mut self, frequency_hz: f32, waveform: f32) -> f32 {
        let dt = (frequency_hz / self.sample_rate).clamp(1.0e-5, 0.45);
        let p = self.phase;

        let raw_square = if p < 0.5 { 1.0 } else { -1.0 };
        let half_p = if p + 0.5 >= 1.0 { p - 0.5 } else { p + 0.5 };
        let square = raw_square + poly_blep(p, dt) - poly_blep(half_p, dt);

        let saw = 2.0 * p - 1.0 - poly_blep(p, dt);
        let triangle = 1.0 - 4.0 * (p - 0.5).abs();

        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }

        let wf = waveform.clamp(WAVEFORM_MIN, WAVEFORM_MAX);
        let osc = if wf <= 1.0 {
            square * (1.0 - wf) + saw * wf
        } else {
            let t = wf - 1.0;
            saw * (1.0 - t) + triangle * t
        };

        self.lp_state = flush_denormal(self.lp_state + self.lp_alpha * (osc - self.lp_state));
        self.lp_state
    }
}

impl Default for VoiceSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for VoiceSynth {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.detector = PitchDetector::new(self.sample_rate);
        self.pitch_glide_coeff = time_constant_coefficient(PITCH_GLIDE_MS, self.sample_rate);
        self.attack_coeff = time_constant_coefficient(ENVELOPE_ATTACK_MS, self.sample_rate);
        self.release_coeff = time_constant_coefficient(ENVELOPE_RELEASE_MS, self.sample_rate);
        self.lp_alpha = one_pole_lp_alpha(LOW_PASS_CUTOFF_HZ, self.sample_rate);

        self.waveform.prepare(self.sample_rate);
        self.octave.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.follow_parameters();
        self.waveform.snap_to_target();
        self.octave.snap_to_target();
        self.mix.snap_to_target();
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.waveform.skip(frames);
            self.octave.skip(frames);
            return;
        }

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let waveform = self.waveform.next();
            let octave = self.octave.next().clamp(OCTAVE_MIN, OCTAVE_MAX);
            let mix = self.mix.next();

            let dry_left = sanitize_sample(left[frame]);
            let dry_right = if has_right {
                sanitize_sample(right[frame])
            } else {
                0.0
            };

            let mono_in = if has_right {
                0.5 * (dry_left + dry_right)
            } else {
                dry_left
            };

            let estimate = self.detector.process_sample(mono_in);
            if estimate.voiced && estimate.frequency_hz > 0.0 {
                if !self.has_locked_pitch {
                    self.tracked_pitch_hz = estimate.frequency_hz;
                    self.has_locked_pitch = true;
                } else {
                    self.tracked_pitch_hz = one_pole(
                        self.tracked_pitch_hz,
                        estimate.frequency_hz,
                        self.pitch_glide_coeff,
                    );
                }
            }

            let level = linked_level(dry_left, dry_right);
            let env_coeff = if level > self.envelope {
                self.attack_coeff
            } else {
                self.release_coeff
            };
            self.envelope = flush_denormal(one_pole(self.envelope, level, env_coeff));
            if self.envelope < ENVELOPE_FLOOR {
                self.envelope = 0.0;
                self.lp_state = 0.0;
            }

            let wet = if self.envelope == 0.0 {
                0.0
            } else {
                let target_hz = (self.tracked_pitch_hz * 2.0_f32.powf(octave)).clamp(25.0, 2_000.0);
                let osc = self.synthesize_waveform(target_hz, waveform);
                (osc * self.envelope * SYNTH_GAIN).clamp(-INPUT_LIMIT, INPUT_LIMIT)
            };

            if mix == 0.0 {
                continue;
            }

            left[frame] = if mix >= 1.0 {
                wet
            } else {
                dry_left * (1.0 - mix) + wet * mix
            };

            if let Some(right_sample) = right.get_mut(frame) {
                *right_sample = if mix >= 1.0 {
                    wet
                } else {
                    dry_right * (1.0 - mix) + wet * mix
                };
            }
        }
    }

    fn reset(&mut self) {
        self.detector.reset();
        self.phase = 0.0;
        self.tracked_pitch_hz = DEFAULT_BASE_PITCH_HZ;
        self.has_locked_pitch = false;
        self.envelope = 0.0;
        self.lp_state = 0.0;
        self.waveform.snap_to_target();
        self.octave.snap_to_target();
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

    fn make_synth(waveform: f32, octave: f32, mix: f32, channels: usize) -> VoiceSynth {
        let params = VoiceSynthParams::new();
        params.waveform.set(waveform);
        params.octave.set(octave);
        params.mix.set(mix);
        let mut synth = VoiceSynth::with_params(params);
        synth.prepare(&ProcessSpec { channels, ..SPEC });
        synth
    }

    fn run_mono(processor: &mut VoiceSynth, input: &[f32], block_size: usize) -> Vec<f32> {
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

    fn harmonic_amplitude(signal: &[f32], frequency_hz: f32) -> f32 {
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
        let mut synth = make_synth(0.0, 0.0, 0.0, 1);
        assert_eq!(synth.latency_frames(), 0);
        let mut input = sine(220.0, 0.7, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut synth, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn tracks_fundamental_and_shifts_by_octave() {
        let input = sine(200.0, 0.5, 9_600);

        let mut unison = make_synth(0.0, 0.0, 1.0, 1);
        let mut octave_up = make_synth(0.0, 1.0, 1.0, 1);
        let mut octave_down = make_synth(0.0, -1.0, 1.0, 1);

        let out_uni = run_mono(&mut unison, &input, 480);
        let out_up = run_mono(&mut octave_up, &input, 480);
        let out_down = run_mono(&mut octave_down, &input, 480);

        // Measure after the 34 ms YIN window + settling (~2400 frames).
        let uni_200 = harmonic_amplitude(&out_uni[3_000..], 200.0);
        let up_400 = harmonic_amplitude(&out_up[3_000..], 400.0);
        let down_100 = harmonic_amplitude(&out_down[3_000..], 100.0);

        assert!(
            uni_200 > 0.3,
            "expected strong 200 Hz unison fundamental, got {uni_200}"
        );
        assert!(
            up_400 > 0.3,
            "expected strong 400 Hz octave-up fundamental, got {up_400}"
        );
        assert!(
            down_100 > 0.3,
            "expected strong 100 Hz octave-down fundamental, got {down_100}"
        );
    }

    #[test]
    fn square_saw_and_triangle_waveforms_have_distinct_harmonic_profiles() {
        let input = sine(200.0, 0.5, 9_600);

        let mut sq = make_synth(0.0, 0.0, 1.0, 1);
        let mut saw = make_synth(1.0, 0.0, 1.0, 1);
        let mut tri = make_synth(2.0, 0.0, 1.0, 1);

        let sq_out = &run_mono(&mut sq, &input, 480)[3_000..];
        let saw_out = &run_mono(&mut saw, &input, 480)[3_000..];
        let tri_out = &run_mono(&mut tri, &input, 480)[3_000..];

        // 2nd harmonic (400 Hz) is strong in saw, near zero in square and triangle.
        let sq_h2 = harmonic_amplitude(sq_out, 400.0);
        let saw_h2 = harmonic_amplitude(saw_out, 400.0);
        let tri_h2 = harmonic_amplitude(tri_out, 400.0);
        assert!(saw_h2 > 0.12, "saw 2nd harmonic was {saw_h2}");
        assert!(sq_h2 < 0.02, "square 2nd harmonic was {sq_h2}");
        assert!(tri_h2 < 0.02, "triangle 2nd harmonic was {tri_h2}");

        // 3rd harmonic (600 Hz) is much stronger in square (1/3) than in triangle (1/9).
        let sq_h3 = harmonic_amplitude(sq_out, 600.0);
        let tri_h3 = harmonic_amplitude(tri_out, 600.0);
        assert!(
            sq_h3 > tri_h3 * 2.2,
            "expected square 3rd harmonic ({sq_h3}) > 2.2x triangle ({tri_h3})"
        );
    }

    #[test]
    fn silence_in_gives_silence_out() {
        let mut synth = make_synth(0.0, 0.0, 1.0, 1);
        let silence = vec![0.0_f32; 2_400];
        let initial_out = run_mono(&mut synth, &silence, 240);
        assert!(initial_out.iter().all(|&s| s == 0.0));

        // After voice stops, envelope decays cleanly to exact zero without denormals.
        run_mono(&mut synth, &sine(220.0, 0.6, 4_800), 240);
        let post_out = run_mono(&mut synth, &vec![0.0_f32; 14_400], 240);
        assert!(post_out.iter().all(|s| *s == 0.0 || s.is_normal()));
        assert!(post_out[post_out.len() - 480..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut synth = make_synth(1.0, OCTAVE_MAX, 1.0, 1);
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
        .take(3_000)
        .collect();
        let output = run_mono(&mut synth, &input, 250);
        assert!(
            output
                .iter()
                .all(|s| s.is_finite() && s.abs() <= INPUT_LIMIT)
        );
    }

    #[test]
    fn stereo_processes_both_channels() {
        let mut stereo = make_synth(0.0, 0.0, 1.0, 2);
        let signal = sine(220.0, 0.5, 2_400);
        let mut buf = AudioBuffer::new(2, 2_400);
        buf.channel_mut(0).copy_from_slice(&signal);
        buf.channel_mut(1).copy_from_slice(&signal);
        stereo.process(&mut buf);

        assert_eq!(buf.channel(0), buf.channel(1));
        assert!(buf.channel(0)[1_800..].iter().any(|&s| s.abs() > 0.2));
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(240.0, 0.5, 4_000);
        let reference = run_mono(&mut make_synth(0.5, 0.25, 0.85, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_synth(0.5, 0.25, 0.85, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }
}
