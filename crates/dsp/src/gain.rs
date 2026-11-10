//! Decibel conversions and gain stages.

use crate::param::FloatParam;
use crate::processor::{AudioBuffer, ProcessSpec, Processor};
use crate::smoothing::SmoothedValue;

/// Level treated as digital silence; avoids `-inf` and denormal values.
pub const SILENCE_DB: f32 = -120.0;

/// Converts decibels to a linear amplitude factor.
#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    if db <= SILENCE_DB {
        return 0.0;
    }
    10.0_f32.powf(db / 20.0)
}

/// Converts a linear amplitude factor to decibels, clamped at [`SILENCE_DB`].
#[inline]
pub fn linear_to_db(linear: f32) -> f32 {
    if linear <= 0.0 {
        return SILENCE_DB;
    }
    (20.0 * linear.log10()).max(SILENCE_DB)
}

/// Applies a constant gain in place.
pub fn apply_gain(buffer: &mut [f32], gain_db: f32) {
    let factor = db_to_linear(gain_db);
    buffer.iter_mut().for_each(|sample| *sample *= factor);
}

/// Upper bound of [`GainProcessor`]'s parameter, in dB.
pub const GAIN_MAX_DB: f32 = 24.0;

/// Time [`GainProcessor`] takes to glide to a new gain, in seconds.
pub const GAIN_RAMP_SECONDS: f32 = 0.020;

/// Linear gain at which the processor is a bit-exact pass-through.
const UNITY_GAIN: f32 = 1.0;

/// A smoothed gain stage driven by a lock-free dB parameter.
///
/// The parameter range is `SILENCE_DB..=GAIN_MAX_DB`; a value at or below
/// [`SILENCE_DB`] mutes. Gain changes ramp linearly in amplitude over
/// [`GAIN_RAMP_SECONDS`]. At 0 dB with no ramp in progress the buffer is left
/// untouched.
#[derive(Debug)]
pub struct GainProcessor {
    gain_db: FloatParam,
    smoothed_gain: SmoothedValue,
    applied_db: f32,
}

impl GainProcessor {
    /// Creates a gain stage starting at `initial_db`. Allocates (parameter handle).
    pub fn new(initial_db: f32) -> Self {
        let gain_db = FloatParam::new(initial_db, SILENCE_DB, GAIN_MAX_DB);
        let applied_db = gain_db.get();
        Self {
            smoothed_gain: SmoothedValue::new(db_to_linear(applied_db), GAIN_RAMP_SECONDS),
            gain_db,
            applied_db,
        }
    }

    /// Handle to the gain parameter (dB) for the control thread.
    pub fn gain_param(&self) -> FloatParam {
        self.gain_db.clone()
    }

    /// Linear gain at the current position of the ramp.
    pub fn current_gain(&self) -> f32 {
        self.smoothed_gain.current()
    }

    fn follow_parameter(&mut self) {
        let requested_db = self.gain_db.get();
        if requested_db == self.applied_db {
            return;
        }
        self.applied_db = requested_db;
        self.smoothed_gain.set_target(db_to_linear(requested_db));
    }
}

