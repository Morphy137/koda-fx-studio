//! Peak and RMS metering: pure block statistics plus a lock-free accumulator.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::status::LevelReading;

/// Peak and sum of squares of one block; non-finite samples are ignored.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BlockStats {
    pub peak: f32,
    pub sum_squares: f64,
}

pub fn block_stats(block: &[f32]) -> BlockStats {
    let mut peak = 0.0f32;
    let mut sum_squares = 0.0f64;
    for &sample in block {
        let magnitude = sample.abs();
        if !magnitude.is_finite() {
            continue;
        }
        if magnitude > peak {
            peak = magnitude;
        }
        sum_squares += f64::from(magnitude) * f64::from(magnitude);
    }
    BlockStats { peak, sum_squares }
}

/// Accumulates levels on the audio thread; the control side reads and resets it.
///
/// Peaks are stored as the bit pattern of a non-negative `f32`, whose integer order equals the
/// numeric order, so `fetch_max` is enough.
#[derive(Debug, Default)]
pub struct AtomicMeter {
    peak_bits: AtomicU32,
    sum_squares_bits: AtomicU64,
    samples: AtomicU64,
}

impl AtomicMeter {
    /// Folds one block into the accumulator and returns its statistics. Lock-free and
    /// allocation-free.
    pub fn record(&self, block: &[f32]) -> BlockStats {
        if block.is_empty() {
            return BlockStats::default();
        }
        let stats = block_stats(block);
        self.peak_bits
            .fetch_max(stats.peak.to_bits(), Ordering::Relaxed);
        // The only other writer is `take`, which swaps; a CAS loop keeps both correct.
        // Written out by hand because the std helper for this was renamed between
        // toolchain releases and the build must pass on both.
        let mut current = self.sum_squares_bits.load(Ordering::Relaxed);
        loop {
            let updated = (f64::from_bits(current) + stats.sum_squares).to_bits();
            match self.sum_squares_bits.compare_exchange_weak(
                current,
                updated,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => current = actual,
            }
        }
        self.samples
            .fetch_add(block.len() as u64, Ordering::Relaxed);
        stats
    }

    /// Observes the current window without resetting it. Concurrent writes can make the
    /// individual values approximate, just as they can during a destructive read.
    pub fn peek(&self) -> LevelReading {
        let peak = f32::from_bits(self.peak_bits.load(Ordering::Relaxed));
        let sum_squares = f64::from_bits(self.sum_squares_bits.load(Ordering::Relaxed));
        let samples = self.samples.load(Ordering::Relaxed);
        if samples == 0 {
            return LevelReading::default();
        }
        LevelReading {
            peak,
            rms: (sum_squares / samples as f64).sqrt() as f32,
        }
    }

    /// Returns the levels since the previous call and starts a new window.
    pub fn take(&self) -> LevelReading {
        let peak = f32::from_bits(self.peak_bits.swap(0, Ordering::Relaxed));
        let sum_squares = f64::from_bits(self.sum_squares_bits.swap(0, Ordering::Relaxed));
        let samples = self.samples.swap(0, Ordering::Relaxed);
        if samples == 0 {
            return LevelReading::default();
        }
        LevelReading {
            peak,
            rms: (sum_squares / samples as f64).sqrt() as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_of_a_square_wave() {
        let stats = block_stats(&[0.5, -0.5, 0.5, -0.5]);
        assert_eq!(stats.peak, 0.5);
        assert!((stats.sum_squares - 1.0).abs() < 1e-12);
    }

    #[test]
    fn non_finite_samples_are_ignored() {
        let stats = block_stats(&[f32::NAN, f32::INFINITY, 0.25]);
        assert_eq!(stats.peak, 0.25);
        assert!((stats.sum_squares - 0.0625).abs() < 1e-12);
    }

    #[test]
    fn meter_reports_peak_and_rms_then_resets() {
        let meter = AtomicMeter::default();
        meter.record(&[0.5, -0.5]);
        meter.record(&[1.0, 0.0]);
        let reading = meter.take();
        assert_eq!(reading.peak, 1.0);
        // sum of squares 0.25 + 0.25 + 1 + 0 over 4 samples.
        assert!((reading.rms - (1.5f32 / 4.0).sqrt()).abs() < 1e-6);
        assert_eq!(meter.take(), LevelReading::default());
    }

    #[test]
    fn empty_blocks_are_ignored() {
        let meter = AtomicMeter::default();
        meter.record(&[]);
        assert_eq!(meter.take(), LevelReading::default());
    }

    #[test]
    fn rms_of_a_sine_is_peak_over_root_two() {
        let meter = AtomicMeter::default();
        let sine: Vec<f32> = (0..4800)
            .map(|n| (std::f32::consts::TAU * 1000.0 * n as f32 / 48_000.0).sin() * 0.5)
            .collect();
        meter.record(&sine);
        let reading = meter.take();
        assert!((reading.rms - 0.5 / 2f32.sqrt()).abs() < 1e-3);
    }
}
