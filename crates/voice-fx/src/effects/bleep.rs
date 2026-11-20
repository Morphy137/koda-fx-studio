//! TV censor bleep generator with hold trigger and smooth crossfade.
//!
//! [`Bleep`] replaces the incoming voice completely with a pure sinusoidal
//! censor tone when active (`mode >= 0.5 || params.is_held()`), using a
//! click-free 5 ms crossfade on entry and release.
//!
//! # Signal flow
//!
//! ```text
//! input ──────────────┬─► (5 ms crossfade: active ? tone : input) ─► output
//! [sine(frequency_hz)]┘
//! ```
//!
//! * **Latency:** `0` frames.
//! * **Bypass:** when inactive and the 5 ms release crossfade has settled at
//!   `0.0`, the buffer is left untouched (bit-exact bypass).
//! * **Click-free:** activation/release crossfades over [`CROSSFADE_SECONDS`]
//!   (`5 ms`), while `frequency_hz` and `level_db` glide over
//!   [`SMOOTHING_SECONDS`].

use std::f64::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use fs_dsp::gain::db_to_linear;
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Minimum mode value (`0.0` = hold-activated).
pub const MODE_MIN: f32 = 0.0;
/// Maximum mode value (`1.0` = always active).
pub const MODE_MAX: f32 = 1.0;
/// Default mode value (`0.0` = hold-activated).
pub const MODE_DEFAULT: f32 = 0.0;
/// Lowest censor tone frequency, in hertz.
pub const FREQUENCY_MIN_HZ: f32 = 400.0;
/// Highest censor tone frequency, in hertz.
pub const FREQUENCY_MAX_HZ: f32 = 2_500.0;
/// Default censor tone frequency, in hertz (classic 1 kHz broadcast bleep).
pub const FREQUENCY_DEFAULT_HZ: f32 = 1_000.0;
/// Minimum bleep tone level, in dBFS.
pub const LEVEL_MIN_DB: f32 = -24.0;
/// Maximum bleep tone level, in dBFS.
pub const LEVEL_MAX_DB: f32 = -3.0;
/// Default bleep tone level, in dBFS.
pub const LEVEL_DEFAULT_DB: f32 = -12.0;

/// Duration of the voice-to-bleep crossfade, in seconds (5 ms).
pub const CROSSFADE_SECONDS: f32 = 0.005;
/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const INPUT_LIMIT: f32 = 1_000.0;

/// Lock-free parameters and moment-hold state for [`Bleep`].
#[derive(Debug, Clone)]
pub struct BleepParams {
    /// Activation mode (`0.0` = hold-to-bleep, `1.0` = always bleeping).
    pub mode: FloatParam,
    /// Sine tone frequency in hertz (`FREQUENCY_MIN_HZ..=FREQUENCY_MAX_HZ`).
    pub frequency_hz: FloatParam,
    /// Sine tone output level in dBFS (`LEVEL_MIN_DB..=LEVEL_MAX_DB`).
    pub level_db: FloatParam,
    held: Arc<AtomicBool>,
}

impl BleepParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            mode: FloatParam::new(MODE_DEFAULT, MODE_MIN, MODE_MAX),
            frequency_hz: FloatParam::new(FREQUENCY_DEFAULT_HZ, FREQUENCY_MIN_HZ, FREQUENCY_MAX_HZ),
            level_db: FloatParam::new(LEVEL_DEFAULT_DB, LEVEL_MIN_DB, LEVEL_MAX_DB),
            held: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Sets the momentary censor-hold state from the control thread. Wait-free.
    pub fn set_held(&self, held: bool) {
        self.held.store(held, Ordering::Relaxed);
    }

    /// Returns whether the momentary censor-hold button/hotkey is currently pressed. Wait-free.
    pub fn is_held(&self) -> bool {
        self.held.load(Ordering::Relaxed)
    }

    #[inline]
    fn is_active(&self) -> bool {
        self.mode.get() >= 0.5 || self.is_held()
    }
}

