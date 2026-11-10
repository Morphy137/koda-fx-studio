//! Pure level math: peak, RMS, dBFS and sample conversion. Allocation-free.

/// Floor used when printing dBFS so digital silence does not print `-inf`.
pub const MIN_DBFS: f64 = -120.0;
/// Peak above which a capture is considered to contain audio (-60 dBFS).
pub const NON_SILENT_PEAK_THRESHOLD: f32 = 0.001;
const PCM16_FULL_SCALE: f32 = 32_768.0;
const DECIBELS_PER_DECADE: f64 = 20.0;

/// Peak magnitude and sum of squares of a block of samples.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BlockLevels {
    pub peak: f32,
    pub sum_of_squares: f64,
}

impl BlockLevels {
    pub fn accumulate(&mut self, sample: f32) {
        let magnitude = sanitize_magnitude(sample);
        if magnitude > self.peak {
            self.peak = magnitude;
        }
        self.sum_of_squares += f64::from(magnitude) * f64::from(magnitude);
    }
}

/// Absolute value with NaN mapped to zero, so peaks stay comparable as integer bit patterns.
pub fn sanitize_magnitude(sample: f32) -> f32 {
    if sample.is_nan() { 0.0 } else { sample.abs() }
}

pub fn pcm16_to_f32(sample: i16) -> f32 {
    f32::from(sample) / PCM16_FULL_SCALE
}

pub fn rms(sum_of_squares: f64, sample_count: u64) -> f64 {
    if sample_count == 0 {
        return 0.0;
    }
    // Precision loss above 2^53 samples is irrelevant for a probe.
    (sum_of_squares / sample_count as f64).sqrt()
}

pub fn to_dbfs(linear: f64) -> f64 {
    if linear <= 0.0 {
        return MIN_DBFS;
    }
    (DECIBELS_PER_DECADE * linear.log10()).max(MIN_DBFS)
}

pub fn is_non_silent(peak: f32) -> bool {
    peak > NON_SILENT_PEAK_THRESHOLD
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f64 = 1e-9;

    #[test]
    fn accumulate_tracks_peak_and_energy() {
        let mut levels = BlockLevels::default();
        for sample in [0.5, -0.75, 0.25] {
            levels.accumulate(sample);
        }
        assert_eq!(levels.peak, 0.75);
        assert!((levels.sum_of_squares - (0.25 + 0.5625 + 0.0625)).abs() < TOLERANCE);
    }

    #[test]
    fn nan_samples_count_as_silence() {
        let mut levels = BlockLevels::default();
        levels.accumulate(f32::NAN);
        assert_eq!(levels, BlockLevels::default());
    }

    #[test]
    fn rms_of_full_scale_square_wave_is_one() {
        assert!((rms(4.0, 4) - 1.0).abs() < TOLERANCE);
        assert_eq!(rms(1.0, 0), 0.0);
    }

    #[test]
    fn dbfs_conversion_and_floor() {
        assert!((to_dbfs(1.0)).abs() < TOLERANCE);
        assert!((to_dbfs(0.1) + 20.0).abs() < TOLERANCE);
        assert_eq!(to_dbfs(0.0), MIN_DBFS);
        assert_eq!(to_dbfs(1e-12), MIN_DBFS);
    }

    #[test]
    fn pcm16_conversion_spans_minus_one_to_almost_one() {
        assert_eq!(pcm16_to_f32(i16::MIN), -1.0);
        assert_eq!(pcm16_to_f32(0), 0.0);
        assert!(pcm16_to_f32(i16::MAX) < 1.0);
    }

    #[test]
    fn silence_threshold() {
        assert!(!is_non_silent(0.0));
        assert!(!is_non_silent(NON_SILENT_PEAK_THRESHOLD));
        assert!(is_non_silent(0.01));
    }
}
