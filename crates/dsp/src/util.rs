//! Small real-time safe helpers shared by the DSP crates.

use std::f64::consts::TAU;

/// Largest magnitude accepted from an input sample.
pub const INPUT_LIMIT: f32 = 1_000.0;

/// Sample rate assumed when a host reports a nonsensical one.
pub const FALLBACK_SAMPLE_RATE_HZ: f32 = 48_000.0;

/// Magnitudes below this are flushed to zero in audio-rate state.
pub const DENORMAL_FLOOR: f32 = 1.0e-20;

/// Fraction of the sample rate from which a one-pole low-pass is fully open.
const OPEN_CUTOFF_RATIO: f32 = 0.49;

/// Non-finite input becomes silence; magnitude is limited to `limit`.
#[inline]
pub fn sanitize_sample_within(sample: f32, limit: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-limit, limit)
    } else {
        0.0
    }
}

/// [`sanitize_sample_within`] with the common [`INPUT_LIMIT`].
#[inline]
pub fn sanitize_sample(sample: f32) -> f32 {
    sanitize_sample_within(sample, INPUT_LIMIT)
}

/// Replaces a non-finite or non-positive rate with [`FALLBACK_SAMPLE_RATE_HZ`].
#[inline]
pub fn sanitize_sample_rate(sample_rate: f32) -> f32 {
    if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate
    } else {
        FALLBACK_SAMPLE_RATE_HZ
    }
}

/// Flushes values with a magnitude below `floor` to zero.
#[inline]
pub fn flush_below(value: f32, floor: f32) -> f32 {
    if value.abs() < floor { 0.0 } else { value }
}

/// [`flush_below`] with the common [`DENORMAL_FLOOR`].
#[inline]
pub fn flush_denormal(value: f32) -> f32 {
    flush_below(value, DENORMAL_FLOOR)
}

/// Coefficient `alpha` of the one-pole low-pass `y += alpha * (x - y)` for a cutoff in
/// hertz (raised to `min_cutoff_hz`). Returns `1.0` (no filtering) near Nyquist.
#[inline]
pub fn cutoff_to_alpha(cutoff_hz: f32, sample_rate: f32, min_cutoff_hz: f32) -> f32 {
    if cutoff_hz >= sample_rate * OPEN_CUTOFF_RATIO {
        return 1.0;
    }
    let omega = TAU * f64::from(cutoff_hz.max(min_cutoff_hz)) / f64::from(sample_rate);
    (1.0 - (-omega).exp()).clamp(0.0, 1.0) as f32
}

/// `sin(2 * pi * turns)` through a polynomial, accurate to `f32` precision (error below
/// `5e-7`) and far cheaper than the libm call. Meant for LFOs and windows, where `turns`
/// is a phase with a magnitude well inside the `i64` range.
#[inline]
pub fn sin_turns(turns: f64) -> f32 {
    // Nearest whole turn without a libm `round` call.
    let nearest = (turns + 0.5_f64.copysign(turns)) as i64;
    let mut fraction = (turns - nearest as f64) as f32;
    // Fold onto the first quadrant pair: sin(pi - a) == sin(a).
    if fraction > 0.25 {
        fraction = 0.5 - fraction;
    } else if fraction < -0.25 {
        fraction = -0.5 - fraction;
    }
    let angle = fraction * std::f32::consts::TAU;
    let square = angle * angle;
    let series = -1.666_666_7e-1
        + square
            * (8.333_333e-3
                + square * (-1.984_127e-4 + square * (2.755_732e-6 - square * 2.505_21e-8)));
    angle + angle * square * series
}

/// `cos(2 * pi * turns)`, see [`sin_turns`].
#[inline]
pub fn cos_turns(turns: f64) -> f32 {
    sin_turns(turns + 0.25)
}

/// Linear interpolation of a value that is only computed once per control interval.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinearSegment {
    value: f32,
    step: f32,
}

impl LinearSegment {
    /// Jumps to `value` and holds it.
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.step = 0.0;
    }

    /// Heads for `target`, reaching it after `frames` calls to [`advance`](Self::advance).
    #[inline]
    pub fn aim(&mut self, target: f32, frames: usize) {
        self.step = (target - self.value) / frames.max(1) as f32;
    }

    /// Returns the value for the current frame and moves to the next one.
    #[inline]
    pub fn advance(&mut self) -> f32 {
        let value = self.value;
        self.value += self.step;
        value
    }
}

/// Circular delay line with a power-of-two capacity and fractional reads.
///
/// It stores exactly what is pushed: callers sanitize or flush their input and clamp
/// the delay to the range they sized the line for.
#[derive(Debug, Clone)]
pub struct RingDelayLine {
    samples: Vec<f32>,
    mask: usize,
    write_pos: usize,
}

impl RingDelayLine {
    /// Allocates a silent line holding at least `min_frames` samples. Not real-time safe.
    pub fn new(min_frames: usize) -> Self {
        let capacity = min_frames.max(1).next_power_of_two();
        Self {
            samples: vec![0.0; capacity],
            mask: capacity - 1,
            write_pos: 0,
        }
    }

    /// Silences the line without reallocating.
    pub fn reset(&mut self) {
        self.samples.fill(0.0);
        self.write_pos = 0;
    }

    /// Appends one sample.
    #[inline]
    pub fn push(&mut self, sample: f32) {
        self.samples[self.write_pos] = sample;
        self.write_pos = (self.write_pos + 1) & self.mask;
    }

