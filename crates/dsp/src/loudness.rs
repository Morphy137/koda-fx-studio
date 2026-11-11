//! Loudness measurement: ITU-R BS.1770 K-weighting with momentary and
//! short-term LUFS, as used by EBU R128, for the UI.
//!
//! The audio thread owns a [`LoudnessMeter`] and feeds it blocks; the control
//! thread holds any number of [`LoudnessReader`] clones. Communication is two
//! atomics, so neither side ever waits for the other. Everything on the audio
//! side is allocation-free (fixed-size arrays only).
//!
//! # K-weighting
//! Two cascaded biquads (ITU-R BS.1770-4, annex 1):
//!
//! 1. a *pre-filter*: a high shelf of about +4 dB above 2 kHz (models the head);
//! 2. the *RLB* weighting: a second-order high-pass near 38 Hz.
//!
//! The standard prints coefficients for 48 kHz only. For any other sample rate
//! they are derived from the analogue prototype parameters below (the values
//! that reproduce the published 48 kHz coefficients, as used by common open
//! implementations such as `pyloudnorm` and `libebur128`) with the bilinear
//! transform; [`k_weighting_coefficients`] documents the formulas and a test
//! checks the derived 48 kHz set against the published one.
//!
//! | stage | `f0` (Hz) | `Q` | gain |
//! |---|---|---|---|
//! | shelf | 1681.974 450 955 531 9 | 0.707 175 236 955 419 6 | 3.999 843 853 973 347 dB |
//! | RLB high-pass | 38.135 470 876 139 82 | 0.500 327 037 325 395 3 | - |
//!
//! # Measurement
//! Per channel the K-weighted signal is squared and averaged in **sub-blocks of
//! 10 ms** ([`SUB_BLOCK_SECONDS`]); the channel mean squares are summed (all
//! channel weights are 1: a plain stereo pair, no surround). The newest
//! [`MOMENTARY_SUB_BLOCKS`] sub-blocks (400 ms) give the *momentary* value and
//! the newest [`SHORT_TERM_SUB_BLOCKS`] (3 s) the *short-term* value:
//!
//! ```text
//! LUFS = -0.691 + 10 * log10(mean square)
//! ```
//!
//! Both windows slide in steps of 10 ms (finer than the 100 ms hop of the
//! standard's gating blocks, which EBU Tech 3341 allows for the live meters). The
//! values are published at every sub-block boundary. Until a window has filled,
//! the mean is taken over the audio received so far. Energy that rounds below
//! [`SILENCE_FLOOR_LUFS`] reads exactly that floor. There is no gating and no
//! integrated or loudness-range measurement here: this is the live display.
//!
//! # Reference figures
//! A mono sine of peak amplitude `A` has mean square `A^2 / 2`. The K-weighting
//! gain at 997 Hz is +0.691 dB (that is exactly what the `-0.691` constant
//! cancels), so `LUFS = 20 * log10(A) - 3.01`: **-3.01 LUFS at 0 dBFS**, **-23.01
//! LUFS at -20 dBFS**.
//!
//! **Mono counts as a single channel.** A mono buffer is not treated as dual
//! mono, so there is no +3.01 dB: the same signal on both channels of a stereo
//! buffer reads 3.01 LU higher than as mono, exactly as BS.1770 sums channels.

use crate::biquad::{Biquad, BiquadCoefficients};
use crate::param::AtomicF32;
use crate::processor::{AudioBuffer, MAX_CHANNELS};
use std::f64::consts::PI;
use std::sync::Arc;

/// Value read for silence, in LUFS. Anything quieter is reported as this.
pub const SILENCE_FLOOR_LUFS: f32 = -70.0;
/// Length of one measurement sub-block in seconds (the window step).
pub const SUB_BLOCK_SECONDS: f32 = 0.010;
/// Sub-blocks in the momentary window: 400 ms.
pub const MOMENTARY_SUB_BLOCKS: usize = 40;
/// Sub-blocks in the short-term window: 3 s.
pub const SHORT_TERM_SUB_BLOCKS: usize = 300;
/// Constant of the BS.1770 loudness formula, in dB.
pub const LUFS_OFFSET_DB: f32 = -0.691;

