//! Streaming fundamental-frequency detection for the pitch engine.
//!
//! A downsampled YIN difference function is evaluated every 10 ms. Construction
//! allocates fixed buffers; processing and reset do not allocate or do I/O.
//! A complete analysis window (about 34 ms) is needed after construction/reset.

/// Normalised difference above which a window is treated as unvoiced. Breathy
/// or noisy voiced speech commonly reaches 0.2, so the limit sits above that.
const VOICED_DIFFERENCE_LIMIT: f32 = 0.30;

/// How much worse than the best match an earlier minimum may be and still be
/// taken as the period.
const NEAR_BEST_MARGIN: f32 = 0.05;

/// Independent accumulators of the difference function, so it can be vectorised.
const DIFFERENCE_LANES: usize = 8;

/// Latest fundamental-frequency estimate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PitchEstimate {
    /// Frequency in hertz, or zero if unvoiced.
    pub frequency_hz: f32,
    /// Periodicity in the range 0..=1.
    pub confidence: f32,
    /// Whether the analysis window contains a sufficiently periodic signal.
    pub voiced: bool,
}

/// Streaming mono fundamental detector for the 60–500 Hz voice range.
///
/// Construct off the audio thread. Both processing methods return the latest
/// estimate, updated at a fixed sample-based cadence regardless of block size.
#[derive(Debug)]
pub struct PitchDetector {
    rate: f32,
    decimation: usize,
    decimation_count: usize,
    decimation_sum: f32,
    decimation_power: f32,
    ring: Vec<f32>,
    input_power: Vec<f32>,
    window: Vec<f32>,
    difference: Vec<f32>,
    write: usize,
    filled: usize,
    since_analysis: usize,
    hop: usize,
    min_lag: usize,
    max_lag: usize,
    estimate: PitchEstimate,
}

