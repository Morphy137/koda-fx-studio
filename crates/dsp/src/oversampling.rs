//! Allocation-free 2x oversampling for non-linear processors.
//!
//! [`Oversampler2x`] doubles the sample rate, lets the caller apply a per-sample
//! non-linearity at the high rate, and brings the result back. Running a
//! waveshaper at 2x moves the harmonics that would fold back below Nyquist
//! (aliasing) into a region the down-sampling filter removes.
//!
//! # Design: polyphase linear-phase half-band FIR
//!
//! Both the interpolation and the decimation filter are the same 63-tap
//! Kaiser-windowed half-band FIR (`beta` = [`KAISER_BETA`]) designed at the
//! high rate with its cutoff at the *base* Nyquist frequency. A half-band
//! filter has two properties that make it cheap:
//!
//! * every second tap (counted from the centre) is exactly zero, and
//! * the centre tap is exactly 0.5.
//!
//! In polyphase form that leaves a 32-tap branch for one output phase and a
//! single centre tap (a pure delay) for the other, so each direction costs
//! 33 multiplications per base-rate sample.
//!
//! A FIR was chosen over a cascade of allpass IIR half-band sections because it
//! is *linear phase*: the whole up/down round trip is a pure delay of
//! [`LATENCY_FRAMES`] samples, an integer, so a dry path can be delay-compensated
//! exactly and a dry/wet blend stays phase aligned. An allpass cascade would be
//! cheaper but its frequency-dependent phase makes that impossible. The FIR
//! also has no feedback, so it cannot produce denormals or limit cycles.
//!
//! # Figures (at a 48 kHz base rate, measured in this module's tests)
//!
//! * Passband: flat within 0.001 dB up to 19 kHz, -0.015 dB at 20 kHz, -0.3 dB
//!   at 21 kHz, -1.5 dB at 22 kHz. The round trip is a low-pass at Nyquist, as
//!   any decimation must be.
//! * Stopband (high-rate components, which fold back when decimated): 36 dB at
//!   27 kHz, 61 dB at 28 kHz and better than 95 dB from 29 kHz up to the high
//!   Nyquist frequency (limited by the f32 measurement floor, 95 to 110 dB). The
//!   interpolator's image rejection is the same.
//! * Latency: 31 base-rate frames (62 high-rate samples) for the round trip.
//!
//! Consequence for waveshapers: harmonics between 24 and 28 kHz are only
//! partly removed and fold into the top 4 kHz of the spectrum; harmonics above
//! 29 kHz are removed.
//!
//! The figures scale with the base rate (the filter is fixed relative to it).

use std::f64::consts::PI;
use std::sync::OnceLock;

/// Number of taps of the half-band prototype filter. A half-band filter needs
/// `4k + 3` taps so that the centre tap sits on an odd index.
const FILTER_TAPS: usize = 63;

/// Index of the centre tap of the prototype filter.
const CENTER_TAP: usize = (FILTER_TAPS - 1) / 2;

/// Number of non-zero taps on the even-indexed polyphase branch.
const BRANCH_TAPS: usize = FILTER_TAPS.div_ceil(2);

/// Kaiser window shape parameter; sets the stopband attenuation (about 90 dB).
pub const KAISER_BETA: f64 = 9.0;

/// Value of the centre tap of a half-band filter normalised to unity DC gain.
const CENTER_COEFFICIENT: f32 = 0.5;

/// Gain that compensates the energy lost by zero-stuffing when interpolating.
const INTERPOLATION_GAIN: f32 = 2.0;

/// Delay of the odd output phase of the interpolator, in base-rate samples.
const INTERPOLATOR_ODD_PHASE_DELAY: usize = (CENTER_TAP - 1) / 2;

/// Delay of the odd input phase inside the decimator, in base-rate samples.
const DECIMATOR_ODD_PHASE_DELAY: usize = CENTER_TAP.div_ceil(2);

/// Round-trip delay of [`Oversampler2x`] in base-rate frames.
///
/// Each of the two filters delays by [`CENTER_TAP`] high-rate samples, which is
/// [`CENTER_TAP`] base-rate frames in total.
pub const LATENCY_FRAMES: usize = CENTER_TAP;

