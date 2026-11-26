//! Biquad filter sections and coefficient design (RBJ cookbook).
//!
//! [`BiquadCoefficients`] holds the normalised coefficients of one second-order
//! section and can evaluate its exact frequency response (usable off the audio
//! thread, e.g. to draw an EQ curve). [`Biquad`] runs one section in transposed
//! direct form II.
//!
//! # Parameter clamps
//! The designs never fail: inputs are clamped so coefficients are always finite
//! and the section is stable.
//! - sample rate: [`MIN_SAMPLE_RATE_HZ`]..=[`MAX_SAMPLE_RATE_HZ`] (NaN becomes 48 kHz)
//! - frequency: [`MIN_FREQUENCY_HZ`]..=`0.49 * sample_rate` (NaN becomes 1 kHz)
//! - Q: [`MIN_Q`]..=[`MAX_Q`] (NaN becomes 1/sqrt(2))
//! - gain: +/-[`MAX_GAIN_DB`] (NaN becomes 0 dB)

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

/// Lowest sample rate the designs accept, in hertz.
pub const MIN_SAMPLE_RATE_HZ: f32 = 8_000.0;
/// Highest sample rate the designs accept, in hertz.
pub const MAX_SAMPLE_RATE_HZ: f32 = 192_000.0;
/// Lowest design frequency, in hertz. Keeps `f32` coefficients stable at 192 kHz.
pub const MIN_FREQUENCY_HZ: f32 = 20.0;
/// Smallest quality factor accepted by the designs.
pub const MIN_Q: f32 = 0.05;
/// Largest quality factor accepted by the designs.
pub const MAX_Q: f32 = 100.0;
/// Largest absolute gain accepted by the peaking and shelving designs, in dB.
pub const MAX_GAIN_DB: f32 = 60.0;

/// Highest design frequency as a fraction of the sample rate (just below Nyquist).
const MAX_FREQUENCY_FRACTION: f64 = 0.49;
/// Sample rate used when the caller passes NaN, in hertz.
const FALLBACK_SAMPLE_RATE_HZ: f64 = 48_000.0;
/// Frequency used when the caller passes NaN, in hertz.
const FALLBACK_FREQUENCY_HZ: f64 = 1_000.0;
/// Divisor turning a gain in dB into the cookbook's `A` exponent (`A = 10^(dB/40)`).
const DB_PER_AMPLITUDE_EXPONENT: f64 = 40.0;
/// Smallest power ratio reported by `magnitude_db`, avoiding `-inf`.
const MIN_RESPONSE_POWER: f64 = 1e-24;
/// Largest absolute value reported by `magnitude_db`, in dB.
const MAX_RESPONSE_DB: f64 = 240.0;
/// Minimum distance kept from the edge of the stability triangle after
/// narrowing to `f32` (a few `f32` ulps near 2.0).
const STABILITY_MARGIN: f32 = 3e-7;
/// Filter state magnitudes below this are flushed to zero to avoid denormals.
const DENORMAL_FLUSH_THRESHOLD: f64 = 1e-30;

/// The filter designs offered by [`BiquadCoefficients::design`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BiquadFilterKind {
    /// Second-order low-pass.
    LowPass,
    /// Second-order high-pass.
    HighPass,
    /// Band-pass with constant 0 dB peak gain.
    BandPass,
    /// Notch (band-reject).
    Notch,
    /// Peaking bell with gain.
    Peaking,
    /// Low shelf with gain.
    LowShelf,
    /// High shelf with gain.
    HighShelf,
}

impl BiquadFilterKind {
    /// Every design, in display order.
    pub const ALL: [BiquadFilterKind; 7] = [
        BiquadFilterKind::LowPass,
        BiquadFilterKind::HighPass,
        BiquadFilterKind::BandPass,
        BiquadFilterKind::Notch,
        BiquadFilterKind::Peaking,
        BiquadFilterKind::LowShelf,
        BiquadFilterKind::HighShelf,
    ];

    /// True for the designs whose response depends on a gain (bell and shelves).
    pub fn uses_gain(self) -> bool {
        matches!(self, Self::Peaking | Self::LowShelf | Self::HighShelf)
    }
}

