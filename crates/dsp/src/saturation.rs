//! Soft saturation ("warmth") with 2x oversampling.
//!
//! [`Saturator`] pushes the signal into a smooth waveshaper and blends the
//! result with the clean signal. The shaper runs inside an
//! [`Oversampler2x`](crate::oversampling::Oversampler2x) so that the harmonics
//! it creates above the base Nyquist frequency are filtered out instead of
//! folding back as inharmonic aliasing.
//!
//! # Signal flow
//!
//! ```text
//!            +--> delay (latency) -----------------------------+
//! input -----+                                                  +--(mix)--> output
//!            +--> x drive -> [2x up -> shaper -> 2x down] -> x wet gain -+
//! ```
//!
//! * **Latency:** [`LATENCY_FRAMES`] (the oversampler's round trip). The dry
//!   path is delayed by exactly that amount, so blends are phase aligned and
//!   with `mix = 0` the output is the input delayed by [`LATENCY_FRAMES`],
//!   bit for bit (the shaper's contribution is multiplied by exactly zero).
//! * **Level compensation (always on):** the wet gain is chosen so that a
//!   reference sine of peak [`REFERENCE_PEAK`] (-12 dBFS, roughly the level of
//!   loud speech) keeps its RMS no matter how much drive is applied. Quieter
//!   material is still boosted by the drive, as with any saturator, because
//!   the compensation matches the reference level only. `output_db` is an
//!   additional trim applied on top.
//! * **Characters:** [`Character::Symmetric`] is a `tanh` soft clip (odd
//!   harmonics); [`Character::Asymmetric`] shifts the curve off-centre so it
//!   also creates even harmonics, followed by a 10 Hz DC blocker on the wet
//!   path (the shifted curve produces a DC offset). Both have unity small-signal
//!   gain. Switching the character while audio is running is not click-free.
//! * Drive, wet gain and mix are smoothed linearly over [`SMOOTHING_SECONDS`].

use crate::gain::db_to_linear;
use crate::oversampling::{LATENCY_FRAMES as OVERSAMPLER_LATENCY_FRAMES, Oversampler2x};
use crate::param::FloatParam;
use crate::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use crate::smoothing::SmoothedValue;
use std::f64::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Delay introduced by the saturator, in frames.
pub const LATENCY_FRAMES: usize = OVERSAMPLER_LATENCY_FRAMES;

/// Lowest drive, in dB (no gain into the shaper).
pub const DRIVE_MIN_DB: f32 = 0.0;
/// Highest drive, in dB.
pub const DRIVE_MAX_DB: f32 = 24.0;
/// Default drive, in dB.
pub const DEFAULT_DRIVE_DB: f32 = 3.0;
/// Default dry/wet mix (0 = clean, 1 = fully saturated).
pub const DEFAULT_MIX: f32 = 0.5;
/// Lowest output trim, in dB.
pub const OUTPUT_MIN_DB: f32 = -24.0;
/// Highest output trim, in dB.
pub const OUTPUT_MAX_DB: f32 = 0.0;
/// Default output trim, in dB.
pub const DEFAULT_OUTPUT_DB: f32 = 0.0;

/// Time drive, wet gain and mix take to glide to new values, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

/// Peak of the sine whose RMS the level compensation preserves (-12 dBFS).
pub const REFERENCE_PEAK: f32 = 0.25;

/// Number of points per period used to measure the reference level.
const REFERENCE_POINTS: usize = 256;

/// Shift of the asymmetric curve along the input axis.
const ASYMMETRY_BIAS: f32 = 0.35;
/// `1 / (1 - tanh(ASYMMETRY_BIAS)^2)`, restores unity small-signal gain.
const ASYMMETRY_GAIN: f32 = 1.127_584_5;

/// Corner frequency of the wet-path DC blocker used by the asymmetric character.
const DC_BLOCKER_CORNER_HZ: f32 = 10.0;
/// Sample rate assumed until `prepare` is called.
const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
/// Magnitudes below this are flushed to zero in recursive state, so it can never
/// become denormal.
const DENORMAL_FLOOR: f32 = 1.0e-20;
/// Power below which the reference level is considered silent.
const MIN_REFERENCE_POWER: f64 = 1.0e-18;