/// Tolerance, relative to 1, of the series used to evaluate the Bessel function.
const BESSEL_SERIES_TOLERANCE: f64 = 1e-14;

const _: () = assert!(FILTER_TAPS % 4 == 3, "a half-band filter needs 4k+3 taps");

/// Coefficients of the even-indexed polyphase branch, designed once.
fn branch_coefficients() -> &'static [f32; BRANCH_TAPS] {
    static COEFFICIENTS: OnceLock<[f32; BRANCH_TAPS]> = OnceLock::new();
    COEFFICIENTS.get_or_init(design_branch)
}

/// Modified Bessel function of the first kind, order zero.
fn bessel_i0(x: f64) -> f64 {
    let half_squared = (x / 2.0) * (x / 2.0);
    let mut term = 1.0;
    let mut sum = 1.0;
    let mut order = 1.0;
    while term > BESSEL_SERIES_TOLERANCE * sum {
        term *= half_squared / (order * order);
        sum += term;
        order += 1.0;
    }
    sum
}

/// Kaiser window at a normalised position `relative` in `-1..=1`.
fn kaiser(relative: f64) -> f64 {
    let argument = KAISER_BETA * (1.0 - relative * relative).max(0.0).sqrt();
    bessel_i0(argument) / bessel_i0(KAISER_BETA)
}

/// Windowed-sinc half-band design, keeping only the non-zero even-indexed taps.
fn design_branch() -> [f32; BRANCH_TAPS] {
    let mut coefficients = [0.0_f64; BRANCH_TAPS];
    for (branch_index, coefficient) in coefficients.iter_mut().enumerate() {
        // Signed distance from the centre tap; always odd for even tap indices.
        let offset = (2 * branch_index) as f64 - CENTER_TAP as f64;
        let half_band_sinc = (PI * offset / 2.0).sin() / (PI * offset);
        *coefficient = half_band_sinc * kaiser(offset / CENTER_TAP as f64);
    }
    // The even-indexed taps must sum to 0.5 so the whole filter has unity DC gain.
    let normalisation = f64::from(CENTER_COEFFICIENT) / coefficients.iter().sum::<f64>();
    let mut designed = [0.0_f32; BRANCH_TAPS];
    for (target, source) in designed.iter_mut().zip(coefficients) {
        *target = (source * normalisation) as f32;
    }
    designed
}

/// Sliding window over the most recent `N` samples, newest first.
///
/// Every sample is written twice (`N` apart) into a buffer of `2 * N` samples,
/// so the window is always one contiguous slice and reading it needs no index
/// arithmetic. The buffer is allocated once, in [`History::new`].
#[derive(Debug, Clone)]
struct History<const N: usize> {
    buffer: Box<[f32]>,
    position: usize,
}

impl<const N: usize> History<N> {
    fn new() -> Self {
        Self {
            buffer: vec![0.0; 2 * N].into_boxed_slice(),
            position: 0,
        }
    }

    fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.position = 0;
    }

    #[inline]
    fn push(&mut self, value: f32) {
        self.position = if self.position == 0 {
            N - 1
        } else {
            self.position - 1
        };
        self.buffer[self.position] = value;
        self.buffer[self.position + N] = value;
    }

    /// The last `N` pushed samples, newest at index 0. `position < N` always
    /// holds, so the slice is in range.
    #[inline]
    fn newest_first(&self) -> &[f32] {
        &self.buffer[self.position..self.position + N]
    }

    /// Sample pushed `age` calls ago (0 = newest); `age` must be below `N`.
    #[inline]
    fn at(&self, age: usize) -> f32 {
        self.newest_first()[age]
    }
}

/// Dot product of the polyphase coefficients with a newest-first window.
#[inline]
fn dot(coefficients: &[f32; BRANCH_TAPS], window: &[f32]) -> f32 {
    coefficients
        .iter()
        .zip(window)
        .map(|(coefficient, sample)| coefficient * sample)
        .sum()
}