impl PitchDetector {
    /// Allocate a detector for 8,000–192,000 Hz; invalid rates use 48 kHz.
    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = if sample_rate.is_finite() && (8_000.0..=192_000.0).contains(&sample_rate)
        {
            sample_rate
        } else {
            48_000.0
        };
        let decimation = ((sample_rate / 12_000.0) as usize).max(1);
        let rate = sample_rate / decimation as f32;
        let min_lag = (rate / 500.0).floor() as usize;
        let max_lag = (rate / 60.0).ceil() as usize;
        let window_len = 2 * (max_lag + 1);
        Self {
            rate,
            decimation,
            decimation_count: 0,
            decimation_sum: 0.0,
            decimation_power: 0.0,
            ring: vec![0.0; window_len],
            input_power: vec![0.0; window_len],
            window: vec![0.0; window_len],
            difference: vec![0.0; max_lag + 2],
            write: 0,
            filled: 0,
            since_analysis: 0,
            hop: (rate / 100.0).round().max(1.0) as usize,
            min_lag,
            max_lag,
            estimate: PitchEstimate::default(),
        }
    }

    /// Feed arbitrary-length mono input and return the latest estimate.
    pub fn process(&mut self, samples: &[f32]) -> PitchEstimate {
        for &sample in samples {
            self.process_sample(sample);
        }
        self.estimate
    }

    /// Feed one sample and return the latest estimate without allocating.
    pub fn process_sample(&mut self, sample: f32) -> PitchEstimate {
        if self.push_sample(sample)
            && self.filled == self.ring.len()
            && self.since_analysis >= self.hop
        {
            self.since_analysis = 0;
            self.analyze();
        }
        self.estimate
    }

    /// Keeps the analysis history current without paying for the analysis, while
    /// nobody needs a pitch. The estimate reads as unvoiced meanwhile, and the
    /// first [`process_sample`](Self::process_sample) calls analyse right away.
    pub(super) fn track_sample(&mut self, sample: f32) {
        if self.push_sample(sample) {
            self.since_analysis = self.since_analysis.min(self.hop);
            self.estimate = PitchEstimate::default();
        }
    }

    /// Adds one input sample; true when it completed a decimated sample.
    fn push_sample(&mut self, sample: f32) -> bool {
        // Signals below -160 dBFS are irrelevant to the energy threshold and
        // can produce subnormals after decimation, even when inputs are normal.
        // A finite upper bound also prevents overflow in the analysis.
        let sample = if sample.is_finite() && sample.abs() >= 1.0e-8 {
            sample.clamp(-16.0, 16.0)
        } else {
            0.0
        };
        self.decimation_sum += sample;
        self.decimation_power += sample * sample;
        self.decimation_count += 1;
        if self.decimation_count != self.decimation {
            return false;
        }
        let value = self.decimation_sum / self.decimation as f32;
        self.input_power[self.write] = self.decimation_power / self.decimation as f32;
        self.decimation_sum = 0.0;
        self.decimation_power = 0.0;
        self.decimation_count = 0;
        self.ring[self.write] = value;
        self.write = (self.write + 1) % self.ring.len();
        self.filled = (self.filled + 1).min(self.ring.len());
        self.since_analysis += 1;
        true
    }

    /// Current estimate, initially unvoiced and cleared by reset.
    pub fn estimate(&self) -> PitchEstimate {
        self.estimate
    }

    /// Input samples needed to fill the first analysis window.
    pub fn window_frames(&self) -> usize {
        self.ring.len() * self.decimation
    }

    /// Analysis update interval in input samples after the first window.
    pub fn hop_frames(&self) -> usize {
        self.hop * self.decimation
    }

    /// Clear history and the current estimate without reallocating.
    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.input_power.fill(0.0);
        self.window.fill(0.0);
        self.difference.fill(0.0);
        self.write = 0;
        self.filled = 0;
        self.since_analysis = 0;
        self.decimation_count = 0;
        self.decimation_sum = 0.0;
        self.decimation_power = 0.0;
        self.estimate = PitchEstimate::default();
    }

    fn analyze(&mut self) {
        let len = self.ring.len();
        for (i, slot) in self.window.iter_mut().enumerate() {
            *slot = self.ring[(self.write + i) % len];
        }
        let count = self.max_lag + 1;
        // Reject near-silence including stationary DC before calculating YIN.
        let mean = self.window.iter().sum::<f32>() / len as f32;
        let energy = self
            .window
            .iter()
            .map(|x| (x - mean) * (x - mean))
            .sum::<f32>()
            / len as f32;
        // A nearly cancelled high-frequency input can leave a strong periodic
        // alias relative to its remaining energy. Compare with the input power;
        // this is a rejection guard, not a replacement for antialias filtering.
        let raw_power = self.input_power.iter().sum::<f32>() / len as f32;
        if energy < 1.0e-8 || energy < raw_power * 0.01 {
            self.estimate = PitchEstimate::default();
            return;
        }
        self.difference[0] = 1.0;
        let mut cumulative = 0.0;
        for lag in 1..=self.max_lag + 1 {
            let sum = squared_difference(&self.window[..count], &self.window[lag..lag + count]);
            cumulative += sum;
            self.difference[lag] = if cumulative > 1.0e-20 {
                sum * lag as f32 / cumulative
            } else {
                1.0
            };
        }
        self.estimate = PitchEstimate::default();
        // Reject a very strongly periodic out-of-range short period. A weaker
        // high harmonic alone is not enough: speech can have a fundamental
        // much quieter than its higher harmonics.
        let search_start = (self.min_lag / 4).max(2);
        for lag in search_start..self.min_lag {
            let center = self.difference[lag];
            if center < 0.02
                && center <= self.difference[lag - 1]
                && center < self.difference[lag + 1]
            {
                return;
            }
        }
        // Select the earliest minimum close to the best in-range match. A
        // fixed threshold alone can mistake a dominant harmonic for F0, while
        // a threshold glued to the best match picks twice the period whenever
        // consecutive glottal pulses differ slightly, as they do in real voices.
        let mut best = 1.0_f32;
        for lag in self.min_lag..=self.max_lag {
            let center = self.difference[lag];
            if center <= self.difference[lag - 1] && center < self.difference[lag + 1] {
                best = best.min(center);
            }
        }
        if best >= VOICED_DIFFERENCE_LIMIT {
            return;
        }
        let threshold = (best + NEAR_BEST_MARGIN).min(VOICED_DIFFERENCE_LIMIT);
        for lag in self.min_lag..=self.max_lag {
            let left = self.difference[lag - 1];
            let center = self.difference[lag];
            let right = self.difference[lag + 1];
            if center < threshold && center <= left && center < right {
                let curvature = left - 2.0 * center + right;
                let offset = if curvature > 1.0e-12 {
                    (0.5 * (left - right) / curvature).clamp(-0.5, 0.5)
                } else {
                    0.0
                };
                let frequency = self.rate / (lag as f32 + offset);
                if (59.5..=501.0).contains(&frequency) {
                    self.estimate = PitchEstimate {
                        frequency_hz: frequency.clamp(60.0, 500.0),
                        confidence: (1.0 - center).clamp(0.0, 1.0),
                        voiced: true,
                    };
                }
                break;
            }
        }
    }
}