/// Normalised coefficients of one biquad section (`a0` is 1):
/// `y = b0 x + b1 x1 + b2 x2 - a1 y1 - a2 y2`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiquadCoefficients {
    /// Feed-forward coefficient for the current sample.
    pub b0: f32,
    /// Feed-forward coefficient for the previous sample.
    pub b1: f32,
    /// Feed-forward coefficient for the sample before that.
    pub b2: f32,
    /// Feedback coefficient for the previous output.
    pub a1: f32,
    /// Feedback coefficient for the output before that.
    pub a2: f32,
}

/// Intermediate values shared by all cookbook designs.
struct Prototype {
    cos_w0: f64,
    alpha: f64,
}

impl Prototype {
    fn new(sample_rate: f32, frequency_hz: f32, q: f32) -> Self {
        let sample_rate = sanitize_sample_rate(sample_rate);
        let max_frequency = sample_rate * MAX_FREQUENCY_FRACTION;
        let frequency = sanitize(
            f64::from(frequency_hz),
            f64::from(MIN_FREQUENCY_HZ),
            max_frequency,
            FALLBACK_FREQUENCY_HZ,
        );
        let q = sanitize(
            f64::from(q),
            f64::from(MIN_Q),
            f64::from(MAX_Q),
            FRAC_1_SQRT_2,
        );
        let w0 = TAU * frequency / sample_rate;
        Self {
            cos_w0: w0.cos(),
            alpha: w0.sin() / (2.0 * q),
        }
    }
}

/// Clamps `value` into `min..=max`, replacing NaN with `fallback`.
fn sanitize(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_nan() {
        return fallback;
    }
    value.clamp(min, max)
}

fn sanitize_sample_rate(sample_rate: f32) -> f64 {
    sanitize(
        f64::from(sample_rate),
        f64::from(MIN_SAMPLE_RATE_HZ),
        f64::from(MAX_SAMPLE_RATE_HZ),
        FALLBACK_SAMPLE_RATE_HZ,
    )
}

/// Cookbook amplitude factor `A` for a gain in dB.
fn shelf_amplitude(gain_db: f32) -> f64 {
    let gain = sanitize(
        f64::from(gain_db),
        -f64::from(MAX_GAIN_DB),
        f64::from(MAX_GAIN_DB),
        0.0,
    );
    10.0_f64.powf(gain / DB_PER_AMPLITUDE_EXPONENT)
}