/// A mono 2x oversampler. Use one instance per channel.
///
/// All storage is allocated in [`Oversampler2x::new`]; afterwards
/// [`process_sample`](Self::process_sample) and
/// [`process_block`](Self::process_block) never allocate and accept any block
/// length: the filters are streamed sample by sample, so no block-size-dependent
/// storage is needed.
#[derive(Debug, Clone)]
pub struct Oversampler2x {
    coefficients: [f32; BRANCH_TAPS],
    interpolator_input: History<BRANCH_TAPS>,
    decimator_even: History<BRANCH_TAPS>,
    decimator_odd: History<BRANCH_TAPS>,
}

impl Default for Oversampler2x {
    fn default() -> Self {
        Self::new()
    }
}

impl Oversampler2x {
    /// Creates an oversampler with silent filters. Allocates; call it outside
    /// the audio thread.
    pub fn new() -> Self {
        Self {
            coefficients: *branch_coefficients(),
            interpolator_input: History::new(),
            decimator_even: History::new(),
            decimator_odd: History::new(),
        }
    }

    /// Clears the filter memories. Real-time safe.
    pub fn reset(&mut self) {
        self.interpolator_input.clear();
        self.decimator_even.clear();
        self.decimator_odd.clear();
    }

    /// Round-trip delay in base-rate frames, see [`LATENCY_FRAMES`].
    pub fn latency_frames(&self) -> usize {
        LATENCY_FRAMES
    }

    /// Up-samples `input`, applies `shaper` to both resulting high-rate
    /// samples in time order, and returns the down-sampled result, delayed by
    /// [`LATENCY_FRAMES`]. Real-time safe.
    #[inline]
    pub fn process_sample(&mut self, input: f32, mut shaper: impl FnMut(f32) -> f32) -> f32 {
        self.interpolator_input.push(input);
        let even_phase =
            INTERPOLATION_GAIN * dot(&self.coefficients, self.interpolator_input.newest_first());
        let odd_phase = self.interpolator_input.at(INTERPOLATOR_ODD_PHASE_DELAY);

        self.decimator_even.push(shaper(even_phase));
        self.decimator_odd.push(shaper(odd_phase));

        let even_sum = dot(&self.coefficients, self.decimator_even.newest_first());
        let odd_tap = self.decimator_odd.at(DECIMATOR_ODD_PHASE_DELAY);
        even_sum + CENTER_COEFFICIENT * odd_tap
    }

