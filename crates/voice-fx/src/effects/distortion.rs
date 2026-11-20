//! Multi-mode voice distortion effect (`overdrive`, `fuzz`, `blown_mic`).
//!
//! [`Distortion`] shapes the voice through one of three distinct nonlinear
//! waveshaping characters with automatic reference-level gain compensation,
//! a wet-path DC blocker, and a tunable post low-pass `tone_hz` filter.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬─────────────────────────────────────────────────────────────┬─► (mix) ─► output
//!        └─► (× drive) ─► [waveshaper] ─► [DC block] ─► (× comp) ─► [tone LP] ─┘
//! ```
//!
//! # Modes (`mode` parameter, rounded to `0..=2`)
//!
//! * `0` (`overdrive`): smooth asymmetric tube-style saturation (`tanh` with bias).
//! * `1` (`fuzz`): dense octave-rectified hard fuzz with strong sustain and
//!   even/odd harmonic bite.
//! * `2` (`blown_mic`): aggressive clipped-preamp / foldback diaphragm overload.
//!
//! * **Latency:** `0` frames.
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).

use std::f32::consts::FRAC_1_SQRT_2;
use std::f64::consts::TAU;

use fs_dsp::biquad::{Biquad, BiquadCoefficients};
use fs_dsp::gain::db_to_linear;
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Lowest distortion mode index (`overdrive`).
pub const MODE_MIN: f32 = 0.0;
/// Highest distortion mode index (`blown_mic`).
pub const MODE_MAX: f32 = 2.0;
/// Default distortion mode index (`0.0` = `overdrive`).
pub const MODE_DEFAULT: f32 = 0.0;

/// Mode `0`: warm asymmetric tube-style overdrive.
pub const MODE_OVERDRIVE: f32 = 0.0;
/// Mode `1`: thick octave-rectified fuzz.
pub const MODE_FUZZ: f32 = 1.0;
/// Mode `2`: harsh clipped-preamp / foldback blown-microphone distortion.
pub const MODE_BLOWN_MIC: f32 = 2.0;

/// Minimum distortion drive, in dB.
pub const DRIVE_MIN_DB: f32 = 0.0;
/// Maximum distortion drive, in dB.
pub const DRIVE_MAX_DB: f32 = 36.0;
/// Default distortion drive, in dB.
pub const DRIVE_DEFAULT_DB: f32 = 18.0;

/// Lowest post-distortion low-pass cutoff, in hertz.
pub const TONE_MIN_HZ: f32 = 1_200.0;
/// Highest post-distortion low-pass cutoff, in hertz.
pub const TONE_MAX_HZ: f32 = 12_000.0;
/// Default post-distortion low-pass cutoff, in hertz.
pub const TONE_DEFAULT_HZ: f32 = 5_000.0;

/// Default dry/wet mix (`0.0` = dry, `1.0` = fully distorted).
pub const DEFAULT_MIX: f32 = 0.85;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;
/// Frames between low-pass biquad coefficient updates while `tone_hz` ramps.
pub const CONTROL_INTERVAL_FRAMES: usize = 32;
/// Reference input peak (-12 dBFS, typical speech level) whose RMS the
/// auto-level compensation preserves across drive and mode settings.
pub const REFERENCE_PEAK: f32 = 0.25;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const REFERENCE_POINTS: usize = 128;
const MIN_REFERENCE_POWER: f64 = 1.0e-18;
const DC_BLOCKER_CORNER_HZ: f32 = 15.0;
const OVERDRIVE_BIAS: f32 = 0.25;
const OVERDRIVE_GAIN: f32 = 1.064_555_6;
const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;