impl BiquadCoefficients {
    /// Pass-through section.
    pub const IDENTITY: BiquadCoefficients = BiquadCoefficients {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    fn widened(self) -> [f64; 5] {
        [self.b0, self.b1, self.b2, self.a1, self.a2].map(f64::from)
    }

    /// Normalises by `a0` in `f64` and narrows to `f32`. Falls back to the
    /// identity if the result is not finite (cannot happen with clamped inputs).
    fn from_raw(b: [f64; 3], a: [f64; 3]) -> Self {
        let inverse_a0 = 1.0 / a[0];
        let coefficients = Self {
            b0: (b[0] * inverse_a0) as f32,
            b1: (b[1] * inverse_a0) as f32,
            b2: (b[2] * inverse_a0) as f32,
            a1: (a[1] * inverse_a0) as f32,
            a2: (a[2] * inverse_a0) as f32,
        };
        if coefficients.is_finite() {
            coefficients.keep_inside_stability_triangle()
        } else {
            Self::IDENTITY
        }
    }

    /// Narrowing to `f32` can push the poles of very low, very high-gain
    /// sections onto or outside the unit circle. Nudges `a1`/`a2` back to at
    /// least [`STABILITY_MARGIN`] inside the stability triangle
    /// (`|a2| < 1`, `|a1| < 1 + a2`); a no-op for every ordinary design.
    fn keep_inside_stability_triangle(mut self) -> Self {
        self.a2 = self
            .a2
            .clamp(-1.0 + STABILITY_MARGIN, 1.0 - STABILITY_MARGIN);
        let limit = 1.0 + self.a2 - STABILITY_MARGIN;
        self.a1 = self.a1.clamp(-limit, limit);
        self
    }

    fn is_finite(&self) -> bool {
        [self.b0, self.b1, self.b2, self.a1, self.a2]
            .iter()
            .all(|value| value.is_finite())
    }

    /// Second-order low-pass at `frequency_hz` with quality factor `q`.
    pub fn low_pass(sample_rate: f32, frequency_hz: f32, q: f32) -> Self {
        let Prototype { cos_w0, alpha } = Prototype::new(sample_rate, frequency_hz, q);
        let half = (1.0 - cos_w0) / 2.0;
        Self::from_raw(
            [half, 1.0 - cos_w0, half],
            [1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha],
        )
    }

    /// Second-order high-pass at `frequency_hz` with quality factor `q`.
    pub fn high_pass(sample_rate: f32, frequency_hz: f32, q: f32) -> Self {
        let Prototype { cos_w0, alpha } = Prototype::new(sample_rate, frequency_hz, q);
        let half = (1.0 + cos_w0) / 2.0;
        Self::from_raw(
            [half, -(1.0 + cos_w0), half],
            [1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha],
        )
    }

    /// Band-pass with constant 0 dB peak gain at `frequency_hz`.
    pub fn band_pass(sample_rate: f32, frequency_hz: f32, q: f32) -> Self {
        let Prototype { cos_w0, alpha } = Prototype::new(sample_rate, frequency_hz, q);
        Self::from_raw(
            [alpha, 0.0, -alpha],
            [1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha],
        )
    }

    /// Notch (band-reject) at `frequency_hz`.
    pub fn notch(sample_rate: f32, frequency_hz: f32, q: f32) -> Self {
        let Prototype { cos_w0, alpha } = Prototype::new(sample_rate, frequency_hz, q);
        Self::from_raw(
            [1.0, -2.0 * cos_w0, 1.0],
            [1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha],
        )
    }

    /// Peaking bell: `gain_db` at `frequency_hz`, unity far away.
    pub fn peaking(sample_rate: f32, frequency_hz: f32, q: f32, gain_db: f32) -> Self {
        let Prototype { cos_w0, alpha } = Prototype::new(sample_rate, frequency_hz, q);
        let amplitude = shelf_amplitude(gain_db);
        Self::from_raw(
            [
                1.0 + alpha * amplitude,
                -2.0 * cos_w0,
                1.0 - alpha * amplitude,
            ],
            [
                1.0 + alpha / amplitude,
                -2.0 * cos_w0,
                1.0 - alpha / amplitude,
            ],
        )
    }

    /// Low shelf: `gain_db` below `frequency_hz`, unity above.
    pub fn low_shelf(sample_rate: f32, frequency_hz: f32, q: f32, gain_db: f32) -> Self {
        let Prototype { cos_w0, alpha } = Prototype::new(sample_rate, frequency_hz, q);
        let a = shelf_amplitude(gain_db);
        let beta = 2.0 * a.sqrt() * alpha;
        Self::from_raw(
            [
                a * ((a + 1.0) - (a - 1.0) * cos_w0 + beta),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                a * ((a + 1.0) - (a - 1.0) * cos_w0 - beta),
            ],
            [
                (a + 1.0) + (a - 1.0) * cos_w0 + beta,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                (a + 1.0) + (a - 1.0) * cos_w0 - beta,
            ],
        )
    }

    /// High shelf: `gain_db` above `frequency_hz`, unity below.
    pub fn high_shelf(sample_rate: f32, frequency_hz: f32, q: f32, gain_db: f32) -> Self {
        let Prototype { cos_w0, alpha } = Prototype::new(sample_rate, frequency_hz, q);
        let a = shelf_amplitude(gain_db);
        let beta = 2.0 * a.sqrt() * alpha;
        Self::from_raw(
            [
                a * ((a + 1.0) + (a - 1.0) * cos_w0 + beta),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                a * ((a + 1.0) + (a - 1.0) * cos_w0 - beta),
            ],
            [
                (a + 1.0) - (a - 1.0) * cos_w0 + beta,
                2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                (a + 1.0) - (a - 1.0) * cos_w0 - beta,
            ],
        )
    }

    /// Designs the section for `kind`. `gain_db` is ignored by the gain-less
    /// designs; for the bell and shelves a gain of exactly 0 dB returns
    /// [`BiquadCoefficients::IDENTITY`].
    pub fn design(
        kind: BiquadFilterKind,
        sample_rate: f32,
        frequency_hz: f32,
        q: f32,
        gain_db: f32,
    ) -> Self {
        if kind.uses_gain() && gain_db == 0.0 {
            return Self::IDENTITY;
        }
        match kind {
            BiquadFilterKind::LowPass => Self::low_pass(sample_rate, frequency_hz, q),
            BiquadFilterKind::HighPass => Self::high_pass(sample_rate, frequency_hz, q),
            BiquadFilterKind::BandPass => Self::band_pass(sample_rate, frequency_hz, q),
            BiquadFilterKind::Notch => Self::notch(sample_rate, frequency_hz, q),
            BiquadFilterKind::Peaking => Self::peaking(sample_rate, frequency_hz, q, gain_db),
            BiquadFilterKind::LowShelf => Self::low_shelf(sample_rate, frequency_hz, q, gain_db),
            BiquadFilterKind::HighShelf => Self::high_shelf(sample_rate, frequency_hz, q, gain_db),
        }
    }

    /// True if the section passes audio through unchanged.
    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    /// Exact magnitude response of the section at `frequency_hz`, in dB.
    ///
    /// Evaluated in `f64` from the stored `f32` coefficients, so it matches the
    /// running filter. The frequency is clamped to `0..=sample_rate / 2`. A pure
    /// function: safe off the audio thread, not meant for `process`.
    pub fn magnitude_db(&self, frequency_hz: f32, sample_rate: f32) -> f32 {
        let sample_rate = sanitize_sample_rate(sample_rate);
        let frequency = sanitize(f64::from(frequency_hz), 0.0, sample_rate / 2.0, 0.0);
        let w = TAU * frequency / sample_rate;
        let (sin1, cos1) = w.sin_cos();
        let (sin2, cos2) = (2.0 * w).sin_cos();
        let [b0, b1, b2, a1, a2] = [self.b0, self.b1, self.b2, self.a1, self.a2].map(f64::from);

        let numerator_re = b0 + b1 * cos1 + b2 * cos2;
        let numerator_im = -(b1 * sin1 + b2 * sin2);
        let denominator_re = 1.0 + a1 * cos1 + a2 * cos2;
        let denominator_im = -(a1 * sin1 + a2 * sin2);

        let numerator_power = numerator_re * numerator_re + numerator_im * numerator_im;
        let denominator_power = denominator_re * denominator_re + denominator_im * denominator_im;
        let power = (numerator_power / denominator_power).max(MIN_RESPONSE_POWER);
        (10.0 * power.log10()).clamp(-MAX_RESPONSE_DB, MAX_RESPONSE_DB) as f32
    }
}

impl Default for BiquadCoefficients {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// One biquad section in transposed direct form II.
///
/// State is kept in `f64` (cheap on x86-64, and keeps low-frequency sections
/// accurate) and tiny values are flushed to zero so long silence never leaves
/// denormals behind. All methods are real-time safe.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    coefficients: BiquadCoefficients,
    /// `coefficients` widened once, in `b0, b1, b2, a1, a2` order.
    wide: [f64; 5],
    state1: f64,
    state2: f64,
}

impl Default for Biquad {
    fn default() -> Self {
        Self::new(BiquadCoefficients::IDENTITY)
    }
}

impl Biquad {
    /// Creates a section with `coefficients` and cleared state.
    pub fn new(coefficients: BiquadCoefficients) -> Self {
        Self {
            coefficients,
            wide: coefficients.widened(),
            state1: 0.0,
            state2: 0.0,
        }
    }