/// Shelf (pre-filter) centre frequency of the analogue prototype, in hertz.
const SHELF_FREQUENCY_HZ: f64 = 1_681.974_450_955_532;
/// Shelf quality factor of the analogue prototype.
const SHELF_Q: f64 = 0.707_175_236_955_419_6;
/// Shelf gain of the analogue prototype, in dB.
const SHELF_GAIN_DB: f64 = 3.999_843_853_973_347;
/// Exponent relating the shelf's band-pass gain `Vb` to its high-frequency gain `Vh`.
const SHELF_BAND_GAIN_EXPONENT: f64 = 0.499_666_774_154_541_6;
/// RLB high-pass corner frequency of the analogue prototype, in hertz.
const HIGH_PASS_FREQUENCY_HZ: f64 = 38.135_470_876_139_82;
/// RLB high-pass quality factor of the analogue prototype.
const HIGH_PASS_Q: f64 = 0.500_327_037_325_395_3;
/// Decibels per amplitude decade exponent (`10^(dB / 20)`).
const DB_PER_AMPLITUDE_EXPONENT: f64 = 20.0;
/// Highest sample rate the filter design accepts, in hertz.
const MAX_SAMPLE_RATE_HZ: f32 = 384_000.0;
/// Lowest sample rate the filter design accepts, in hertz.
const MIN_SAMPLE_RATE_HZ: f32 = 8_000.0;
/// Sample rate assumed until `prepare` is called, in hertz.
const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;

/// The two K-weighting sections (pre-filter shelf, then RLB high-pass) for
/// `sample_rate` (clamped to 8 kHz..384 kHz).
///
/// With `K = tan(pi * f0 / fs)`, `Vh = 10^(G/20)`, `Vb = Vh^0.4996667741545416`
/// and `a0 = 1 + K/Q + K^2`:
///
/// * shelf: `b = [Vh + Vb K/Q + K^2, 2 (K^2 - Vh), Vh - Vb K/Q + K^2] / a0`,
///   `a = [1, 2 (K^2 - 1) / a0, (1 - K/Q + K^2) / a0]`;
/// * RLB: `b = [1, -2, 1]`, `a = [1, 2 (K^2 - 1) / a0, (1 - K/Q + K^2) / a0]`
///   (with the RLB's own `f0` and `Q`).
///
/// At 48 kHz this reproduces the coefficients printed in BS.1770 (shelf
/// `b = [1.53512485958697, -2.69169618940638, 1.19839281085285]`,
/// `a = [1, -1.69065929318241, 0.73248077421585]`; RLB `b = [1, -2, 1]`,
/// `a = [1, -1.99004745483398, 0.99007225036621]`) to better than `1e-8`.
pub fn k_weighting_coefficients(sample_rate: f32) -> [BiquadCoefficients; 2] {
    let sample_rate = f64::from(sample_rate.clamp(MIN_SAMPLE_RATE_HZ, MAX_SAMPLE_RATE_HZ));
    [
        shelf_coefficients(sample_rate),
        high_pass_coefficients(sample_rate),
    ]
}

fn shelf_coefficients(sample_rate: f64) -> BiquadCoefficients {
    let k = (PI * SHELF_FREQUENCY_HZ / sample_rate).tan();
    let high_gain = 10.0_f64.powf(SHELF_GAIN_DB / DB_PER_AMPLITUDE_EXPONENT);
    let band_gain = high_gain.powf(SHELF_BAND_GAIN_EXPONENT);
    let k_over_q = k / SHELF_Q;
    let a0 = 1.0 + k_over_q + k * k;
    narrow(
        [
            (high_gain + band_gain * k_over_q + k * k) / a0,
            2.0 * (k * k - high_gain) / a0,
            (high_gain - band_gain * k_over_q + k * k) / a0,
        ],
        [2.0 * (k * k - 1.0) / a0, (1.0 - k_over_q + k * k) / a0],
    )
}