/// Lock-free parameters for [`Distortion`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct DistortionParams {
    /// Waveshaping character (`0.0..=2.0`, default `0.0`: `0`=overdrive, `1`=fuzz, `2`=blown_mic).
    pub mode: FloatParam,
    /// Pre-shaper drive in dB (`0.0..=36.0`, default `18.0`).
    pub drive_db: FloatParam,
    /// Post low-pass filter cutoff in hertz (`1200.0..=12000.0`, default `5000.0`).
    pub tone_hz: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`, default `0.85`).
    pub mix: FloatParam,
}

impl DistortionParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            mode: FloatParam::new(MODE_DEFAULT, MODE_MIN, MODE_MAX),
            drive_db: FloatParam::new(DRIVE_DEFAULT_DB, DRIVE_MIN_DB, DRIVE_MAX_DB),
            tone_hz: FloatParam::new(TONE_DEFAULT_HZ, TONE_MIN_HZ, TONE_MAX_HZ),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for DistortionParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Evaluates one of the three integer distortion modes (`0`, `1`, `2`).
/// All modes satisfy `shape_discrete(0.0, mode) == 0.0`.
#[inline]
fn shape_discrete(x: f32, mode: u8) -> f32 {
    match mode {
        0 => {
            // Warm asymmetric tube overdrive.
            ((x + OVERDRIVE_BIAS).tanh() - OVERDRIVE_BIAS.tanh()) * OVERDRIVE_GAIN
        }
        1 => {
            // Thick octave-rectified hard fuzz with strong 2nd/3rd harmonic bite.
            let asym = x + 0.45 * x * x.abs();
            (asym * 1.65).clamp(-0.95, 0.65)
        }
        _ => {
            // Blown microphone: aggressive pre-boost into hard clipping with
            // partial diaphragm foldback on peaks.
            let boosted = x * 1.85;
            let folded = if boosted > 0.8 {
                (1.6 - boosted).max(-0.85)
            } else if boosted < -0.75 {
                (-1.5 - boosted).min(0.85)
            } else {
                boosted
            };
            folded.clamp(-1.0, 1.0)
        }
    }
}

/// Evaluates the waveshaper for a continuous (smoothed) mode in `0.0..=2.0`.
#[inline]
fn shape_continuous(x: f32, mode: f32) -> f32 {
    let clamped = mode.clamp(MODE_MIN, MODE_MAX);
    let low = clamped.floor() as u8;
    let frac = clamped - low as f32;
    if frac <= 1.0e-5 {
        shape_discrete(x, low)
    } else {
        let a = shape_discrete(x, low);
        let b = shape_discrete(x, (low + 1).min(2));
        a + frac * (b - a)
    }
}

/// Computes the AC RMS gain compensation factor that keeps a sine of peak
/// [`REFERENCE_PEAK`] at constant RMS for the given linear `drive` and `mode`.
fn reference_compensation(drive: f32, mode: u8) -> f32 {
    let mut input_power = 0.0_f64;
    let mut output_sum = 0.0_f64;
    let mut output_power = 0.0_f64;
    for point in 0..REFERENCE_POINTS {
        let phase = TAU * point as f64 / REFERENCE_POINTS as f64;
        let input = f64::from(REFERENCE_PEAK) * phase.sin();
        let output = f64::from(shape_discrete((input as f32) * drive, mode));
        input_power += input * input;
        output_sum += output;
        output_power += output * output;
    }
    let count = REFERENCE_POINTS as f64;
    let mean = output_sum / count;
    let ac_power = output_power / count - mean * mean;
    if ac_power < MIN_REFERENCE_POWER {
        return 1.0;
    }
    ((input_power / count) / ac_power).sqrt().clamp(0.05, 4.0) as f32
}

#[derive(Debug, Clone, Copy)]
struct DcBlocker {
    pole: f32,
    prev_in: f32,
    prev_out: f32,
}

impl DcBlocker {
    fn new(sample_rate: f32) -> Self {
        let mut blocker = Self {
            pole: 0.998,
            prev_in: 0.0,
            prev_out: 0.0,
        };
        blocker.set_sample_rate(sample_rate);
        blocker
    }

    fn set_sample_rate(&mut self, sample_rate: f32) {
        let pole = 1.0 - std::f32::consts::TAU * DC_BLOCKER_CORNER_HZ / sample_rate;
        self.pole = pole.clamp(0.9, 0.9999);
    }

    fn reset(&mut self) {
        self.prev_in = 0.0;
        self.prev_out = 0.0;
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let out = flush_denormal(input - self.prev_in + self.pole * self.prev_out);
        self.prev_in = input;
        self.prev_out = out;
        out
    }
}

#[derive(Debug, Clone, Copy)]
struct ChannelState {
    dc_blocker: DcBlocker,
    tone_lp: Biquad,
}

impl ChannelState {
    fn new(sample_rate: f32) -> Self {
        Self {
            dc_blocker: DcBlocker::new(sample_rate),
            tone_lp: Biquad::new(BiquadCoefficients::IDENTITY),
        }
    }

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.dc_blocker.set_sample_rate(sample_rate);
    }

    fn set_tone_lp(&mut self, coeffs: BiquadCoefficients) {
        self.tone_lp.set_coefficients(coeffs);
    }

    fn reset(&mut self) {
        self.dc_blocker.reset();
        self.tone_lp.reset();
    }

    #[inline]
    fn process_wet(&mut self, dry: f32, drive: f32, wet_gain: f32, mode: f32) -> f32 {
        let shaped = shape_continuous(dry * drive, mode);
        let dc_free = self.dc_blocker.process(shaped) * wet_gain;
        flush_denormal(self.tone_lp.process_sample(dc_free))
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
fn quantize_mode(raw: f32) -> u8 {
    if raw.is_finite() {
        raw.round().clamp(MODE_MIN, MODE_MAX) as u8
    } else {
        0
    }
}

/// Multi-mode distortion processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Distortion {
    params: DistortionParams,
    sample_rate: f32,
    channels: [ChannelState; MAX_CHANNELS],
    mode: SmoothedValue,
    drive: SmoothedValue,
    wet_gain: SmoothedValue,
    log_tone_hz: SmoothedValue,
    mix: SmoothedValue,
    applied_drive_db: f32,
    applied_mode: u8,
    applied_tone_hz: f32,
    control_countdown: usize,
}

impl Distortion {
    /// Creates a distortion effect with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(DistortionParams::new())
    }

    /// Creates a distortion effect controlled by `params`. Allocates.
    pub fn with_params(params: DistortionParams) -> Self {
        let mode_code = quantize_mode(params.mode.get());
        let drive_db = params.drive_db.get().clamp(DRIVE_MIN_DB, DRIVE_MAX_DB);
        let drive_lin = db_to_linear(drive_db);
        let comp = reference_compensation(drive_lin, mode_code);
        let tone_hz = params.tone_hz.get().clamp(TONE_MIN_HZ, TONE_MAX_HZ);
        let mix = params.mix.get().clamp(0.0, 1.0);

        let mut distortion = Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            channels: [
                ChannelState::new(DEFAULT_SAMPLE_RATE_HZ),
                ChannelState::new(DEFAULT_SAMPLE_RATE_HZ),
            ],
            mode: SmoothedValue::new(mode_code as f32, SMOOTHING_SECONDS),
            drive: SmoothedValue::new(drive_lin, SMOOTHING_SECONDS),
            wet_gain: SmoothedValue::new(comp, SMOOTHING_SECONDS),
            log_tone_hz: SmoothedValue::new(tone_hz.ln(), SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, SMOOTHING_SECONDS),
            applied_drive_db: drive_db,
            applied_mode: mode_code,
            applied_tone_hz: 0.0,
            control_countdown: 0,
        };
        distortion.apply_tone_frequency(tone_hz);
        distortion
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> DistortionParams {
        self.params.clone()
    }

    fn apply_tone_frequency(&mut self, tone_hz: f32) {
        let clamped = tone_hz.clamp(TONE_MIN_HZ, TONE_MAX_HZ);
        if (clamped - self.applied_tone_hz).abs() < 1e-3 {
            return;
        }
        self.applied_tone_hz = clamped;
        let lp = BiquadCoefficients::low_pass(self.sample_rate, clamped, FRAC_1_SQRT_2);
        for channel in &mut self.channels {
            channel.set_tone_lp(lp);
        }
    }

    fn follow_parameters(&mut self) {
        let mode_code = quantize_mode(self.params.mode.get());
        let drive_db = self.params.drive_db.get().clamp(DRIVE_MIN_DB, DRIVE_MAX_DB);
        self.mode.set_target(mode_code as f32);

        if mode_code != self.applied_mode || (drive_db - self.applied_drive_db).abs() > 1e-4 {
            self.applied_mode = mode_code;
            self.applied_drive_db = drive_db;
            let drive_lin = db_to_linear(drive_db);
            self.drive.set_target(drive_lin);
            self.wet_gain
                .set_target(reference_compensation(drive_lin, mode_code));
        }

        let tone_hz = self.params.tone_hz.get().clamp(TONE_MIN_HZ, TONE_MAX_HZ);
        self.log_tone_hz.set_target(tone_hz.ln());
        self.mix.set_target(self.params.mix.get().clamp(0.0, 1.0));
    }
}

impl Default for Distortion {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Distortion {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        for channel in &mut self.channels {
            channel.set_sample_rate(self.sample_rate);
        }

        self.mode.prepare(self.sample_rate);
        self.drive.prepare(self.sample_rate);
        self.wet_gain.prepare(self.sample_rate);
        self.log_tone_hz.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.applied_drive_db = -1.0;
        self.follow_parameters();

        self.mode.snap_to_target();
        self.drive.snap_to_target();
        self.wet_gain.snap_to_target();
        self.log_tone_hz.snap_to_target();
        self.mix.snap_to_target();

        self.applied_tone_hz = 0.0;
        self.apply_tone_frequency(self.log_tone_hz.current().exp());
        self.control_countdown = CONTROL_INTERVAL_FRAMES;
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.mode.skip(frames);
            self.drive.skip(frames);
            self.wet_gain.skip(frames);
            self.log_tone_hz.skip(frames);
            return;
        }

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let tone_hz = self.log_tone_hz.next().exp();
            if self.control_countdown == 0 {
                self.control_countdown = CONTROL_INTERVAL_FRAMES;
                self.apply_tone_frequency(tone_hz);
            }
            self.control_countdown -= 1;

            let mode = self.mode.next();
            let drive = self.drive.next();
            let wet_gain = self.wet_gain.next();
            let mix = self.mix.next();

            let dry_left = sanitize_sample(left[frame]);
            let wet_left = self.channels[0].process_wet(dry_left, drive, wet_gain, mode);
            if mix > 0.0 {
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
            }

            if has_right {
                let dry_right = sanitize_sample(right[frame]);
                let wet_right = self.channels[1].process_wet(dry_right, drive, wet_gain, mode);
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
        self.mode.snap_to_target();
        self.drive.snap_to_target();
        self.wet_gain.snap_to_target();
        self.log_tone_hz.snap_to_target();
        self.mix.snap_to_target();
        self.apply_tone_frequency(self.log_tone_hz.current().exp());
        self.control_countdown = CONTROL_INTERVAL_FRAMES;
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

    fn make_distortion(
        mode: f32,
        drive_db: f32,
        tone_hz: f32,
        mix: f32,
        channels: usize,
    ) -> Distortion {
        let params = DistortionParams::new();
        params.mode.set(mode);
        params.drive_db.set(drive_db);
        params.tone_hz.set(tone_hz);
        params.mix.set(mix);
        let mut distortion = Distortion::with_params(params);
        distortion.prepare(&ProcessSpec { channels, ..SPEC });
        distortion
    }

    fn run_mono(processor: &mut Distortion, input: &[f32], block_size: usize) -> Vec<f32> {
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

    fn rms(signal: &[f32]) -> f32 {
        let energy: f64 = signal.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        (energy / signal.len() as f64).sqrt() as f32
    }

    #[test]
    fn mix_zero_is_bit_exact_bypass() {
        let mut distortion = make_distortion(MODE_BLOWN_MIC, 36.0, 5_000.0, 0.0, 1);
        assert_eq!(distortion.latency_frames(), 0);
        let mut input = sine(440.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut distortion, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn three_modes_produce_distinct_harmonic_characters_with_controlled_level() {
        let input = sine(500.0, REFERENCE_PEAK, 9_600);
        let ref_rms = rms(&input[4_800..]);

        let out_od = run_mono(
            &mut make_distortion(MODE_OVERDRIVE, 18.0, TONE_MAX_HZ, 1.0, 1),
            &input,
            240,
        );
        let out_fuzz = run_mono(
            &mut make_distortion(MODE_FUZZ, 18.0, TONE_MAX_HZ, 1.0, 1),
            &input,
            240,
        );
        let out_blown = run_mono(
            &mut make_distortion(MODE_BLOWN_MIC, 18.0, TONE_MAX_HZ, 1.0, 1),
            &input,
            240,
        );

        for (name, out) in [
            ("overdrive", &out_od),
            ("fuzz", &out_fuzz),
            ("blown_mic", &out_blown),
        ] {
            let level_db = 20.0 * (rms(&out[4_800..]) / ref_rms).log10();
            assert!(
                level_db.abs() < 2.0,
                "{name} auto-level compensation drifted by {level_db} dB"
            );
        }

        let diff_od_fuzz: f32 = out_od[4_800..]
            .iter()
            .zip(&out_fuzz[4_800..])
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / 4_800.0;
        let diff_fuzz_blown: f32 = out_fuzz[4_800..]
            .iter()
            .zip(&out_blown[4_800..])
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / 4_800.0;
        assert!(
            diff_od_fuzz > 0.015,
            "overdrive vs fuzz diff was {diff_od_fuzz}"
        );
        assert!(
            diff_fuzz_blown > 0.015,
            "fuzz vs blown_mic diff was {diff_fuzz_blown}"
        );
    }

    #[test]
    fn tone_filter_attenuates_high_frequency_harmonics() {
        let input = sine(1_200.0, 0.5, 9_600);
        let dark = run_mono(
            &mut make_distortion(MODE_BLOWN_MIC, 28.0, TONE_MIN_HZ, 1.0, 1),
            &input,
            240,
        );
        let bright = run_mono(
            &mut make_distortion(MODE_BLOWN_MIC, 28.0, TONE_MAX_HZ, 1.0, 1),
            &input,
            240,
        );

        // Measure 5th harmonic (6000 Hz) amplitude.
        let harmonic_6k = |signal: &[f32]| -> f32 {
            let mut real = 0.0_f64;
            let mut imag = 0.0_f64;
            for (i, &s) in signal.iter().enumerate() {
                let phase = TAU * 6_000.0 * i as f64 / f64::from(SAMPLE_RATE_HZ);
                real += f64::from(s) * phase.cos();
                imag += f64::from(s) * phase.sin();
            }
            (2.0 * real.hypot(imag) / signal.len() as f64) as f32
        };

        let dark_h5 = harmonic_6k(&dark[4_800..]);
        let bright_h5 = harmonic_6k(&bright[4_800..]);
        assert!(
            dark_h5 < bright_h5 * 0.15,
            "expected tone_hz=1200 Hz ({dark_h5}) to strongly attenuate 6 kHz harmonic vs 12 kHz ({bright_h5})"
        );
    }

    #[test]
    fn silence_in_gives_silence_out_after_tail() {
        for mode in [MODE_OVERDRIVE, MODE_FUZZ, MODE_BLOWN_MIC] {
            let mut distortion = make_distortion(mode, DRIVE_MAX_DB, 5_000.0, 1.0, 1);
            let silence = vec![0.0_f32; 2_400];
            let initial_out = run_mono(&mut distortion, &silence, 240);
            assert!(initial_out.iter().all(|&s| s == 0.0));

            run_mono(&mut distortion, &sine(400.0, 0.8, 4_800), 240);
            let tail = run_mono(&mut distortion, &vec![0.0_f32; 96_000], 480);
            assert!(tail.iter().all(|s| *s == 0.0 || s.is_normal()));
            assert!(tail[tail.len() - 1_000..].iter().all(|&s| s == 0.0));
        }
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut distortion = make_distortion(MODE_BLOWN_MIC, DRIVE_MAX_DB, TONE_MAX_HZ, 1.0, 1);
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
        let output = run_mono(&mut distortion, &input, 200);
        assert!(output.iter().all(|s| s.is_finite() && s.abs() < 20.0));
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(600.0, 0.4, 2_000);
        let reference = run_mono(
            &mut make_distortion(MODE_FUZZ, 18.0, 4_500.0, 0.85, 1),
            &input,
            480,
        );
        for block in [1, 7, 64, 333] {
            let output = run_mono(
                &mut make_distortion(MODE_FUZZ, 18.0, 4_500.0, 0.85, 1),
                &input,
                block,
            );
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn stereo_processes_both_channels() {
        let mut mono = make_distortion(MODE_OVERDRIVE, 15.0, 5_000.0, 1.0, 1);
        let mut stereo = make_distortion(MODE_OVERDRIVE, 15.0, 5_000.0, 1.0, 2);
        let signal = sine(500.0, 0.5, 480);

        let mut mono_buf = AudioBuffer::new(1, 480);
        mono_buf.channel_mut(0).copy_from_slice(&signal);
        mono.process(&mut mono_buf);

        let mut stereo_buf = AudioBuffer::new(2, 480);
        stereo_buf.channel_mut(0).copy_from_slice(&signal);
        stereo_buf.channel_mut(1).copy_from_slice(&signal);
        stereo.process(&mut stereo_buf);

        assert_eq!(stereo_buf.channel(0), mono_buf.channel(0));
        assert_eq!(stereo_buf.channel(1), mono_buf.channel(0));
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut distortion = make_distortion(MODE_OVERDRIVE, 0.0, 8_000.0, 0.0, 1);
        let params = distortion.params();
        let input = sine(200.0, 0.4, 4_800);
        let mut output = run_mono(&mut distortion, &input[..1_200], 120);
        params.mix.set(0.9);
        params.drive_db.set(24.0);
        params.mode.set(MODE_BLOWN_MIC);
        params.tone_hz.set(2_500.0);
        output.extend(run_mono(&mut distortion, &input[1_200..], 120));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.15, "largest step was {max_step}");
    }
}