    /// Replaces the coefficients, keeping the state (no click on its own; ramp
    /// the design parameters to avoid discontinuities).
    pub fn set_coefficients(&mut self, coefficients: BiquadCoefficients) {
        self.coefficients = coefficients;
        self.wide = coefficients.widened();
    }

    /// Coefficients currently in use.
    pub fn coefficients(&self) -> BiquadCoefficients {
        self.coefficients
    }

    /// Clears the filter memory.
    pub fn reset(&mut self) {
        self.state1 = 0.0;
        self.state2 = 0.0;
    }

    /// Filters one sample.
    #[inline]
    pub fn process_sample(&mut self, input: f32) -> f32 {
        let [b0, b1, b2, a1, a2] = self.wide;
        let x = f64::from(input);
        let y = b0 * x + self.state1;
        self.state1 = flush_denormal(b1 * x - a1 * y + self.state2);
        self.state2 = flush_denormal(b2 * x - a2 * y);
        y as f32
    }

    /// Filters a block in place.
    pub fn process_block(&mut self, samples: &mut [f32]) {
        for sample in samples.iter_mut() {
            *sample = self.process_sample(*sample);
        }
    }
}

#[inline]
fn flush_denormal(value: f64) -> f64 {
    if value.abs() < DENORMAL_FLUSH_THRESHOLD {
        0.0
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;
    const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const CENTRE_HZ: f32 = 1_000.0;
    const TOLERANCE_DB: f32 = 0.02;
    const MEASURE_TOLERANCE_DB: f32 = 0.05;
    const SETTLE_FRAMES: usize = 48_000;
    const MEASURE_FRAMES: usize = 48_000;

    fn assert_close(actual: f32, expected: f32, tolerance: f32) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "expected {expected} +/- {tolerance}, got {actual}"
        );
    }