impl Processor for GainProcessor {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.smoothed_gain.prepare(spec.sample_rate);
        self.applied_db = self.gain_db.get();
        self.smoothed_gain.set_target(db_to_linear(self.applied_db));
        self.smoothed_gain.snap_to_target();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameter();
        if !self.smoothed_gain.is_smoothing() {
            let gain = self.smoothed_gain.current();
            if gain == UNITY_GAIN {
                return;
            }
            for channel in 0..buffer.channel_count() {
                buffer
                    .channel_mut(channel)
                    .iter_mut()
                    .for_each(|sample| *sample *= gain);
            }
            return;
        }
        for channel in 0..buffer.channel_count() {
            let mut ramp = self.smoothed_gain;
            buffer
                .channel_mut(channel)
                .iter_mut()
                .for_each(|sample| *sample *= ramp.next());
        }
        self.smoothed_gain.skip(buffer.frames());
    }

    fn reset(&mut self) {
        self.smoothed_gain.snap_to_target();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPSILON: f32 = 1e-4;

    #[test]
    fn zero_db_is_unity() {
        assert!((db_to_linear(0.0) - 1.0).abs() < EPSILON);
    }

    #[test]
    fn minus_six_db_halves_amplitude() {
        assert!((db_to_linear(-6.0206) - 0.5).abs() < EPSILON);
    }

    #[test]
    fn round_trip() {
        for db in [-60.0, -12.0, 0.0, 6.0, 12.0] {
            assert!((linear_to_db(db_to_linear(db)) - db).abs() < EPSILON);
        }
    }

    #[test]
    fn silence_is_clamped() {
        assert_eq!(linear_to_db(0.0), SILENCE_DB);
        assert_eq!(db_to_linear(SILENCE_DB), 0.0);
    }

    #[test]
    fn apply_gain_scales_buffer() {
        let mut buffer = [1.0, -1.0, 0.5];
        apply_gain(&mut buffer, -6.0206);
        assert!((buffer[0] - 0.5).abs() < EPSILON);
        assert!((buffer[1] + 0.5).abs() < EPSILON);
        assert!((buffer[2] - 0.25).abs() < EPSILON);
    }

    const SPEC: ProcessSpec = ProcessSpec {
        sample_rate: 48_000.0,
        max_block_frames: 2_048,
        channels: 2,
    };

    fn prepared_gain(db: f32) -> GainProcessor {
        let mut gain = GainProcessor::new(db);
        gain.prepare(&SPEC);
        gain
    }

    fn filled(value: f32, frames: usize) -> AudioBuffer {
        let mut buffer = AudioBuffer::new(2, SPEC.max_block_frames);
        buffer.set_frames(frames);
        buffer.channel_mut(0).fill(value);
        buffer.channel_mut(1).fill(value);
        buffer
    }

    #[test]
    fn processor_at_zero_db_is_bit_exact() {
        let mut gain = prepared_gain(0.0);
        let mut buffer = filled(0.123_456_79, 512);
        let expected = buffer.channel(0).to_vec();
        gain.process(&mut buffer);
        assert!(
            buffer
                .channel(0)
                .iter()
                .zip(&expected)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn processor_applies_static_gain_to_all_channels() {
        let mut gain = prepared_gain(-6.0206);
        let mut buffer = filled(1.0, 64);
        gain.process(&mut buffer);
        assert!((buffer.channel(0)[63] - 0.5).abs() < EPSILON);
        assert!((buffer.channel(1)[0] - 0.5).abs() < EPSILON);
    }

    #[test]
    fn parameter_change_ramps_without_jump() {
        let mut gain = prepared_gain(0.0);
        let param = gain.gain_param();
        param.set(SILENCE_DB);
        let mut buffer = filled(1.0, 1_920);
        gain.process(&mut buffer);
        let out = buffer.channel(0);
        assert!(out[0] > 0.99);
        assert!(out.windows(2).all(|pair| pair[1] <= pair[0]));
        assert_eq!(out[1_919], 0.0);
    }

    #[test]
    fn parameter_is_clamped_to_range() {
        let gain = GainProcessor::new(100.0);
        assert_eq!(gain.gain_param().get(), GAIN_MAX_DB);
    }

    #[test]
    fn silence_level_mutes() {
        let mut gain = prepared_gain(SILENCE_DB);
        let mut buffer = filled(1.0, 64);
        gain.process(&mut buffer);
        assert!(buffer.channel(0).iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn long_silence_leaves_finite_output_and_normal_state() {
        let mut gain = prepared_gain(-20.0);
        let param = gain.gain_param();
        let mut buffer = filled(0.0, 1_024);
        for block in 0..2_000 {
            param.set(if block % 2 == 0 { -90.0 } else { -20.0 });
            gain.process(&mut buffer);
            assert!(buffer.channel(0).iter().all(|sample| sample.is_finite()));
        }
        let state = gain.current_gain();
        assert!(state == 0.0 || state.is_normal());
        assert!(buffer.channel(0).iter().all(|sample| *sample == 0.0));
    }
}
