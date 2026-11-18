//! Level metering from the audio thread to the UI.
//!
//! The audio thread owns a [`Meter`] and feeds it blocks; the control thread
//! holds any number of [`MeterReader`] clones. Communication is two atomics, so
//! neither side ever waits for the other.

use crate::gain::linear_to_db;
use crate::param::AtomicF32;
use crate::processor::AudioBuffer;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// Length of the RMS averaging window in seconds.
pub const RMS_WINDOW_SECONDS: f32 = 0.3;

/// State shared between a [`Meter`] and its readers.
#[derive(Debug)]
struct MeterShared {
    /// Peak since the last read, as `f32` bits. Non-negative floats order like
    /// their bit patterns, so `fetch_max` on the bits is a float max.
    peak_bits: AtomicU32,
    rms_linear: AtomicF32,
}

/// Levels at the moment of a read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterSnapshot {
    /// Highest absolute sample since the previous snapshot (linear).
    pub peak_linear: f32,
    /// [`peak_linear`](Self::peak_linear) in dBFS, `SILENCE_DB` at the floor.
    pub peak_db: f32,
    /// RMS over the last ~300 ms (linear).
    pub rms_linear: f32,
    /// [`rms_linear`](Self::rms_linear) in dBFS, `SILENCE_DB` at the floor.
    pub rms_db: f32,
}

/// Audio-thread side of a level meter (one logical channel).
///
/// Multi-channel buffers are measured as the mean power across channels, with
/// the peak taken over all channels.
#[derive(Debug)]
pub struct Meter {
    shared: Arc<MeterShared>,
    squares: Vec<f32>,
    write_index: usize,
    running_sum: f64,
}

impl Meter {
    /// Creates a meter for `sample_rate`. Allocates the RMS window.
    pub fn new(sample_rate: f32) -> Self {
        let window_frames = ((RMS_WINDOW_SECONDS * sample_rate).round() as usize).max(1);
        Self {
            shared: Arc::new(MeterShared {
                peak_bits: AtomicU32::new(0),
                rms_linear: AtomicF32::new(0.0),
            }),
            squares: vec![0.0; window_frames],
            write_index: 0,
            running_sum: 0.0,
        }
    }