/// Shape of the saturation curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Character {
    /// `tanh` soft clip: odd harmonics only.
    #[default]
    Symmetric,
    /// Off-centre `tanh`: odd and even harmonics.
    Asymmetric,
}

impl Character {
    const SYMMETRIC_CODE: u8 = 0;
    const ASYMMETRIC_CODE: u8 = 1;

    fn to_code(self) -> u8 {
        match self {
            Self::Symmetric => Self::SYMMETRIC_CODE,
            Self::Asymmetric => Self::ASYMMETRIC_CODE,
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            Self::ASYMMETRIC_CODE => Self::Asymmetric,
            _ => Self::Symmetric,
        }
    }
}

/// A cloneable handle to a shared [`Character`] setting. Wait-free.
#[derive(Debug, Clone)]
pub struct CharacterParam {
    code: Arc<AtomicU8>,
}

impl CharacterParam {
    /// Creates a parameter holding `initial`. Allocates.
    pub fn new(initial: Character) -> Self {
        Self {
            code: Arc::new(AtomicU8::new(initial.to_code())),
        }
    }

    /// Current character. Real-time safe.
    #[inline]
    pub fn get(&self) -> Character {
        Character::from_code(self.code.load(Ordering::Relaxed))
    }

    /// Selects a character. Real-time safe.
    #[inline]
    pub fn set(&self, character: Character) {
        self.code.store(character.to_code(), Ordering::Relaxed);
    }
}

/// Lock-free parameter handles of a [`Saturator`], cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct SaturatorParams {
    /// Gain into the shaper, `DRIVE_MIN_DB..=DRIVE_MAX_DB` dB.
    pub drive_db: FloatParam,
    /// Dry/wet blend, `0.0..=1.0`.
    pub mix: FloatParam,
    /// Trim applied after the automatic level compensation,
    /// `OUTPUT_MIN_DB..=OUTPUT_MAX_DB` dB.
    pub output_db: FloatParam,
    /// Curve shape.
    pub character: CharacterParam,
}

impl SaturatorParams {
    /// Creates the parameters with their defaults. Allocates.
    pub fn new() -> Self {
        Self {
            drive_db: FloatParam::new(DEFAULT_DRIVE_DB, DRIVE_MIN_DB, DRIVE_MAX_DB),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
            output_db: FloatParam::new(DEFAULT_OUTPUT_DB, OUTPUT_MIN_DB, OUTPUT_MAX_DB),
            character: CharacterParam::new(Character::default()),
        }
    }
}

impl Default for SaturatorParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Applies the waveshaping curve of `character` to one sample.
///
/// Both curves have unity gain for small signals and are bounded by about 1.
#[inline]
pub fn shape(sample: f32, character: Character) -> f32 {
    match character {
        Character::Symmetric => sample.tanh(),
        // The offset uses the same `tanh` as the curve, so an input of exactly
        // zero gives exactly zero.
        Character::Asymmetric => {
            ((sample + ASYMMETRY_BIAS).tanh() - ASYMMETRY_BIAS.tanh()) * ASYMMETRY_GAIN
        }
    }
}

/// Gain that keeps the RMS of the reference sine ([`REFERENCE_PEAK`]) constant
/// when `drive` (linear) is applied before the shaper. Any DC offset the shaper
/// creates is excluded from the measurement.
fn reference_compensation(drive: f32, character: Character) -> f32 {
    let mut input_power = 0.0_f64;
    let mut output_sum = 0.0_f64;
    let mut output_power = 0.0_f64;
    for point in 0..REFERENCE_POINTS {
        let phase = TAU * point as f64 / REFERENCE_POINTS as f64;
        let input = f64::from(REFERENCE_PEAK) * phase.sin();
        let output = f64::from(shape((input as f32) * drive, character));
        input_power += input * input;
        output_sum += output;
        output_power += output * output;
    }
    let point_count = REFERENCE_POINTS as f64;
    let output_mean = output_sum / point_count;
    let output_ac_power = output_power / point_count - output_mean * output_mean;
    if output_ac_power < MIN_REFERENCE_POWER {
        return 1.0;
    }
    ((input_power / point_count) / output_ac_power).sqrt() as f32
}