    fn measured_gain_db(
        coefficients: BiquadCoefficients,
        frequency_hz: f32,
        sample_rate: f32,
    ) -> f32 {
        let mut filter = Biquad::new(coefficients);
        let step = std::f64::consts::TAU * f64::from(frequency_hz) / f64::from(sample_rate);
        let mut input_energy = 0.0_f64;
        let mut output_energy = 0.0_f64;
        for n in 0..SETTLE_FRAMES + MEASURE_FRAMES {
            let x = (0.5 * (step * n as f64).sin()) as f32;
            let y = filter.process_sample(x);
            if n >= SETTLE_FRAMES {
                input_energy += f64::from(x) * f64::from(x);
                output_energy += f64::from(y) * f64::from(y);
            }
        }
        (10.0 * (output_energy / input_energy).log10()) as f32
    }

    #[test]
    fn default_section_passes_audio_through() {
        let mut section = Biquad::default();
        assert_eq!(section.process_sample(0.5), 0.5);
        assert_eq!(section.process_sample(-0.25), -0.25);
    }

    #[test]
    fn low_pass_is_minus_3_db_at_cutoff() {
        let c = BiquadCoefficients::low_pass(SAMPLE_RATE, CENTRE_HZ, BUTTERWORTH_Q);
        assert_close(c.magnitude_db(CENTRE_HZ, SAMPLE_RATE), -3.0103, 0.01);
        assert_close(c.magnitude_db(20.0, SAMPLE_RATE), 0.0, TOLERANCE_DB);
        assert!(c.magnitude_db(15_000.0, SAMPLE_RATE) < -40.0);
    }

    #[test]
    fn high_pass_is_minus_3_db_at_cutoff() {
        let c = BiquadCoefficients::high_pass(SAMPLE_RATE, CENTRE_HZ, BUTTERWORTH_Q);
        assert_close(c.magnitude_db(CENTRE_HZ, SAMPLE_RATE), -3.0103, 0.01);
        assert_close(c.magnitude_db(20_000.0, SAMPLE_RATE), 0.0, 0.05);
        assert!(c.magnitude_db(50.0, SAMPLE_RATE) < -40.0);
    }

    #[test]
    fn band_pass_has_constant_zero_db_peak() {
        for q in [0.5, 2.0, 10.0] {
            let c = BiquadCoefficients::band_pass(SAMPLE_RATE, CENTRE_HZ, q);
            assert_close(c.magnitude_db(CENTRE_HZ, SAMPLE_RATE), 0.0, TOLERANCE_DB);
            assert!(c.magnitude_db(100.0, SAMPLE_RATE) < -3.0);
        }
    }