impl Default for BleepParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Censor bleep processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct Bleep {
    params: BleepParams,
    sample_rate: f32,
    phase: f64,
    frequency_hz: SmoothedValue,
    level_db: SmoothedValue,
    crossfade: SmoothedValue,
}

impl Bleep {
    /// Creates a censor bleep effect with default parameters, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(BleepParams::new())
    }

    /// Creates a censor bleep effect controlled by `params`. Allocates.
    pub fn with_params(params: BleepParams) -> Self {
        let initial_freq = params.frequency_hz.get();
        let initial_level = params.level_db.get();
        let initial_fade = if params.is_active() { 1.0 } else { 0.0 };
        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            phase: 0.0,
            frequency_hz: SmoothedValue::new(initial_freq, SMOOTHING_SECONDS),
            level_db: SmoothedValue::new(initial_level, SMOOTHING_SECONDS),
            crossfade: SmoothedValue::new(initial_fade, CROSSFADE_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> BleepParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.frequency_hz.set_target(self.params.frequency_hz.get());
        self.level_db.set_target(self.params.level_db.get());
        let active_target = if self.params.is_active() { 1.0 } else { 0.0 };
        self.crossfade.set_target(active_target);
    }
}

impl Default for Bleep {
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

impl Processor for Bleep {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.frequency_hz.prepare(self.sample_rate);
        self.level_db.prepare(self.sample_rate);
        self.crossfade.prepare(self.sample_rate);

        self.follow_parameters();
        self.frequency_hz.snap_to_target();
        self.level_db.snap_to_target();
        self.crossfade.snap_to_target();
        self.phase = 0.0;
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.crossfade.is_smoothing() && self.crossfade.current() == 0.0 {
            self.frequency_hz.skip(frames);
            self.level_db.skip(frames);
            return;
        }