/// One-pole DC blocker, `y[n] = x[n] - x[n-1] + pole * y[n-1]`.
#[derive(Debug, Clone, Copy)]
struct DcBlocker {
    pole: f32,
    previous_input: f32,
    previous_output: f32,
}

impl DcBlocker {
    fn new(sample_rate_hz: f32) -> Self {
        let mut blocker = Self {
            pole: 0.0,
            previous_input: 0.0,
            previous_output: 0.0,
        };
        blocker.set_sample_rate(sample_rate_hz);
        blocker
    }

    fn set_sample_rate(&mut self, sample_rate_hz: f32) {
        let pole = 1.0 - std::f32::consts::TAU * DC_BLOCKER_CORNER_HZ / sample_rate_hz;
        self.pole = pole.clamp(0.0, 1.0);
    }

    fn reset(&mut self) {
        self.previous_input = 0.0;
        self.previous_output = 0.0;
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let mut output = input - self.previous_input + self.pole * self.previous_output;
        if output.abs() < DENORMAL_FLOOR {
            output = 0.0;
        }
        self.previous_input = input;
        self.previous_output = output;
        output
    }
}

/// Fixed delay line that compensates the oversampler's latency on the dry path.
#[derive(Debug, Clone)]
struct DryDelay {
    samples: [f32; LATENCY_FRAMES],
    position: usize,
}

impl DryDelay {
    fn new() -> Self {
        Self {
            samples: [0.0; LATENCY_FRAMES],
            position: 0,
        }
    }

    fn reset(&mut self) {
        self.samples.fill(0.0);
        self.position = 0;
    }

    /// Pushes `input` and returns the sample pushed [`LATENCY_FRAMES`] calls ago.
    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let output = self.samples[self.position];
        self.samples[self.position] = input;
        self.position += 1;
        if self.position == LATENCY_FRAMES {
            self.position = 0;
        }
        output
    }
}

/// The per-channel DSP state.
#[derive(Debug, Clone)]
struct ChannelState {
    oversampler: Oversampler2x,
    dry_delay: DryDelay,
    dc_blocker: DcBlocker,
}

impl ChannelState {
    fn new(sample_rate_hz: f32) -> Self {
        Self {
            oversampler: Oversampler2x::new(),
            dry_delay: DryDelay::new(),
            dc_blocker: DcBlocker::new(sample_rate_hz),
        }
    }

    fn reset(&mut self) {
        self.oversampler.reset();
        self.dry_delay.reset();
        self.dc_blocker.reset();
    }

    #[inline]
    fn process_sample(&mut self, input: f32, ramps: &mut Ramps, character: Character) -> f32 {
        let drive = ramps.drive.next();
        let wet_gain = ramps.wet_gain.next();
        let mix = ramps.mix.next();

        let dry = self.dry_delay.process(input);
        let shaped = self
            .oversampler
            .process_sample(input, |sample| shape(sample * drive, character));
        let wet = match character {
            Character::Symmetric => shaped,
            Character::Asymmetric => self.dc_blocker.process(shaped),
        } * wet_gain;
        dry * (1.0 - mix) + wet * mix
    }
}

/// The smoothed values shared by all channels.
#[derive(Debug, Clone, Copy)]
struct Ramps {
    drive: SmoothedValue,
    wet_gain: SmoothedValue,
    mix: SmoothedValue,
}

/// The settings the cached compensation was computed for.
#[derive(Debug, Clone, Copy, PartialEq)]
struct AppliedSettings {
    drive_db: f32,
    output_db: f32,
    character: Character,
}

/// Oversampled soft saturator with level compensation.
///
/// See the [module documentation](self) for the signal flow and the behaviour
/// of each parameter. All channels share the same settings.
#[derive(Debug)]
pub struct Saturator {
    params: SaturatorParams,
    channels: [ChannelState; MAX_CHANNELS],
    ramps: Ramps,
    applied: AppliedSettings,
}

