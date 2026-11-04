//! Decibel conversions and a simple gain stage.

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
}