    #[test]
    fn notch_rejects_centre_and_passes_far_frequencies() {
        let c = BiquadCoefficients::notch(SAMPLE_RATE, CENTRE_HZ, 4.0);
        assert!(c.magnitude_db(CENTRE_HZ, SAMPLE_RATE) < -60.0);
        assert_close(c.magnitude_db(50.0, SAMPLE_RATE), 0.0, 0.1);
        assert_close(c.magnitude_db(20_000.0, SAMPLE_RATE), 0.0, 0.1);
    }

    #[test]
    fn peaking_has_exact_gain_at_centre_and_unity_far_away() {
        for gain_db in [-18.0, -6.0, 6.0, 15.0] {
            let c = BiquadCoefficients::peaking(SAMPLE_RATE, CENTRE_HZ, 4.0, gain_db);
            assert_close(
                c.magnitude_db(CENTRE_HZ, SAMPLE_RATE),
                gain_db,
                TOLERANCE_DB,
            );
            assert_close(c.magnitude_db(20.0, SAMPLE_RATE), 0.0, 0.2);
            assert_close(c.magnitude_db(20_000.0, SAMPLE_RATE), 0.0, 0.25);
        }
    }

    #[test]
    fn low_shelf_reaches_plateau_and_half_gain_at_corner() {
        let gain_db = 9.0;
        let c = BiquadCoefficients::low_shelf(SAMPLE_RATE, 500.0, BUTTERWORTH_Q, gain_db);
        assert_close(c.magnitude_db(20.0, SAMPLE_RATE), gain_db, 0.1);
        assert_close(c.magnitude_db(500.0, SAMPLE_RATE), gain_db / 2.0, 0.05);
        assert_close(c.magnitude_db(20_000.0, SAMPLE_RATE), 0.0, 0.1);
    }

    #[test]
    fn high_shelf_reaches_plateau_and_half_gain_at_corner() {
        let gain_db = -9.0;
        let c = BiquadCoefficients::high_shelf(SAMPLE_RATE, 4_000.0, BUTTERWORTH_Q, gain_db);
        assert_close(c.magnitude_db(20.0, SAMPLE_RATE), 0.0, 0.1);
        assert_close(c.magnitude_db(4_000.0, SAMPLE_RATE), gain_db / 2.0, 0.05);
        assert_close(
            c.magnitude_db(SAMPLE_RATE / 2.0, SAMPLE_RATE),
            gain_db,
            0.05,
        );
    }

    #[test]
    fn identity_and_zero_gain_designs_are_pass_through() {
        assert!(BiquadCoefficients::IDENTITY.is_identity());
        assert_close(
            BiquadCoefficients::IDENTITY.magnitude_db(CENTRE_HZ, SAMPLE_RATE),
            0.0,
            1e-6,
        );
        for kind in BiquadFilterKind::ALL
            .into_iter()
            .filter(|kind| kind.uses_gain())
        {
            assert!(
                BiquadCoefficients::design(kind, SAMPLE_RATE, CENTRE_HZ, 1.0, 0.0).is_identity()
            );
        }
        let mut filter = Biquad::new(BiquadCoefficients::IDENTITY);
        for value in [0.3_f32, -0.7, 1e-3, 0.123_456_79] {
            assert_eq!(filter.process_sample(value).to_bits(), value.to_bits());
        }
    }

    #[test]
    fn running_filter_matches_magnitude_db_for_every_kind() {
        for kind in BiquadFilterKind::ALL {
            let c = BiquadCoefficients::design(kind, SAMPLE_RATE, CENTRE_HZ, 2.0, 9.0);
            for frequency in [100.0, 500.0, 1_000.0, 2_000.0, 8_000.0, 15_000.0] {
                let expected = c.magnitude_db(frequency, SAMPLE_RATE);
                if expected < -50.0 {
                    continue;
                }
                assert_close(
                    measured_gain_db(c, frequency, SAMPLE_RATE),
                    expected,
                    MEASURE_TOLERANCE_DB,
                );
            }
        }
    }