impl Saturator {
    /// Creates a saturator with default parameters. Allocates.
    pub fn new() -> Self {
        Self::with_params(SaturatorParams::new())
    }

    /// Creates a saturator controlled by `params`. Allocates.
    pub fn with_params(params: SaturatorParams) -> Self {
        let applied = AppliedSettings {
            drive_db: params.drive_db.get(),
            output_db: params.output_db.get(),
            character: params.character.get(),
        };
        let ramps = Ramps {
            drive: SmoothedValue::new(db_to_linear(applied.drive_db), SMOOTHING_SECONDS),
            wet_gain: SmoothedValue::new(Self::wet_gain_for(&applied), SMOOTHING_SECONDS),
            mix: SmoothedValue::new(params.mix.get(), SMOOTHING_SECONDS),
        };
        Self {
            params,
            channels: std::array::from_fn(|_| ChannelState::new(DEFAULT_SAMPLE_RATE_HZ)),
            ramps,
            applied,
        }
    }

    /// Handles to the parameters for the control thread.
    pub fn params(&self) -> SaturatorParams {
        self.params.clone()
    }

    fn wet_gain_for(settings: &AppliedSettings) -> f32 {
        let compensation =
            reference_compensation(db_to_linear(settings.drive_db), settings.character);
        compensation * db_to_linear(settings.output_db)
    }

    /// Reads the parameters and retargets the ramps; recomputes the level
    /// compensation only when drive, output trim or character changed.
    fn follow_parameters(&mut self) {
        let requested = AppliedSettings {
            drive_db: self.params.drive_db.get(),
            output_db: self.params.output_db.get(),
            character: self.params.character.get(),
        };
        if requested != self.applied {
            if requested.character != self.applied.character {
                self.channels
                    .iter_mut()
                    .for_each(|channel| channel.dc_blocker.reset());
            }
            self.applied = requested;
            self.ramps
                .drive
                .set_target(db_to_linear(requested.drive_db));
            self.ramps
                .wet_gain
                .set_target(Self::wet_gain_for(&requested));
        }
        self.ramps.mix.set_target(self.params.mix.get());
    }
}

impl Default for Saturator {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Saturator {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.ramps.drive.prepare(spec.sample_rate);
        self.ramps.wet_gain.prepare(spec.sample_rate);
        self.ramps.mix.prepare(spec.sample_rate);
        self.applied = AppliedSettings {
            drive_db: self.params.drive_db.get(),
            output_db: self.params.output_db.get(),
            character: self.params.character.get(),
        };
        self.ramps
            .drive
            .set_target(db_to_linear(self.applied.drive_db));
        self.ramps
            .wet_gain
            .set_target(Self::wet_gain_for(&self.applied));
        self.ramps.mix.set_target(self.params.mix.get());
        self.ramps.drive.snap_to_target();
        self.ramps.wet_gain.snap_to_target();
        self.ramps.mix.snap_to_target();
        for channel in &mut self.channels {
            channel.dc_blocker.set_sample_rate(spec.sample_rate);
            channel.reset();
        }
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        let character = self.applied.character;
        let channel_count = buffer.channel_count().min(MAX_CHANNELS);
        for index in 0..channel_count {
            let mut ramps = self.ramps;
            let channel = &mut self.channels[index];
            for sample in buffer.channel_mut(index).iter_mut() {
                *sample = channel.process_sample(*sample, &mut ramps, character);
            }
        }
        self.ramps.drive.skip(frames);
        self.ramps.wet_gain.skip(frames);
        self.ramps.mix.skip(frames);
    }

    fn reset(&mut self) {
        self.ramps.drive.snap_to_target();
        self.ramps.wet_gain.snap_to_target();
        self.ramps.mix.snap_to_target();
        self.channels.iter_mut().for_each(ChannelState::reset);
    }