fn high_pass_coefficients(sample_rate: f64) -> BiquadCoefficients {
    let k = (PI * HIGH_PASS_FREQUENCY_HZ / sample_rate).tan();
    let k_over_q = k / HIGH_PASS_Q;
    let a0 = 1.0 + k_over_q + k * k;
    narrow(
        [1.0, -2.0, 1.0],
        [2.0 * (k * k - 1.0) / a0, (1.0 - k_over_q + k * k) / a0],
    )
}

fn narrow(b: [f64; 3], a: [f64; 2]) -> BiquadCoefficients {
    BiquadCoefficients {
        b0: b[0] as f32,
        b1: b[1] as f32,
        b2: b[2] as f32,
        a1: a[0] as f32,
        a2: a[1] as f32,
    }
}

/// One channel's K-weighting cascade.
#[derive(Debug, Clone, Copy, Default)]
struct KWeighting {
    shelf: Biquad,
    high_pass: Biquad,
}

impl KWeighting {
    fn set_sample_rate(&mut self, sample_rate: f32) {
        let [shelf, high_pass] = k_weighting_coefficients(sample_rate);
        self.shelf.set_coefficients(shelf);
        self.high_pass.set_coefficients(high_pass);
    }

    fn reset(&mut self) {
        self.shelf.reset();
        self.high_pass.reset();
    }

    #[inline]
    fn process_sample(&mut self, sample: f32) -> f32 {
        self.high_pass
            .process_sample(self.shelf.process_sample(sample))
    }
}

/// Values shared between a [`LoudnessMeter`] and its readers.
#[derive(Debug)]
struct LoudnessShared {
    momentary_lufs: AtomicF32,
    short_term_lufs: AtomicF32,
}

/// Audio-thread side of a loudness meter.
///
/// Mono input counts as one channel; for a multi-channel buffer the channel
/// mean squares are summed (see the module documentation).
#[derive(Debug)]
pub struct LoudnessMeter {
    shared: Arc<LoudnessShared>,
    filters: [KWeighting; MAX_CHANNELS],
    sub_block_frames: usize,
    /// Frames accumulated into the current sub-block.
    frames_in_sub_block: usize,
    /// Sum of squares of the current sub-block (channels summed).
    sub_block_energy: f64,
    /// Mean squares of the finished sub-blocks, a ring.
    sub_block_powers: [f64; SHORT_TERM_SUB_BLOCKS],
    /// Slot the next finished sub-block is written to.
    write_index: usize,
    /// Finished sub-blocks so far, saturating at [`SHORT_TERM_SUB_BLOCKS`].
    filled_sub_blocks: usize,
}

impl LoudnessMeter {
    /// Creates a meter for `sample_rate`. Allocates the shared state.
    pub fn new(sample_rate: f32) -> Self {
        let mut meter = Self {
            shared: Arc::new(LoudnessShared {
                momentary_lufs: AtomicF32::new(SILENCE_FLOOR_LUFS),
                short_term_lufs: AtomicF32::new(SILENCE_FLOOR_LUFS),
            }),
            filters: [KWeighting::default(); MAX_CHANNELS],
            sub_block_frames: 1,
            frames_in_sub_block: 0,
            sub_block_energy: 0.0,
            sub_block_powers: [0.0; SHORT_TERM_SUB_BLOCKS],
            write_index: 0,
            filled_sub_blocks: 0,
        };
        meter.prepare(sample_rate);
        meter
    }