    /// Creates a reader handle for the control thread.
    pub fn reader(&self) -> MeterReader {
        MeterReader {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Feeds one block of mono samples. Real-time safe.
    pub fn process(&mut self, samples: &[f32]) {
        let mut block_peak = 0.0_f32;
        for &sample in samples {
            let sample = finite_or_zero(sample);
            block_peak = block_peak.max(sample.abs());
            self.push_square(sample * sample);
        }
        self.publish(block_peak);
    }

    /// Feeds a whole buffer (all channels). Real-time safe.
    pub fn process_buffer(&mut self, buffer: &AudioBuffer) {
        let channel_count = buffer.channel_count();
        let mut block_peak = 0.0_f32;
        for frame in 0..buffer.frames() {
            let mut power_sum = 0.0_f32;
            for channel in 0..channel_count {
                let sample =
                    finite_or_zero(buffer.channel(channel).get(frame).copied().unwrap_or(0.0));
                block_peak = block_peak.max(sample.abs());
                power_sum += sample * sample;
            }
            self.push_square(power_sum / channel_count as f32);
        }
        self.publish(block_peak);
    }

    /// Clears the RMS window and the published levels. Real-time safe.
    pub fn reset(&mut self) {
        self.squares.fill(0.0);
        self.running_sum = 0.0;
        self.write_index = 0;
        self.shared.peak_bits.store(0, Ordering::Relaxed);
        self.shared.rms_linear.store(0.0);
    }

    fn push_square(&mut self, square: f32) {
        let Some(slot) = self.squares.get_mut(self.write_index) else {
            return;
        };
        self.running_sum += f64::from(square) - f64::from(*slot);
        *slot = square;
        self.write_index += 1;
        if self.write_index >= self.squares.len() {
            self.write_index = 0;
        }
    }

    fn publish(&self, block_peak: f32) {
        self.shared
            .peak_bits
            .fetch_max(block_peak.to_bits(), Ordering::Relaxed);
        let mean_square = (self.running_sum.max(0.0)) / self.squares.len() as f64;
        self.shared.rms_linear.store(mean_square.sqrt() as f32);
    }
}

fn finite_or_zero(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

/// Control-thread handle that reads levels published by a [`Meter`].
#[derive(Debug, Clone)]
pub struct MeterReader {
    shared: Arc<MeterShared>,
}

impl MeterReader {
    /// Returns the current levels and restarts peak hold.
    ///
    /// The peak is the maximum since the previous snapshot taken through any
    /// reader of the same meter; the RMS is the latest windowed value.
    pub fn snapshot(&self) -> MeterSnapshot {
        let peak_linear = f32::from_bits(self.shared.peak_bits.swap(0, Ordering::Relaxed));
        let rms_linear = self.shared.rms_linear.load();
        MeterSnapshot {
            peak_linear,
            peak_db: linear_to_db(peak_linear),
            rms_linear,
            rms_db: linear_to_db(rms_linear),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gain::SILENCE_DB;
    use std::f32::consts::TAU;
    use std::thread;

    const SAMPLE_RATE: f32 = 48_000.0;
    const SINE_HZ: f32 = 1_000.0;
    const SINE_RMS_DB: f32 = -3.0103;
    const DB_TOLERANCE: f32 = 0.05;

    fn sine(frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| (TAU * SINE_HZ * n as f32 / SAMPLE_RATE).sin())
            .collect()
    }

    #[test]
    fn silence_reads_as_silence_db() {
        let mut meter = Meter::new(SAMPLE_RATE);
        let reader = meter.reader();
        meter.process(&[0.0; 512]);
        let snapshot = reader.snapshot();
        assert_eq!(snapshot.peak_db, SILENCE_DB);
        assert_eq!(snapshot.rms_db, SILENCE_DB);
    }

    #[test]
    fn full_scale_sine_has_minus_three_db_rms_and_unity_peak() {
        let mut meter = Meter::new(SAMPLE_RATE);
        let reader = meter.reader();
        let block = sine(4_800);
        for _ in 0..8 {
            meter.process(&block);
        }
        let snapshot = reader.snapshot();
        assert!((snapshot.rms_db - SINE_RMS_DB).abs() < DB_TOLERANCE);
        assert!((snapshot.peak_linear - 1.0).abs() < 1e-3);
    }

    #[test]
    fn peak_holds_across_blocks_and_resets_on_read() {
        let mut meter = Meter::new(SAMPLE_RATE);
        let reader = meter.reader();
        meter.process(&[0.1, -0.8, 0.2]);
        meter.process(&[0.3, 0.1]);
        assert_eq!(reader.snapshot().peak_linear, 0.8);
        let second = reader.snapshot();
        assert_eq!(second.peak_linear, 0.0);
        assert_eq!(second.peak_db, SILENCE_DB);
    }

    #[test]
    fn rms_decays_after_signal_stops() {
        let mut meter = Meter::new(SAMPLE_RATE);
        let reader = meter.reader();
        let block = sine(14_400);
        meter.process(&block);
        meter.process(&block);
        meter.process(&vec![0.0; 14_400]);
        assert!(reader.snapshot().rms_db < -100.0);
    }

    #[test]
    fn buffer_input_matches_slice_input() {
        let mut from_slice = Meter::new(SAMPLE_RATE);
        let mut from_buffer = Meter::new(SAMPLE_RATE);
        let block = sine(1_024);
        let mut buffer = AudioBuffer::new(2, 1_024);
        buffer.channel_mut(0).copy_from_slice(&block);
        buffer.channel_mut(1).copy_from_slice(&block);
        from_slice.process(&block);
        from_buffer.process_buffer(&buffer);
        let a = from_slice.reader().snapshot();
        let b = from_buffer.reader().snapshot();
        assert!((a.rms_linear - b.rms_linear).abs() < 1e-5);
        assert_eq!(a.peak_linear, b.peak_linear);
    }

    #[test]
    fn non_finite_samples_are_ignored() {
        let mut meter = Meter::new(SAMPLE_RATE);
        let reader = meter.reader();
        meter.process(&[f32::NAN, f32::INFINITY, 0.5]);
        let snapshot = reader.snapshot();
        assert_eq!(snapshot.peak_linear, 0.5);
        assert!(snapshot.rms_linear.is_finite());
    }

    #[test]
    fn concurrent_reader_sees_finite_bounded_values() {
        let mut meter = Meter::new(SAMPLE_RATE);
        let reader = meter.reader();
        let block = sine(256);
        let writer = thread::spawn(move || {
            for _ in 0..2_000 {
                meter.process(&block);
            }
        });
        for _ in 0..2_000 {
            let snapshot = reader.snapshot();
            assert!(snapshot.peak_linear.is_finite() && snapshot.peak_linear <= 1.001);
            assert!(snapshot.rms_linear.is_finite() && snapshot.rms_linear <= 1.001);
        }
        writer.join().expect("audio thread panicked");
    }

    #[test]
    fn unread_meter_keeps_running_without_issue() {
        let mut meter = Meter::new(SAMPLE_RATE);
        let block = sine(512);
        for _ in 0..100 {
            meter.process(&block);
        }
        meter.reset();
        assert_eq!(meter.reader().snapshot().rms_linear, 0.0);
    }
}