    fn latency_frames(&self) -> usize {
        LATENCY_FRAMES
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
    /// Frames skipped before measuring (a whole number of 1 kHz and 9 kHz cycles).
    const WARM_UP_FRAMES: usize = 960;
    /// Measurement length: integer cycles of 1 kHz and 9 kHz (10 Hz bin spacing).
    const MEASURE_FRAMES: usize = 4_800;

    fn saturator(drive_db: f32, mix: f32, character: Character) -> Saturator {
        let params = SaturatorParams::new();
        params.drive_db.set(drive_db);
        params.mix.set(mix);
        params.character.set(character);
        let mut saturator = Saturator::with_params(params);
        saturator.prepare(&SPEC);
        saturator
    }

    /// Runs `input` through `processor` in blocks of `block_size` frames.
    fn run(processor: &mut Saturator, input: &[f32], block_size: usize) -> Vec<f32> {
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
            .map(|index| {
                let phase =
                    TAU * f64::from(frequency_hz) * index as f64 / f64::from(SAMPLE_RATE_HZ);
                peak * phase.sin() as f32
            })
            .collect()
    }

    fn tone_amplitude(signal: &[f32], frequency_hz: f32) -> f32 {
        let mut real = 0.0_f64;
        let mut imaginary = 0.0_f64;
        for (index, sample) in signal.iter().enumerate() {
            let phase = TAU * f64::from(frequency_hz) * index as f64 / f64::from(SAMPLE_RATE_HZ);
            real += f64::from(*sample) * phase.cos();
            imaginary += f64::from(*sample) * phase.sin();
        }
        (2.0 * real.hypot(imaginary) / signal.len() as f64) as f32
    }

    fn rms(signal: &[f32]) -> f32 {
        let power: f64 = signal.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
        (power / signal.len() as f64).sqrt() as f32
    }

    fn to_db(ratio: f32) -> f32 {
        20.0 * ratio.max(1e-12).log10()
    }

    /// Total harmonic distortion at `fundamental_hz` over the first `harmonics`, in dB.
    fn thd_db(signal: &[f32], fundamental_hz: f32, harmonics: usize) -> f32 {
        let fundamental = tone_amplitude(signal, fundamental_hz);
        let distortion: f32 = (2..=harmonics)
            .map(|order| tone_amplitude(signal, fundamental_hz * order as f32).powi(2))
            .sum::<f32>()
            .sqrt();
        to_db(distortion / fundamental)
    }

    /// Energy outside the fundamental, relative to the fundamental, in dB. For a
    /// 9 kHz tone every distortion product above Nyquist lands here as aliasing.
    fn non_fundamental_db(signal: &[f32], fundamental_hz: f32) -> f32 {
        let fundamental = tone_amplitude(signal, fundamental_hz);
        let total_power = rms(signal).powi(2);
        let residual_power = (total_power - fundamental * fundamental / 2.0).max(0.0);
        to_db((2.0 * residual_power).sqrt() / fundamental)
    }

    #[test]
    fn drive_zero_mix_zero_is_the_exact_delayed_input() {
        let mut saturator = saturator(0.0, 0.0, Character::Symmetric);
        let input = sine(440.0, 0.8, 2_000);
        let output = run(&mut saturator, &input, 64);
        assert_eq!(saturator.latency_frames(), LATENCY_FRAMES);
        assert!(output[..LATENCY_FRAMES].iter().all(|s| *s == 0.0));
        for index in LATENCY_FRAMES..input.len() {
            assert_eq!(
                output[index].to_bits(),
                input[index - LATENCY_FRAMES].to_bits(),
                "frame {index}"
            );
        }
    }

    #[test]
    fn mix_zero_is_exact_whatever_the_drive() {
        let mut saturator = saturator(DRIVE_MAX_DB, 0.0, Character::Asymmetric);
        let input = sine(1_000.0, 0.5, 1_000);
        let output = run(&mut saturator, &input, 480);
        for index in LATENCY_FRAMES..input.len() {
            assert_eq!(output[index], input[index - LATENCY_FRAMES]);
        }
    }

    #[test]
    fn drive_creates_odd_harmonics() {
        let input = sine(1_000.0, REFERENCE_PEAK, WARM_UP_FRAMES + MEASURE_FRAMES);
        let mut thd = Vec::new();
        for drive_db in [0.0, 12.0, 24.0] {
            let mut saturator = saturator(drive_db, 1.0, Character::Symmetric);
            let output = run(&mut saturator, &input, 480);
            thd.push(thd_db(&output[WARM_UP_FRAMES..], 1_000.0, 9));
        }
        assert!(thd[0] < -35.0, "thd at 0 dB drive was {} dB", thd[0]);
        assert!(thd[1] > thd[0] + 15.0, "thd was {thd:?}");
        assert!(thd[2] > -20.0, "thd at 24 dB drive was {} dB", thd[2]);
    }

    #[test]
    fn symmetric_curve_has_no_even_harmonics() {
        let input = sine(1_000.0, REFERENCE_PEAK, WARM_UP_FRAMES + MEASURE_FRAMES);
        let mut saturator = saturator(12.0, 1.0, Character::Symmetric);
        let output = run(&mut saturator, &input, 480);
        let window = &output[WARM_UP_FRAMES..];
        let second = to_db(tone_amplitude(window, 2_000.0) / tone_amplitude(window, 1_000.0));
        let third = to_db(tone_amplitude(window, 3_000.0) / tone_amplitude(window, 1_000.0));
        assert!(second < -80.0, "second harmonic was {second} dB");
        assert!(third > -30.0, "third harmonic was {third} dB");
    }

    #[test]
    fn asymmetric_curve_adds_even_harmonics_without_dc() {
        // The DC blocker needs several time constants (16 ms each) to settle.
        const SETTLE_FRAMES: usize = 9_600;
        let input = sine(1_000.0, REFERENCE_PEAK, SETTLE_FRAMES + MEASURE_FRAMES);
        let mut saturator = saturator(12.0, 1.0, Character::Asymmetric);
        let output = run(&mut saturator, &input, 480);
        let window = &output[SETTLE_FRAMES..];
        let second = to_db(tone_amplitude(window, 2_000.0) / tone_amplitude(window, 1_000.0));
        assert!(second > -30.0, "second harmonic was {second} dB");
        let mean = window.iter().sum::<f32>() / window.len() as f32;
        assert!(mean.abs() < 1e-3, "dc offset was {mean}");
    }

    /// Aliasing of a 9 kHz tone through the saturator and through the bare shaper.
    fn aliasing_pair_db(drive_db: f32) -> (f32, f32) {
        const FUNDAMENTAL_HZ: f32 = 9_000.0;
        let input = sine(FUNDAMENTAL_HZ, 0.5, WARM_UP_FRAMES + MEASURE_FRAMES);
        let mut oversampled = saturator(drive_db, 1.0, Character::Symmetric);
        let output = run(&mut oversampled, &input, 480);
        let drive = db_to_linear(drive_db);
        let naive: Vec<f32> = input
            .iter()
            .map(|sample| shape(sample * drive, Character::Symmetric))
            .collect();
        (
            non_fundamental_db(&output[WARM_UP_FRAMES..], FUNDAMENTAL_HZ),
            non_fundamental_db(&naive[WARM_UP_FRAMES..], FUNDAMENTAL_HZ),
        )
    }

    #[test]
    fn oversampling_reduces_aliasing_at_moderate_drive() {
        const OVERSAMPLED_BOUND_DB: f32 = -40.0;
        const MIN_IMPROVEMENT_DB: f32 = 25.0;
        let (oversampled_db, naive_db) = aliasing_pair_db(12.0);
        assert!(
            oversampled_db < OVERSAMPLED_BOUND_DB,
            "aliasing with oversampling was {oversampled_db} dB"
        );
        assert!(
            oversampled_db < naive_db - MIN_IMPROVEMENT_DB,
            "oversampled {oversampled_db} dB vs naive {naive_db} dB"
        );
    }

    #[test]
    fn oversampling_still_helps_at_maximum_drive() {
        // At 24 dB the curve is close to a square wave, whose harmonics decay
        // slowly, so 2x oversampling can only gain a limited amount.
        const OVERSAMPLED_BOUND_DB: f32 = -18.0;
        const MIN_IMPROVEMENT_DB: f32 = 8.0;
        let (oversampled_db, naive_db) = aliasing_pair_db(DRIVE_MAX_DB);
        assert!(
            oversampled_db < OVERSAMPLED_BOUND_DB,
            "was {oversampled_db} dB"
        );
        assert!(
            oversampled_db < naive_db - MIN_IMPROVEMENT_DB,
            "oversampled {oversampled_db} dB vs naive {naive_db} dB"
        );
    }

    #[test]
    fn level_compensation_holds_for_the_reference_level() {
        const TOLERANCE_DB: f32 = 0.5;
        let input = sine(1_000.0, REFERENCE_PEAK, WARM_UP_FRAMES + MEASURE_FRAMES);
        let reference_rms = rms(&input[WARM_UP_FRAMES..]);
        for character in [Character::Symmetric, Character::Asymmetric] {
            for drive_db in [0.0, 6.0, 12.0, 18.0, 24.0] {
                let mut saturator = saturator(drive_db, 1.0, character);
                let output = run(&mut saturator, &input, 480);
                let level_db = to_db(rms(&output[WARM_UP_FRAMES..]) / reference_rms);
                assert!(
                    level_db.abs() < TOLERANCE_DB,
                    "{character:?} at {drive_db} dB drive changed the level by {level_db} dB"
                );
            }
        }
    }

    #[test]
    fn output_trim_scales_the_wet_signal() {
        let input = sine(1_000.0, REFERENCE_PEAK, WARM_UP_FRAMES + MEASURE_FRAMES);
        let mut untrimmed = saturator(12.0, 1.0, Character::Symmetric);
        let reference = rms(&run(&mut untrimmed, &input, 480)[WARM_UP_FRAMES..]);
        let mut trimmed = saturator(12.0, 1.0, Character::Symmetric);
        trimmed.params().output_db.set(-6.0);
        trimmed.prepare(&SPEC);
        let level = rms(&run(&mut trimmed, &input, 480)[WARM_UP_FRAMES..]);
        assert!((to_db(level / reference) + 6.0).abs() < 0.05);
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = sine(700.0, 0.4, 2_000);
        let reference = run(
            &mut saturator(12.0, 0.6, Character::Asymmetric),
            &input,
            480,
        );
        for block_size in [1, 7, 64, 333] {
            let output = run(
                &mut saturator(12.0, 0.6, Character::Asymmetric),
                &input,
                block_size,
            );
            assert_eq!(output, reference, "block size {block_size}");
        }
    }

    #[test]
    fn parameter_changes_are_click_free() {
        let mut saturator = saturator(0.0, 0.0, Character::Symmetric);
        let params = saturator.params();
        let input = sine(200.0, 0.5, 4_000);
        let mut output = run(&mut saturator, &input[..1_000], 100);
        params.mix.set(1.0);
        params.drive_db.set(24.0);
        output.extend(run(&mut saturator, &input[1_000..], 100));
        let largest_step = output
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0_f32, f32::max);
        // A 200 Hz sine of peak 0.5 moves by at most ~0.013 per frame; the saturated
        // wet path adds at most a few times that, never a jump of the signal size.
        assert!(largest_step < 0.1, "largest step was {largest_step}");
    }

