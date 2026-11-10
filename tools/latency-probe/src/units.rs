//! Conversions between frames, milliseconds and WASAPI 100-ns units (HNS).

const MILLISECONDS_PER_SECOND: f64 = 1_000.0;
const HNS_PER_SECOND: f64 = 10_000_000.0;
const HNS_PER_MILLISECOND: f64 = 10_000.0;

/// Duration in milliseconds of `frames` audio frames at `sample_rate` Hz.
pub fn frames_to_ms(frames: f64, sample_rate: u32) -> f64 {
    if sample_rate == 0 {
        return 0.0;
    }
    frames * MILLISECONDS_PER_SECOND / f64::from(sample_rate)
}

/// Number of frames (fractional) spanned by `milliseconds` at `sample_rate` Hz.
#[cfg(test)]
pub fn ms_to_frames(milliseconds: f64, sample_rate: u32) -> f64 {
    milliseconds * f64::from(sample_rate) / MILLISECONDS_PER_SECOND
}

pub fn hns_to_ms(hns: i64) -> f64 {
    hns as f64 / HNS_PER_MILLISECOND
}

/// Rounds an HNS duration to a whole number of frames; non-positive durations give zero.
pub fn hns_to_frames(hns: i64, sample_rate: u32) -> u32 {
    if hns <= 0 {
        return 0;
    }
    (hns as f64 / HNS_PER_SECOND * f64::from(sample_rate)).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    #[test]
    fn converts_frames_to_milliseconds() {
        assert!((frames_to_ms(480.0, SAMPLE_RATE) - 10.0).abs() < 1e-9);
        assert!((frames_to_ms(128.0, SAMPLE_RATE) - 2.666_666_7).abs() < 1e-6);
    }

    #[test]
    fn zero_sample_rate_gives_zero_milliseconds() {
        assert_eq!(frames_to_ms(100.0, 0), 0.0);
    }

    #[test]
    fn converts_milliseconds_to_frames() {
        assert!((ms_to_frames(10.0, SAMPLE_RATE) - 480.0).abs() < 1e-9);
    }

    #[test]
    fn converts_hns_to_milliseconds() {
        assert!((hns_to_ms(100_000) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn converts_hns_to_rounded_frames() {
        assert_eq!(hns_to_frames(100_000, SAMPLE_RATE), 480);
        assert_eq!(hns_to_frames(26_667, SAMPLE_RATE), 128);
        assert_eq!(hns_to_frames(-5, SAMPLE_RATE), 0);
    }
}