/// Sum of squared differences of two equally long slices.
#[inline]
fn squared_difference(first: &[f32], second: &[f32]) -> f32 {
    let (first_chunks, first_tail) = first.as_chunks::<DIFFERENCE_LANES>();
    let (second_chunks, second_tail) = second.as_chunks::<DIFFERENCE_LANES>();
    let mut lanes = [0.0_f32; DIFFERENCE_LANES];
    for (a, b) in first_chunks.iter().zip(second_chunks) {
        for ((lane, x), y) in lanes.iter_mut().zip(a).zip(b) {
            let delta = x - y;
            *lane += delta * delta;
        }
    }
    let tail: f32 = first_tail
        .iter()
        .zip(second_tail)
        .map(|(x, y)| (x - y) * (x - y))
        .sum();
    lanes.iter().sum::<f32>() + tail
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone(rate: f32, frequency: f32, count: usize) -> Vec<f32> {
        (0..count)
            .map(|n| (TAU * frequency * n as f32 / rate).sin() * 0.5)
            .collect()
    }

    #[test]
    fn detects_range_at_common_sample_rates() {
        for rate in [8_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for frequency in [60.0, 80.0, 110.0, 180.0, 300.0, 440.0, 500.0] {
                let input = tone(rate, frequency, (rate * 0.1) as usize);
                let result = PitchDetector::new(rate).process(&input);
                assert!(result.voiced, "rate={rate}, target={frequency}: {result:?}");
                assert!(
                    (result.frequency_hz / frequency - 1.0).abs() < 0.015,
                    "rate={rate}, target={frequency}: {result:?}"
                );
                assert!(result.confidence > 0.9, "{result:?}");
            }
        }
    }

    #[test]
    fn detects_fundamental_when_high_harmonics_dominate() {
        let rate = 48_000.0;
        for (frequency, harmonic) in [
            (120.0_f32, 5.0_f32),
            (120.0, 6.0),
            (200.0, 4.0),
            (160.0, 4.0),
        ] {
            let samples: Vec<f32> = (0..9_600)
                .map(|n| {
                    let phase = TAU * frequency * n as f32 / rate;
                    0.2 * phase.sin() + 0.5 * (harmonic * phase).sin()
                })
                .collect();
            let result = PitchDetector::new(rate).process(&samples);
            assert!(
                result.voiced && (result.frequency_hz / frequency - 1.0).abs() < 0.015,
                "frequency={frequency}, harmonic={harmonic}, result={result:?}"
            );
        }
    }

    #[test]
    fn alternating_pulse_strength_does_not_halve_the_detected_pitch() {
        let rate = 48_000.0;
        for frequency in [130.0_f32, 160.0, 220.0, 250.0] {
            // Glottal pulses of real voices differ from one cycle to the next.
            // Twice the period then matches slightly better than the period.
            let period = rate / frequency;
            let input: Vec<f32> = (0..9_600)
                .map(|n| {
                    let cycle = (n as f32 / period) as usize;
                    let phase = (n as f32 / period).fract();
                    let strength = if cycle.is_multiple_of(2) { 1.1 } else { 0.9 };
                    0.4 * strength * (-12.0 * phase).exp() * (TAU * 4.0 * phase).sin()
                })
                .collect();
            let result = PitchDetector::new(rate).process(&input);
            assert!(
                result.voiced && (result.frequency_hz / frequency - 1.0).abs() < 0.02,
                "frequency={frequency}, result={result:?}"
            );
        }
    }

    #[test]
    fn detects_vowel_like_harmonic_signal() {
        let rate = 48_000.0;
        let frequency = 135.0;
        // A weak fundamental and strong formant-like upper harmonics.
        let input: Vec<_> = (0..4800)
            .map(|n| {
                let phase = TAU * frequency * n as f32 / rate;
                0.08 * phase.sin()
                    + 0.30 * (2.0 * phase).sin()
                    + 0.23 * (3.0 * phase).sin()
                    + 0.1 * (5.0 * phase).sin()
            })
            .collect();
        let result = PitchDetector::new(rate).process(&input);
        assert!(result.voiced, "{result:?}");
        assert!((result.frequency_hz - frequency).abs() < 2.0, "{result:?}");
        assert!(result.confidence > 0.9, "{result:?}");
    }

    #[test]
    fn rejects_silence_dc_and_random_noise() {
        let mut detector = PitchDetector::new(48_000.0);
        for constant in [0.0, 0.5, f32::MIN_POSITIVE / 2.0] {
            assert!(!detector.process(&vec![constant; 4800]).voiced);
            detector.reset();
        }
        let mut state = 7_u32;
        let noise: Vec<_> = (0..9600)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state as f32 / u32::MAX as f32 - 0.5) * 0.5
            })
            .collect();
        for chunk in noise.chunks(480) {
            assert!(!detector.process(chunk).voiced);
        }
    }

    #[test]
    fn arbitrary_blocks_and_sample_processing_match() {
        let input = tone(44_100.0, 233.0, 6000);
        let mut whole = PitchDetector::new(44_100.0);
        let expected = whole.process(&input);
        let mut chunked = PitchDetector::new(44_100.0);
        for chunk in input.chunks(37) {
            chunked.process(chunk);
        }
        let mut single = PitchDetector::new(44_100.0);
        for &sample in &input {
            single.process_sample(sample);
        }
        assert_eq!(expected, chunked.estimate());
        assert_eq!(expected, single.estimate());
        assert_eq!(expected, single.process(&[]));
    }

    #[test]
    fn reset_requires_new_full_window_and_drops_stale_pitch() {
        let mut detector = PitchDetector::new(48_000.0);
        let input = tone(48_000.0, 220.0, 5000);
        assert!(detector.process(&input).voiced);
        detector.reset();
        assert_eq!(detector.estimate(), PitchEstimate::default());
        let window = detector.window_frames();
        assert_eq!(
            detector.process(&input[..window - 1]),
            PitchEstimate::default()
        );
        assert!(detector.process(&input[window - 1..window]).voiced);
        assert!(detector.hop_frames() > 0);
    }

    #[test]
    fn bad_samples_cannot_poison_following_input() {
        let mut detector = PitchDetector::new(f32::NAN);
        detector.process(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX]);
        let result = detector.process(&tone(48_000.0, 220.0, 4800));
        assert!(result.voiced && result.confidence.is_finite(), "{result:?}");
        assert!((result.frequency_hz - 220.0).abs() < 2.0, "{result:?}");
    }

    #[test]
    fn vectorised_difference_matches_the_scalar_sum() {
        let signal = tone(12_000.0, 173.0, 420);
        for (lag, count) in [(1, 201), (37, 200), (200, 7), (5, 8)] {
            let scalar: f64 = (0..count)
                .map(|i| f64::from(signal[i] - signal[i + lag]).powi(2))
                .sum();
            let fast = squared_difference(&signal[..count], &signal[lag..lag + count]);
            assert!((f64::from(fast) - scalar).abs() <= scalar * 1.0e-5 + 1.0e-9);
        }
    }

    #[test]
    fn tracked_history_gives_a_pitch_as_soon_as_analysis_resumes() {
        let input = tone(48_000.0, 220.0, 4_800);
        let mut detector = PitchDetector::new(48_000.0);
        for &sample in &input[..4_000] {
            detector.track_sample(sample);
            assert!(!detector.estimate().voiced);
        }
        // No new window is needed: one decimated sample is enough.
        let resume = &input[4_000..4_000 + detector.decimation];
        let estimate = detector.process(resume);
        assert!(estimate.voiced, "{estimate:?}");
        assert!((estimate.frequency_hz - 220.0).abs() < 2.0, "{estimate:?}");
    }

    #[test]
    fn detects_a_steady_tone() {
        let samples: Vec<_> = (0..4800)
            .map(|n| (TAU * 220.0 * n as f32 / 48000.0).sin() * 0.5)
            .collect();
        let result = PitchDetector::new(48000.0).process(&samples);
        assert!(result.voiced, "{result:?}");
        assert!((result.frequency_hz - 220.0).abs() < 2.0, "{result:?}");
        assert!(result.confidence > 0.9, "{result:?}");
    }

    #[test]
    fn cancelling_normal_samples_do_not_leave_denormals() {
        let mut detector = PitchDetector::new(48_000.0);
        let near_zero = f32::from_bits(f32::MIN_POSITIVE.to_bits() + 8);
        detector.process(&[near_zero, -f32::MIN_POSITIVE, 0.0, 0.0]);
        assert!(detector.ring.iter().all(|x| *x == 0.0 || x.is_normal()));
    }

    #[test]
    fn rejects_sine_above_supported_range_instead_of_a_subharmonic() {
        let result = PitchDetector::new(48_000.0).process(&tone(48_000.0, 620.0, 9_600));
        assert!(!result.voiced, "out-of-range sine: {result:?}");
    }

    #[test]
    fn rejects_high_frequency_alias_even_when_periodic_after_decimation() {
        let result = PitchDetector::new(48_000.0).process(&tone(48_000.0, 11_900.0, 9_600));
        assert!(!result.voiced, "aliased high-frequency sine: {result:?}");
    }
}