    #[test]
    fn stereo_channels_are_independent() {
        let spec = ProcessSpec {
            channels: 2,
            ..SPEC
        };
        let params = SaturatorParams::new();
        params.drive_db.set(12.0);
        params.mix.set(1.0);
        let mut stereo = Saturator::with_params(params);
        stereo.prepare(&spec);
        let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
        buffer
            .channel_mut(0)
            .copy_from_slice(&sine(500.0, 0.3, MAX_FRAMES));
        buffer.channel_mut(1).fill(0.0);
        stereo.process(&mut buffer);
        assert!(buffer.channel(0).iter().any(|s| s.abs() > 0.01));
        assert!(buffer.channel(1).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn silence_never_leaves_denormals_or_dc() {
        for character in [Character::Symmetric, Character::Asymmetric] {
            let mut saturator = saturator(24.0, 1.0, character);
            let loud = sine(300.0, 0.9, 4_800);
            run(&mut saturator, &loud, 480);
            let silence = vec![0.0_f32; 48_000 * 4];
            let output = run(&mut saturator, &silence, 480);
            assert!(
                output.iter().all(|s| *s == 0.0 || s.is_normal()),
                "{character:?} produced a denormal"
            );
            assert!(output[output.len() - 1_000..].iter().all(|s| *s == 0.0));
        }
    }

    #[test]
    fn reset_clears_the_state() {
        let mut saturator = saturator(12.0, 1.0, Character::Asymmetric);
        run(&mut saturator, &sine(500.0, 0.5, 1_000), 100);
        saturator.reset();
        let output = run(&mut saturator, &vec![0.0; 256], 64);
        assert!(output.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn output_is_finite_for_extreme_input() {
        let mut saturator = saturator(DRIVE_MAX_DB, 1.0, Character::Asymmetric);
        let input: Vec<f32> = (0..2_000)
            .map(|index| if index % 2 == 0 { 100.0 } else { -100.0 })
            .collect();
        let output = run(&mut saturator, &input, 480);
        assert!(output.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn asymmetry_constants_match_their_definitions() {
        let offset = ASYMMETRY_BIAS.tanh();
        assert!((ASYMMETRY_GAIN - 1.0 / (1.0 - offset * offset)).abs() < 1e-5);
        assert_eq!(shape(0.0, Character::Asymmetric), 0.0);
    }

    #[test]
    fn character_param_round_trips() {
        let param = CharacterParam::new(Character::Symmetric);
        let handle = param.clone();
        handle.set(Character::Asymmetric);
        assert_eq!(param.get(), Character::Asymmetric);
    }

    /// Prints measured figures; run with `--ignored --nocapture`.
    #[test]
    #[ignore = "prints figures for the report"]
    fn print_measured_figures() {
        let input = sine(9_000.0, 0.5, WARM_UP_FRAMES + MEASURE_FRAMES);
        for drive_db in [12.0_f32, 24.0] {
            let mut oversampled = saturator(drive_db, 1.0, Character::Symmetric);
            let output = run(&mut oversampled, &input, 480);
            let drive = db_to_linear(drive_db);
            let naive: Vec<f32> = input
                .iter()
                .map(|sample| shape(sample * drive, Character::Symmetric))
                .collect();
            eprintln!(
                "9 kHz, {drive_db} dB drive: aliasing {:.1} dB oversampled, {:.1} dB naive",
                non_fundamental_db(&output[WARM_UP_FRAMES..], 9_000.0),
                non_fundamental_db(&naive[WARM_UP_FRAMES..], 9_000.0)
            );
        }
        let tone = sine(1_000.0, REFERENCE_PEAK, WARM_UP_FRAMES + MEASURE_FRAMES);
        for drive_db in [0.0_f32, 6.0, 12.0, 24.0] {
            let output = run(
                &mut saturator(drive_db, 1.0, Character::Symmetric),
                &tone,
                480,
            );
            eprintln!(
                "1 kHz, {drive_db} dB drive: THD {:.1} dB, level change {:.3} dB",
                thd_db(&output[WARM_UP_FRAMES..], 1_000.0, 9),
                to_db(rms(&output[WARM_UP_FRAMES..]) / rms(&tone[WARM_UP_FRAMES..]))
            );
        }
        for level in [0.02_f32, 0.1, 0.25, 0.5, 0.9] {
            let tone = sine(1_000.0, level, WARM_UP_FRAMES + MEASURE_FRAMES);
            let output = run(&mut saturator(12.0, 1.0, Character::Symmetric), &tone, 480);
            eprintln!(
                "1 kHz at {level}: 12 dB drive level change {:.2} dB",
                to_db(rms(&output[WARM_UP_FRAMES..]) / rms(&tone[WARM_UP_FRAMES..]))
            );
        }
    }
}