    /// Runs [`process_sample`](Self::process_sample) over `block` in place.
    /// Any block length is accepted. Real-time safe.
    pub fn process_block(&mut self, block: &mut [f32], mut shaper: impl FnMut(f32) -> f32) {
        for sample in block.iter_mut() {
            *sample = self.process_sample(*sample, &mut shaper);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE_RATE_HZ: f32 = 48_000.0;
    const HIGH_RATE_HZ: f32 = 2.0 * BASE_RATE_HZ;
    const MEASURE_FRAMES: usize = 4_800;
    const WARM_UP_FRAMES: usize = 960;

    /// Amplitude of the component of `signal` at `frequency_hz` (integer cycles
    /// in the window make this exact).
    fn tone_amplitude(signal: &[f32], frequency_hz: f32, sample_rate_hz: f32) -> f32 {
        let mut real = 0.0_f64;
        let mut imaginary = 0.0_f64;
        for (index, sample) in signal.iter().enumerate() {
            let phase =
                2.0 * PI * f64::from(frequency_hz) * index as f64 / f64::from(sample_rate_hz);
            real += f64::from(*sample) * phase.cos();
            imaginary += f64::from(*sample) * phase.sin();
        }
        (2.0 * real.hypot(imaginary) / signal.len() as f64) as f32
    }

    fn sine(frequency_hz: f32, frames: usize, sample_rate_hz: f32) -> Vec<f32> {
        (0..frames)
            .map(|index| {
                (2.0 * PI * f64::from(frequency_hz) * index as f64 / f64::from(sample_rate_hz))
                    .sin() as f32
            })
            .collect()
    }

    fn to_db(ratio: f32) -> f32 {
        20.0 * ratio.max(1e-12).log10()
    }

    fn identity_gain_db(frequency_hz: f32) -> f32 {
        let mut oversampler = Oversampler2x::new();
        let mut signal = sine(frequency_hz, WARM_UP_FRAMES + MEASURE_FRAMES, BASE_RATE_HZ);
        oversampler.process_block(&mut signal, |sample| sample);
        to_db(tone_amplitude(
            &signal[WARM_UP_FRAMES..],
            frequency_hz,
            BASE_RATE_HZ,
        ))
    }

    #[test]
    fn latency_is_exact_for_an_impulse() {
        let mut oversampler = Oversampler2x::new();
        let mut signal = vec![0.0_f32; 256];
        signal[0] = 1.0;
        oversampler.process_block(&mut signal, |sample| sample);
        let (peak_index, peak) = signal
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .map(|(index, value)| (index, *value))
            .expect("signal is not empty");
        assert_eq!(peak_index, oversampler.latency_frames());
        assert_eq!(peak_index, LATENCY_FRAMES);
        assert!((peak - 1.0).abs() < 0.05, "peak was {peak}");
        let leakage = signal
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != peak_index)
            .map(|(_, value)| value.abs())
            .fold(0.0_f32, f32::max);
        assert!(leakage < 0.05, "impulse leakage was {leakage}");
    }

    #[test]
    fn passband_is_flat() {
        for (frequency_hz, tolerance_db) in [
            (100.0, 0.001),
            (1_000.0, 0.001),
            (5_000.0, 0.001),
            (10_000.0, 0.001),
            (15_000.0, 0.001),
            (19_000.0, 0.001),
            (20_000.0, 0.02),
        ] {
            let gain_db = identity_gain_db(frequency_hz);
            assert!(
                gain_db.abs() < tolerance_db,
                "gain at {frequency_hz} Hz was {gain_db} dB"
            );
        }
    }

    #[test]
    fn identity_nonlinearity_is_the_delayed_input() {
        let mut oversampler = Oversampler2x::new();
        let input = sine(3_000.0, 2_000, BASE_RATE_HZ);
        let mut output = input.clone();
        oversampler.process_block(&mut output, |sample| sample);
        let worst_error = (WARM_UP_FRAMES..input.len())
            .map(|index| (output[index] - input[index - LATENCY_FRAMES]).abs())
            .fold(0.0_f32, f32::max);
        assert!(worst_error < 1e-3, "worst error was {worst_error}");
    }

    #[test]
    fn decimator_rejects_the_stopband() {
        // Drive the decimator directly with a high-rate sine generated inside the
        // shaper and measure what survives at the base rate.
        for frequency_hz in [29_000.0_f32, 32_000.0, 40_000.0, 47_000.0] {
            let mut oversampler = Oversampler2x::new();
            let mut high_rate_sample = 0_usize;
            let mut block = vec![0.0_f32; WARM_UP_FRAMES + MEASURE_FRAMES];
            oversampler.process_block(&mut block, |_| {
                let phase = 2.0 * PI * f64::from(frequency_hz) * high_rate_sample as f64
                    / f64::from(HIGH_RATE_HZ);
                high_rate_sample += 1;
                phase.sin() as f32
            });
            // The tone folds to |48 kHz - f| at the base rate.
            let folded_hz = BASE_RATE_HZ - frequency_hz;
            let measured = tone_amplitude(&block[WARM_UP_FRAMES..], folded_hz, BASE_RATE_HZ);
            let rejection_db = -to_db(measured);
            assert!(
                rejection_db > 90.0,
                "rejection at {frequency_hz} Hz was {rejection_db} dB"
            );
        }
    }

    #[test]
    fn interpolator_rejects_images() {
        // Record the high-rate stream and look for the spectral image of a 5 kHz tone.
        let mut oversampler = Oversampler2x::new();
        let mut block = sine(5_000.0, WARM_UP_FRAMES + MEASURE_FRAMES, BASE_RATE_HZ);
        let mut high_rate = Vec::with_capacity(2 * block.len());
        oversampler.process_block(&mut block, |sample| {
            high_rate.push(sample);
            sample
        });
        let window = &high_rate[2 * WARM_UP_FRAMES..];
        let wanted = tone_amplitude(window, 5_000.0, HIGH_RATE_HZ);
        let image = tone_amplitude(window, BASE_RATE_HZ - 5_000.0, HIGH_RATE_HZ);
        assert!((wanted - 1.0).abs() < 1e-2, "wanted tone was {wanted}");
        let rejection_db = -to_db(image / wanted);
        assert!(rejection_db > 90.0, "image rejection was {rejection_db} dB");
    }

    #[test]
    fn block_size_does_not_matter() {
        let input = sine(7_000.0, 1_000, BASE_RATE_HZ);
        let mut whole = input.clone();
        Oversampler2x::new().process_block(&mut whole, |sample| sample.tanh());
        let mut piecewise = input;
        let mut oversampler = Oversampler2x::new();
        for chunk in piecewise.chunks_mut(7) {
            oversampler.process_block(chunk, |sample| sample.tanh());
        }
        assert_eq!(whole, piecewise);
    }

    #[test]
    fn reset_clears_the_filters() {
        let mut oversampler = Oversampler2x::new();
        let mut loud = sine(1_000.0, 500, BASE_RATE_HZ);
        oversampler.process_block(&mut loud, |sample| sample);
        oversampler.reset();
        let mut silence = vec![0.0_f32; 128];
        oversampler.process_block(&mut silence, |sample| sample);
        assert!(silence.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn silence_stays_exactly_zero() {
        let mut oversampler = Oversampler2x::new();
        let mut loud = sine(1_000.0, 500, BASE_RATE_HZ);
        oversampler.process_block(&mut loud, |sample| sample);
        let mut silence = vec![0.0_f32; 1_000];
        oversampler.process_block(&mut silence, |sample| sample);
        assert!(
            silence[2 * LATENCY_FRAMES..]
                .iter()
                .all(|sample| *sample == 0.0)
        );
    }

    #[test]
    fn coefficients_have_unity_dc_gain() {
        let branch_sum: f32 = branch_coefficients().iter().sum();
        let dc_gain = branch_sum + CENTER_COEFFICIENT;
        assert!((dc_gain - 1.0).abs() < 1e-6, "dc gain was {dc_gain}");
    }

    /// Prints the measured response; run with `--ignored --nocapture`.
    #[test]
    #[ignore = "prints figures for the module documentation"]
    fn print_measured_figures() {
        for frequency_hz in [
            100.0, 5_000.0, 10_000.0, 15_000.0, 18_000.0, 19_000.0, 20_000.0, 21_000.0, 22_000.0,
            23_000.0,
        ] {
            eprintln!(
                "passband {frequency_hz:>7.0} Hz: {:+.4} dB",
                identity_gain_db(frequency_hz)
            );
        }
        for frequency_hz in [
            24_500.0_f32,
            26_000.0,
            27_000.0,
            28_000.0,
            29_000.0,
            30_000.0,
            35_000.0,
            47_000.0,
        ] {
            let mut oversampler = Oversampler2x::new();
            let mut high_rate_sample = 0_usize;
            let mut block = vec![0.0_f32; WARM_UP_FRAMES + MEASURE_FRAMES];
            oversampler.process_block(&mut block, |_| {
                let phase = 2.0 * PI * f64::from(frequency_hz) * high_rate_sample as f64
                    / f64::from(HIGH_RATE_HZ);
                high_rate_sample += 1;
                phase.sin() as f32
            });
            let folded_hz = BASE_RATE_HZ - frequency_hz;
            let measured = tone_amplitude(&block[WARM_UP_FRAMES..], folded_hz, BASE_RATE_HZ);
            eprintln!(
                "hi-rate {frequency_hz:>7.0} Hz rejection: {:.1} dB",
                -to_db(measured)
            );
        }
    }
}