    /// Creates a reader handle for the control thread.
    pub fn reader(&self) -> LoudnessReader {
        LoudnessReader {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Adapts the filters and the sub-block length to `sample_rate` and clears
    /// all state. Does not allocate.
    pub fn prepare(&mut self, sample_rate: f32) {
        let sample_rate = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            DEFAULT_SAMPLE_RATE_HZ
        };
        self.sub_block_frames = ((SUB_BLOCK_SECONDS * sample_rate).round() as usize).max(1);
        for filter in &mut self.filters {
            filter.set_sample_rate(sample_rate);
        }
        self.reset();
    }

    /// Feeds one block of mono samples (one channel). Real-time safe.
    pub fn process(&mut self, samples: &[f32]) {
        for &sample in samples {
            let weighted = self.filters[0].process_sample(finite_or_zero(sample));
            self.accumulate(f64::from(weighted) * f64::from(weighted));
        }
    }

    /// Feeds a whole buffer; the channel powers are summed. Real-time safe.
    pub fn process_buffer(&mut self, buffer: &AudioBuffer) {
        let channel_count = buffer.channel_count();
        for frame in 0..buffer.frames() {
            let mut energy = 0.0_f64;
            for (channel, filter) in self.filters.iter_mut().enumerate().take(channel_count) {
                let sample = buffer.channel(channel).get(frame).copied().unwrap_or(0.0);
                let weighted = filter.process_sample(finite_or_zero(sample));
                energy += f64::from(weighted) * f64::from(weighted);
            }
            self.accumulate(energy);
        }
    }

    /// Clears the filters and both windows and publishes the silence floor.
    /// Real-time safe.
    pub fn reset(&mut self) {
        for filter in &mut self.filters {
            filter.reset();
        }
        self.frames_in_sub_block = 0;
        self.sub_block_energy = 0.0;
        self.sub_block_powers.fill(0.0);
        self.write_index = 0;
        self.filled_sub_blocks = 0;
        self.shared.momentary_lufs.store(SILENCE_FLOOR_LUFS);
        self.shared.short_term_lufs.store(SILENCE_FLOOR_LUFS);
    }

    /// Adds one frame's weighted energy; closes the sub-block when it is full.
    #[inline]
    fn accumulate(&mut self, energy: f64) {
        self.sub_block_energy += energy;
        self.frames_in_sub_block += 1;
        if self.frames_in_sub_block >= self.sub_block_frames {
            self.finish_sub_block();
        }
    }

    fn finish_sub_block(&mut self) {
        let power = self.sub_block_energy / self.frames_in_sub_block as f64;
        self.sub_block_energy = 0.0;
        self.frames_in_sub_block = 0;
        self.sub_block_powers[self.write_index] = power;
        self.write_index = (self.write_index + 1) % SHORT_TERM_SUB_BLOCKS;
        self.filled_sub_blocks = (self.filled_sub_blocks + 1).min(SHORT_TERM_SUB_BLOCKS);
        self.shared
            .momentary_lufs
            .store(self.window_lufs(MOMENTARY_SUB_BLOCKS));
        self.shared
            .short_term_lufs
            .store(self.window_lufs(SHORT_TERM_SUB_BLOCKS));
    }

    /// Loudness over the newest `window_sub_blocks` finished sub-blocks (fewer
    /// while the meter is still filling up).
    fn window_lufs(&self, window_sub_blocks: usize) -> f32 {
        let count = window_sub_blocks.min(self.filled_sub_blocks);
        if count == 0 {
            return SILENCE_FLOOR_LUFS;
        }
        let total: f64 = (1..=count)
            .map(|age| {
                let index =
                    (self.write_index + SHORT_TERM_SUB_BLOCKS - age) % SHORT_TERM_SUB_BLOCKS;
                self.sub_block_powers[index]
            })
            .sum();
        power_to_lufs(total / count as f64)
    }
}

/// Converts a K-weighted mean square (channels summed) to LUFS, floored at
/// [`SILENCE_FLOOR_LUFS`].
fn power_to_lufs(mean_square: f64) -> f32 {
    if mean_square <= 0.0 {
        return SILENCE_FLOOR_LUFS;
    }
    let lufs = f64::from(LUFS_OFFSET_DB) + 10.0 * mean_square.log10();
    (lufs as f32).max(SILENCE_FLOOR_LUFS)
}

fn finite_or_zero(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

/// Control-thread handle that reads loudness published by a [`LoudnessMeter`].
///
/// Cloneable; all clones read the same values.
#[derive(Debug, Clone)]
pub struct LoudnessReader {
    shared: Arc<LoudnessShared>,
}

impl LoudnessReader {
    /// Momentary loudness (400 ms window) in LUFS; [`SILENCE_FLOOR_LUFS`] for
    /// silence.
    pub fn momentary_lufs(&self) -> f32 {
        self.shared.momentary_lufs.load()
    }

    /// Short-term loudness (3 s window) in LUFS; [`SILENCE_FLOOR_LUFS`] for
    /// silence.
    pub fn short_term_lufs(&self) -> f32 {
        self.shared.short_term_lufs.load()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::test_support::sine;

    const SAMPLE_RATE: f32 = 48_000.0;
    const SECOND: usize = 48_000;
    const REFERENCE_HZ: f32 = 997.0;
    const TOLERANCE_LU: f32 = 0.1;
    /// `20 log10(A) - 3.0103`: a mono sine of peak `A`, K-weighting gain +0.691 dB.
    const SINE_OFFSET_LU: f32 = -3.010_3;

    /// The coefficients printed in ITU-R BS.1770 for 48 kHz.
    const PUBLISHED_48K_SHELF: BiquadCoefficients = BiquadCoefficients {
        b0: 1.535_124_9,
        b1: -2.691_696_2,
        b2: 1.198_392_8,
        a1: -1.690_659_3,
        a2: 0.732_480_77,
    };
    const PUBLISHED_48K_HIGH_PASS: BiquadCoefficients = BiquadCoefficients {
        b0: 1.0,
        b1: -2.0,
        b2: 1.0,
        a1: -1.990_047_5,
        a2: 0.990_072_25,
    };

    fn meter_reading_for_sine(sample_rate: f32, amplitude: f32, seconds: f32) -> (f32, f32) {
        let mut meter = LoudnessMeter::new(sample_rate);
        let frames = (seconds * sample_rate) as usize;
        meter.process(&sine(frames, amplitude, REFERENCE_HZ, sample_rate));
        let reader = meter.reader();
        (reader.momentary_lufs(), reader.short_term_lufs())
    }

    fn expected_sine_lufs(amplitude: f32) -> f32 {
        20.0 * amplitude.log10() + SINE_OFFSET_LU
    }

    fn k_weighting_db(coefficients: &[BiquadCoefficients; 2], frequency_hz: f32) -> f32 {
        coefficients
            .iter()
            .map(|section| section.magnitude_db(frequency_hz, SAMPLE_RATE))
            .sum()
    }

    fn assert_close(a: f32, b: f32, tolerance: f32, what: &str) {
        assert!((a - b).abs() <= tolerance, "{what}: {a} vs {b}");
    }

    #[test]
    fn derived_48k_coefficients_match_the_published_ones() {
        let [shelf, high_pass] = k_weighting_coefficients(SAMPLE_RATE);
        for (derived, published, name) in [
            (shelf, PUBLISHED_48K_SHELF, "shelf"),
            (high_pass, PUBLISHED_48K_HIGH_PASS, "high-pass"),
        ] {
            for (a, b) in [
                (derived.b0, published.b0),
                (derived.b1, published.b1),
                (derived.b2, published.b2),
                (derived.a1, published.a1),
                (derived.a2, published.a2),
            ] {
                assert_close(a, b, 2.0e-7, name);
            }
        }
    }

    #[test]
    fn k_weighting_response_matches_the_standard() {
        let derived = k_weighting_coefficients(SAMPLE_RATE);
        let published = [PUBLISHED_48K_SHELF, PUBLISHED_48K_HIGH_PASS];
        for frequency in [
            20.0, 38.0, 100.0, 500.0, 997.0, 2_000.0, 4_000.0, 10_000.0, 20_000.0,
        ] {
            assert_close(
                k_weighting_db(&derived, frequency),
                k_weighting_db(&published, frequency),
                0.005,
                &format!("{frequency} Hz"),
            );
        }
        assert_close(
            k_weighting_db(&derived, REFERENCE_HZ),
            0.691,
            0.01,
            "997 Hz gain",
        );
        assert!(
            k_weighting_db(&derived, 20.0) < -10.0,
            "RLB must cut the lows"
        );
        let high_plateau = k_weighting_db(&derived, 16_000.0);
        assert!(
            (3.6..4.2).contains(&high_plateau),
            "shelf plateau {high_plateau} dB"
        );
    }

    #[test]
    fn derived_response_is_consistent_across_sample_rates() {
        let at_48k = k_weighting_coefficients(48_000.0);
        for sample_rate in [44_100.0_f32, 88_200.0, 96_000.0] {
            let derived = k_weighting_coefficients(sample_rate);
            for frequency in [100.0_f32, 997.0, 3_000.0, 10_000.0] {
                let response = |coefficients: &[BiquadCoefficients; 2], rate: f32| -> f32 {
                    coefficients
                        .iter()
                        .map(|section| section.magnitude_db(frequency, rate))
                        .sum()
                };
                // The bilinear transform warps the response slightly near Nyquist.
                let tolerance = if frequency > 8_000.0 { 0.35 } else { 0.05 };
                assert_close(
                    response(&derived, sample_rate),
                    response(&at_48k, 48_000.0),
                    tolerance,
                    &format!("{sample_rate} Hz rate, {frequency} Hz"),
                );
            }
        }
    }

    #[test]
    fn full_scale_and_minus_20_dbfs_sines_read_the_reference_loudness() {
        for amplitude in [1.0_f32, 0.1, 0.03] {
            let (momentary, short_term) = meter_reading_for_sine(SAMPLE_RATE, amplitude, 5.0);
            let expected = expected_sine_lufs(amplitude);
            assert_close(momentary, expected, TOLERANCE_LU, "momentary");
            assert_close(short_term, expected, TOLERANCE_LU, "short-term");
        }
        let (momentary, _) = meter_reading_for_sine(SAMPLE_RATE, 1.0, 1.0);
        assert_close(momentary, -3.01, TOLERANCE_LU, "0 dBFS sine");
        let (momentary, _) = meter_reading_for_sine(SAMPLE_RATE, 0.1, 1.0);
        assert_close(momentary, -23.01, TOLERANCE_LU, "-20 dBFS sine");
    }

    #[test]
    fn readings_are_sample_rate_independent() {
        for sample_rate in [44_100.0_f32, 48_000.0, 88_200.0, 96_000.0] {
            let (momentary, short_term) = meter_reading_for_sine(sample_rate, 0.1, 4.0);
            assert_close(
                momentary,
                -23.01,
                TOLERANCE_LU,
                &format!("{sample_rate} momentary"),
            );
            assert_close(
                short_term,
                -23.01,
                TOLERANCE_LU,
                &format!("{sample_rate} short-term"),
            );
        }
    }

    #[test]
    fn stereo_sums_channel_power_while_mono_counts_once() {
        let tone = sine(2 * SECOND, 0.1, REFERENCE_HZ, SAMPLE_RATE);
        let mut buffer = AudioBuffer::new(2, tone.len());
        buffer.channel_mut(0).copy_from_slice(&tone);
        buffer.channel_mut(1).copy_from_slice(&tone);
        let mut stereo = LoudnessMeter::new(SAMPLE_RATE);
        stereo.process_buffer(&buffer);
        let mut mono = LoudnessMeter::new(SAMPLE_RATE);
        mono.process(&tone);
        let mut mono_buffer = AudioBuffer::new(1, tone.len());
        mono_buffer.channel_mut(0).copy_from_slice(&tone);
        let mut mono_via_buffer = LoudnessMeter::new(SAMPLE_RATE);
        mono_via_buffer.process_buffer(&mono_buffer);
        let mono_reading = mono.reader().momentary_lufs();
        assert_close(
            stereo.reader().momentary_lufs() - mono_reading,
            3.010_3,
            0.01,
            "stereo against mono",
        );
        assert_eq!(mono_via_buffer.reader().momentary_lufs(), mono_reading);
    }

    #[test]
    fn momentary_window_is_400_ms_long() {
        let mut meter = LoudnessMeter::new(SAMPLE_RATE);
        let reader = meter.reader();
        meter.process(&sine(2 * SECOND, 0.1, REFERENCE_HZ, SAMPLE_RATE));
        let tone_level = reader.momentary_lufs();
        // 380 ms of silence: 20 ms of tone are still inside the window.
        meter.process(&vec![0.0; 380 * SECOND / 1_000]);
        let expected = tone_level + 10.0 * (20.0_f32 / 400.0).log10();
        assert_close(
            reader.momentary_lufs(),
            expected,
            0.15,
            "380 ms after the tone",
        );
        // 20 ms more: the window now holds silence only.
        meter.process(&vec![0.0; 30 * SECOND / 1_000]);
        assert_eq!(reader.momentary_lufs(), SILENCE_FLOOR_LUFS);
        assert!(reader.short_term_lufs() > SILENCE_FLOOR_LUFS);
    }

    #[test]
    fn short_term_window_is_3_seconds_long() {
        let mut meter = LoudnessMeter::new(SAMPLE_RATE);
        let reader = meter.reader();
        meter.process(&sine(5 * SECOND, 0.1, REFERENCE_HZ, SAMPLE_RATE));
        let tone_level = reader.short_term_lufs();
        // 2.9 s of silence leaves 100 ms of tone in the 3 s window.
        meter.process(&vec![0.0; 29 * SECOND / 10]);
        let expected = tone_level + 10.0 * (0.1_f32 / 3.0).log10();
        assert_close(
            reader.short_term_lufs(),
            expected,
            0.15,
            "2.9 s after the tone",
        );
        meter.process(&vec![0.0; SECOND / 5]);
        assert_eq!(reader.short_term_lufs(), SILENCE_FLOOR_LUFS);
    }

    #[test]
    fn a_partly_filled_window_averages_the_audio_received_so_far() {
        let (momentary, short_term) = meter_reading_for_sine(SAMPLE_RATE, 0.1, 0.5);
        assert_close(momentary, -23.01, 0.1, "momentary after 0.5 s");
        assert_close(short_term, -23.01, 0.2, "short-term after 0.5 s");
    }

    #[test]
    fn silence_reads_the_floor() {
        let mut meter = LoudnessMeter::new(SAMPLE_RATE);
        let reader = meter.reader();
        assert_eq!(reader.momentary_lufs(), SILENCE_FLOOR_LUFS);
        assert_eq!(reader.short_term_lufs(), SILENCE_FLOOR_LUFS);
        meter.process(&vec![0.0; 4 * SECOND]);
        assert_eq!(reader.momentary_lufs(), SILENCE_FLOOR_LUFS);
        assert_eq!(reader.short_term_lufs(), SILENCE_FLOOR_LUFS);
        // Far below the floor (-120 dBFS sine) also reads the floor.
        meter.process(&sine(SECOND, 1.0e-6, REFERENCE_HZ, SAMPLE_RATE));
        assert_eq!(reader.momentary_lufs(), SILENCE_FLOOR_LUFS);
    }

    #[test]
    fn readings_do_not_depend_on_the_block_size() {
        let signal = sine(3 * SECOND, 0.2, REFERENCE_HZ, SAMPLE_RATE);
        let mut reference = LoudnessMeter::new(SAMPLE_RATE);
        reference.process(&signal);
        for block in [1, 7, 333, 480, 4_096] {
            let mut meter = LoudnessMeter::new(SAMPLE_RATE);
            for chunk in signal.chunks(block) {
                meter.process(chunk);
            }
            assert_eq!(
                meter.reader().momentary_lufs(),
                reference.reader().momentary_lufs(),
                "block {block}"
            );
            assert_eq!(
                meter.reader().short_term_lufs(),
                reference.reader().short_term_lufs(),
                "block {block}"
            );
        }
    }

    #[test]
    fn reset_clears_the_windows_and_the_readings() {
        let mut meter = LoudnessMeter::new(SAMPLE_RATE);
        let reader = meter.reader();
        meter.process(&sine(SECOND, 0.5, REFERENCE_HZ, SAMPLE_RATE));
        assert!(reader.momentary_lufs() > SILENCE_FLOOR_LUFS);
        meter.reset();
        assert_eq!(reader.momentary_lufs(), SILENCE_FLOOR_LUFS);
        assert_eq!(reader.short_term_lufs(), SILENCE_FLOOR_LUFS);
        meter.process(&vec![0.0; SECOND]);
        assert_eq!(reader.short_term_lufs(), SILENCE_FLOOR_LUFS);
    }

    #[test]
    fn prepare_changes_the_sample_rate_and_clears_state() {
        let mut meter = LoudnessMeter::new(SAMPLE_RATE);
        let reader = meter.reader();
        meter.process(&sine(SECOND, 0.5, REFERENCE_HZ, SAMPLE_RATE));
        meter.prepare(96_000.0);
        assert_eq!(reader.momentary_lufs(), SILENCE_FLOOR_LUFS);
        meter.process(&sine(2 * 96_000, 0.1, REFERENCE_HZ, 96_000.0));
        assert_close(
            reader.momentary_lufs(),
            -23.01,
            TOLERANCE_LU,
            "after prepare",
        );
    }

    #[test]
    fn readers_are_clones_of_one_shared_value() {
        let mut meter = LoudnessMeter::new(SAMPLE_RATE);
        let first = meter.reader();
        let second = first.clone();
        meter.process(&sine(SECOND, 0.1, REFERENCE_HZ, SAMPLE_RATE));
        assert_eq!(first.momentary_lufs(), second.momentary_lufs());
        let moved = std::thread::spawn(move || second.momentary_lufs())
            .join()
            .expect("reader thread panicked");
        assert_eq!(moved, first.momentary_lufs());
    }

    #[test]
    fn hostile_input_keeps_the_readings_finite() {
        let mut meter = LoudnessMeter::new(SAMPLE_RATE);
        let mut signal = sine(SECOND, 0.1, REFERENCE_HZ, SAMPLE_RATE);
        signal[10] = f32::NAN;
        signal[20] = f32::INFINITY;
        signal[30] = f32::NEG_INFINITY;
        meter.process(&signal);
        meter.process(&sine(2 * SECOND, 0.1, REFERENCE_HZ, SAMPLE_RATE));
        assert_close(
            meter.reader().momentary_lufs(),
            -23.01,
            TOLERANCE_LU,
            "after NaN",
        );
    }

    #[test]
    fn invalid_sample_rates_fall_back_to_a_working_meter() {
        for sample_rate in [0.0, -5.0, f32::NAN, f32::INFINITY] {
            let mut meter = LoudnessMeter::new(sample_rate);
            meter.process(&sine(SECOND, 0.1, REFERENCE_HZ, SAMPLE_RATE));
            assert!(meter.reader().momentary_lufs().is_finite());
        }
    }

    /// Prints measured figures; run with `--ignored --nocapture`.
    #[test]
    #[ignore = "prints figures for the report"]
    fn print_measured_figures() {
        let derived = k_weighting_coefficients(SAMPLE_RATE);
        eprintln!(
            "K gain at 997 Hz: {:.4} dB",
            k_weighting_db(&derived, REFERENCE_HZ)
        );
        for sample_rate in [44_100.0_f32, 48_000.0, 96_000.0] {
            for amplitude in [1.0_f32, 0.1] {
                let (momentary, short_term) = meter_reading_for_sine(sample_rate, amplitude, 5.0);
                eprintln!(
                    "{sample_rate} Hz, amplitude {amplitude}: momentary {momentary:.3}, short-term {short_term:.3}, expected {:.3}",
                    expected_sine_lufs(amplitude)
                );
            }
        }
    }
}