        let inv_sample_rate = 1.0 / f64::from(self.sample_rate);
        let (left, right) = buffer.split_stereo_mut();
        for (frame, left_sample) in left.iter_mut().enumerate().take(frames) {
            let freq_hz = self.frequency_hz.next();
            let level_db = self.level_db.next();
            let fade = self.crossfade.next();

            let tone = (self.phase * TAU).sin() as f32 * db_to_linear(level_db);
            self.phase += f64::from(freq_hz) * inv_sample_rate;
            if self.phase >= 1.0 {
                self.phase -= self.phase.floor();
            }

            if fade == 0.0 {
                continue;
            }

            let dry_left = sanitize_sample(*left_sample);
            *left_sample = if fade >= 1.0 {
                tone
            } else {
                dry_left * (1.0 - fade) + tone * fade
            };

            if let Some(right_sample) = right.get_mut(frame) {
                let dry_right = sanitize_sample(*right_sample);
                *right_sample = if fade >= 1.0 {
                    tone
                } else {
                    dry_right * (1.0 - fade) + tone * fade
                };
            }
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.follow_parameters();
        self.frequency_hz.snap_to_target();
        self.level_db.snap_to_target();
        self.crossfade.snap_to_target();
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

    fn make_bleep(mode: f32, frequency_hz: f32, level_db: f32, channels: usize) -> Bleep {
        let params = BleepParams::new();
        params.mode.set(mode);
        params.frequency_hz.set(frequency_hz);
        params.level_db.set(level_db);
        let mut bleep = Bleep::with_params(params);
        bleep.prepare(&ProcessSpec { channels, ..SPEC });
        bleep
    }

    fn run_mono(processor: &mut Bleep, input: &[f32], block_size: usize) -> Vec<f32> {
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
    fn inactive_bleep_is_bit_exact_bypass() {
        let mut bleep = make_bleep(0.0, 1_000.0, -12.0, 1);
        assert_eq!(bleep.latency_frames(), 0);
        assert!(!bleep.params().is_held());
        let mut input = sine(300.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut bleep, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn active_mode_replaces_voice_completely_with_sine_at_target_frequency_and_level() {
        let mut bleep = make_bleep(1.0, 1_000.0, -6.0, 1);
        let voice = sine(250.0, 0.9, 4_800);
        let output = run_mono(&mut bleep, &voice, 480);

        let expected_peak = db_to_linear(-6.0);
        let bleep_amp = tone_amplitude(&output, 1_000.0);
        let voice_leak = tone_amplitude(&output, 250.0);

        assert!(
            (bleep_amp - expected_peak).abs() < 0.005,
            "expected bleep amplitude {expected_peak}, got {bleep_amp}"
        );
        assert!(
            voice_leak < 1e-4,
            "expected complete voice replacement, got leak {voice_leak}"
        );
    }

    #[test]
    fn held_trigger_engages_and_releases_with_5ms_crossfade_back_to_bypass() {
        let mut bleep = make_bleep(0.0, 1_000.0, -12.0, 1);
        let params = bleep.params();
        let voice = sine(250.0, 0.5, 1_200);

        // Engage hold: 5 ms at 48 kHz = 240 frames.
        params.set_held(true);
        assert!(params.is_held());
        let engaged = run_mono(&mut bleep, &voice, 240);
        let post_fade_voice = tone_amplitude(&engaged[240..], 250.0);
        let post_fade_bleep = tone_amplitude(&engaged[240..], 1_000.0);
        assert!(post_fade_voice < 1e-4);
        assert!((post_fade_bleep - db_to_linear(-12.0)).abs() < 0.01);

        // Release hold: after 240 frames, crossfade reaches 0.0 and returns to bit-exact bypass.
        params.set_held(false);
        assert!(!params.is_held());
        let _release_fade = run_mono(&mut bleep, &voice[..480], 240);

        let mut bypass_probe = sine(250.0, 0.5, 480);
        bypass_probe[0] = -0.0;
        let bypassed = run_mono(&mut bleep, &bypass_probe, 240);
        for (out, inp) in bypassed.iter().zip(&bypass_probe) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn full_scale_and_extreme_inputs_stay_finite_and_bounded() {
        let mut bleep = make_bleep(0.0, FREQUENCY_MAX_HZ, LEVEL_MAX_DB, 1);
        bleep.params().set_held(true);
        let input = vec![
            1.0,
            -1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1.0e20,
            -1.0e20,
        ];
        let output = run_mono(&mut bleep, &input, 7);
        assert!(
            output
                .iter()
                .all(|s| s.is_finite() && s.abs() <= INPUT_LIMIT)
        );
    }

    #[test]
    fn stereo_replaces_both_channels_with_censor_tone() {
        let mut stereo = make_bleep(1.0, 800.0, -12.0, 2);
        let left_in = sine(200.0, 0.6, 480);
        let right_in = sine(350.0, 0.4, 480);

        let mut buf = AudioBuffer::new(2, 480);
        buf.channel_mut(0).copy_from_slice(&left_in);
        buf.channel_mut(1).copy_from_slice(&right_in);
        stereo.process(&mut buf);

        assert_eq!(buf.channel(0), buf.channel(1));
        assert!((tone_amplitude(buf.channel(0), 800.0) - db_to_linear(-12.0)).abs() < 0.01);
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(320.0, 0.6, 2_000);
        let reference = run_mono(&mut make_bleep(1.0, 1_200.0, -9.0, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(&mut make_bleep(1.0, 1_200.0, -9.0, 1), &input, block);
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn engagement_and_parameter_changes_are_click_free() {
        let mut bleep = make_bleep(0.0, 600.0, -18.0, 1);
        let params = bleep.params();
        let input = sine(180.0, 0.4, 4_000);
        let mut output = run_mono(&mut bleep, &input[..1_000], 100);
        params.set_held(true);
        params.frequency_hz.set(1_400.0);
        params.level_db.set(-6.0);
        output.extend(run_mono(&mut bleep, &input[1_000..2_500], 100));
        params.set_held(false);
        output.extend(run_mono(&mut bleep, &input[2_500..], 100));

        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.15, "largest step was {max_step}");
    }
}