    /// Sample `frames_back` pushes ago: `1` is the most recently pushed one.
    #[inline]
    pub fn tap(&self, frames_back: usize) -> f32 {
        self.samples[self.write_pos.wrapping_sub(frames_back) & self.mask]
    }

    /// Linear interpolation between [`tap`](Self::tap) positions, so a delay of `1.0`
    /// is the most recently pushed sample. `delay_frames` must not be negative.
    #[inline]
    pub fn read_linear(&self, delay_frames: f32) -> f32 {
        let whole = delay_frames.floor() as usize;
        let frac = delay_frames - whole as f32;
        let near = self.tap(whole);
        let far = self.tap(whole + 1);
        near + frac * (far - near)
    }

    /// Like [`read_linear`](Self::read_linear), but a delay of `0.0` is the most
    /// recently pushed sample.
    #[inline]
    pub fn read_linear_from_latest(&self, delay_frames: f32) -> f32 {
        let whole = delay_frames.floor() as usize;
        let frac = delay_frames - whole as f32;
        let near = self.tap(whole + 1);
        let far = self.tap(whole + 2);
        near + frac * (far - near)
    }

    /// 4-point cubic Hermite read; `0.0` is the most recently pushed sample.
    /// `delay_frames` must be at least `1.0`.
    #[inline]
    pub fn read_cubic_from_latest(&self, delay_frames: f32) -> f32 {
        let whole = delay_frames.floor() as usize;
        let frac = delay_frames - whole as f32;

        let ym1 = self.tap(whole);
        let y0 = self.tap(whole + 1);
        let y1 = self.tap(whole + 2);
        let y2 = self.tap(whole + 3);

        let c0 = y0;
        let c1 = 0.5 * (y1 - ym1);
        let c2 = ym1 - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
        let c3 = 0.5 * (y2 - ym1) + 1.5 * (y0 - y1);

        ((c3 * frac + c2) * frac + c1) * frac + c0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line whose most recently pushed sample is `9.0`, the one before `8.0`, etc.
    fn ramp_line() -> RingDelayLine {
        let mut line = RingDelayLine::new(8);
        for value in 0..10 {
            line.push(value as f32);
        }
        line
    }

    #[test]
    fn sanitizers_reject_non_finite_values() {
        assert_eq!(sanitize_sample(f32::NAN), 0.0);
        assert_eq!(sanitize_sample(f32::INFINITY), 0.0);
        assert_eq!(sanitize_sample(5_000.0), INPUT_LIMIT);
        assert_eq!(sanitize_sample_within(-100.0, 16.0), -16.0);
        assert_eq!(sanitize_sample_rate(f32::NAN), FALLBACK_SAMPLE_RATE_HZ);
        assert_eq!(sanitize_sample_rate(-1.0), FALLBACK_SAMPLE_RATE_HZ);
        assert_eq!(sanitize_sample_rate(44_100.0), 44_100.0);
    }

    #[test]
    fn flush_zeroes_only_tiny_values() {
        assert_eq!(flush_denormal(1.0e-21), 0.0);
        assert_eq!(flush_denormal(-1.0e-19), -1.0e-19);
        assert_eq!(flush_below(1.0e-21, 1.0e-24), 1.0e-21);
    }

    #[test]
    fn cutoff_maps_to_a_one_pole_coefficient() {
        assert_eq!(cutoff_to_alpha(30_000.0, 48_000.0, 20.0), 1.0);
        let alpha = cutoff_to_alpha(1_000.0, 48_000.0, 20.0);
        assert!((alpha - (1.0 - (-core::f32::consts::TAU / 48.0).exp())).abs() < 1.0e-6);
        assert_eq!(
            cutoff_to_alpha(1.0, 48_000.0, 20.0),
            cutoff_to_alpha(20.0, 48_000.0, 20.0)
        );
    }

    #[test]
    fn taps_count_back_from_the_latest_sample() {
        let line = ramp_line();
        assert_eq!(line.tap(1), 9.0);
        assert_eq!(line.tap(4), 6.0);
    }

    #[test]
    fn fractional_reads_interpolate_a_ramp_exactly() {
        let line = ramp_line();
        assert_eq!(line.read_linear(1.0), 9.0);
        assert_eq!(line.read_linear(2.5), 7.5);
        assert_eq!(line.read_linear_from_latest(0.0), 9.0);
        assert_eq!(line.read_linear_from_latest(2.25), 6.75);
        assert!((line.read_cubic_from_latest(2.25) - 6.75).abs() < 1.0e-6);
    }

    #[test]
    fn polynomial_sine_matches_libm() {
        for index in -40_000..=40_000 {
            let turns = f64::from(index) * 1.0e-4 + 1.3e-6;
            let exact = (turns * TAU).sin() as f32;
            assert!((sin_turns(turns) - exact).abs() < 5.0e-7, "{turns}");
            let exact = (turns * TAU).cos() as f32;
            assert!((cos_turns(turns) - exact).abs() < 5.0e-7, "{turns}");
        }
    }

    #[test]
    fn linear_segment_lands_on_its_target() {
        let mut segment = LinearSegment::default();
        segment.snap(1.0);
        assert_eq!(segment.advance(), 1.0);
        segment.aim(3.0, 4);
        let values: Vec<f32> = (0..5).map(|_| segment.advance()).collect();
        assert_eq!(values, [1.0, 1.5, 2.0, 2.5, 3.0]);
    }

    #[test]
    fn reset_silences_the_line() {
        let mut line = ramp_line();
        line.reset();
        assert_eq!(line.read_linear(3.5), 0.0);
    }
}