    #[test]
    fn running_filter_matches_at_other_sample_rates() {
        for sample_rate in [44_100.0, 96_000.0] {
            let c = BiquadCoefficients::peaking(sample_rate, 3_000.0, 1.5, -7.0);
            for frequency in [200.0, 3_000.0, 12_000.0] {
                assert_close(
                    measured_gain_db(c, frequency, sample_rate),
                    c.magnitude_db(frequency, sample_rate),
                    MEASURE_TOLERANCE_DB,
                );
            }
        }
    }

    #[test]
    fn extreme_parameters_give_finite_stable_coefficients() {
        let sample_rates = [
            0.0,
            8_000.0,
            44_100.0,
            48_000.0,
            96_000.0,
            192_000.0,
            1e9,
            f32::NAN,
        ];
        let frequencies = [
            -5.0,
            0.0,
            1.0,
            20.0,
            1_000.0,
            24_000.0,
            1e9,
            f32::INFINITY,
            f32::NAN,
        ];
        let qs = [-1.0, 0.0, 0.05, 0.7, 18.0, 100.0, 1e6, f32::NAN];
        let gains = [-1e3, -60.0, 0.0, 24.0, 1e3, f32::NAN];
        for kind in BiquadFilterKind::ALL {
            for &sample_rate in &sample_rates {
                for &frequency in &frequencies {
                    for &q in &qs {
                        for &gain in &gains {
                            let c =
                                BiquadCoefficients::design(kind, sample_rate, frequency, q, gain);
                            assert!(
                                c.is_finite(),
                                "{kind:?} {sample_rate} {frequency} {q} {gain}"
                            );
                            assert!(
                                c.a2.abs() < 1.0 && c.a1.abs() < 1.0 + c.a2,
                                "unstable {kind:?} {sample_rate} {frequency} {q} {gain}: {c:?}"
                            );
                            assert!(c.magnitude_db(frequency, sample_rate).is_finite());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn impulse_response_is_finite_and_bounded() {
        for kind in BiquadFilterKind::ALL {
            let mut filter = Biquad::new(BiquadCoefficients::design(
                kind,
                SAMPLE_RATE,
                80.0,
                18.0,
                24.0,
            ));
            let mut peak = 0.0_f32;
            for n in 0..20_000 {
                let y = filter.process_sample(if n == 0 { 1.0 } else { 0.0 });
                assert!(y.is_finite());
                peak = peak.max(y.abs());
            }
            assert!(peak < 1_000.0, "{kind:?} peak {peak}");
        }
    }

    #[test]
    fn long_silence_leaves_no_denormal_state() {
        let mut filter = Biquad::new(BiquadCoefficients::low_pass(SAMPLE_RATE, 200.0, 0.7));
        filter.process_sample(1.0);
        for _ in 0..2_000_000 {
            let y = filter.process_sample(0.0);
            assert!(y == 0.0 || y.is_normal());
        }
        for state in [filter.state1, filter.state2] {
            assert!(state == 0.0 || state.abs() >= f64::from(f32::MIN_POSITIVE));
        }
    }

    #[test]
    fn reset_clears_state_and_set_coefficients_keeps_it() {
        let mut filter = Biquad::new(BiquadCoefficients::low_pass(SAMPLE_RATE, 200.0, 0.7));
        filter.process_sample(1.0);
        filter.set_coefficients(BiquadCoefficients::IDENTITY);
        assert!(filter.process_sample(0.0) != 0.0);
        filter.reset();
        assert_eq!(filter.process_sample(0.0), 0.0);
    }

    #[test]
    fn process_block_matches_per_sample() {
        let c = BiquadCoefficients::peaking(SAMPLE_RATE, 800.0, 1.2, 6.0);
        let input: Vec<f32> = (0..300)
            .map(|n| ((n * 37 % 101) as f32 - 50.0) / 50.0)
            .collect();
        let mut block = input.clone();
        Biquad::new(c).process_block(&mut block);
        let mut single = Biquad::new(c);
        for (processed, original) in block.iter().zip(&input) {
            assert_eq!(*processed, single.process_sample(*original));
        }
    }
}
