//! The far-end reference path between the loopback capture thread and the echo canceller.
//!
//! The capture side (an I/O thread in `fs-audio-engine`) pushes what the PC plays, downmixed to
//! mono at [`REFERENCE_SAMPLE_RATE`], into a lock-free SPSC ring through a [`ReferenceProducer`].
//! The audio thread reads it back through the canceller's aligner. Both sides only touch atomics
//! and the ring: no locks and no allocation after construction.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use rtrb::{Consumer, Producer, RingBuffer};

/// Sample rate of the reference signal, equal to the engine rate.
pub const REFERENCE_SAMPLE_RATE: u32 = 48_000;

/// Ring capacity: 0.5 s of mono reference. The aligner keeps ~15 ms in it
/// ([`crate::TARGET_FILL`]); the rest absorbs
/// scheduling hiccups and the time the canceller is bypassed (the producer then drops).
pub const REFERENCE_RING_CAPACITY: usize = REFERENCE_SAMPLE_RATE as usize / 2;

/// Counters and flags shared by both ends of the reference path.
#[derive(Debug, Default)]
pub struct ReferenceStatus {
    stream_open: AtomicBool,
    dropped_frames: AtomicU64,
    underruns: AtomicU64,
    /// Low-passed ring fill seen by the aligner (frames, `f64` bits); 0 until it first reads.
    fill_bits: AtomicU64,
    /// The aligner's read ratio (`f64` bits); 0 until it first reads.
    ratio_bits: AtomicU64,
}

impl ReferenceStatus {
    /// True while a loopback stream is delivering the reference.
    pub fn is_stream_open(&self) -> bool {
        self.stream_open.load(Ordering::Relaxed)
    }

    /// Reference frames lost because the ring was full (the canceller was not reading).
    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames.load(Ordering::Relaxed)
    }

    /// Times the canceller found the ring empty mid-block and re-primed.
    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    /// The aligner's low-passed ring fill, in frames, once it has started reading.
    pub fn reference_fill_frames(&self) -> Option<f64> {
        let fill = f64::from_bits(self.fill_bits.load(Ordering::Relaxed));
        (self.ratio_bits.load(Ordering::Relaxed) != 0).then_some(fill)
    }

    /// The aligner's read ratio (reference frames per microphone frame), once it has started.
    pub fn read_ratio(&self) -> Option<f64> {
        let bits = self.ratio_bits.load(Ordering::Relaxed);
        (bits != 0).then(|| f64::from_bits(bits))
    }

    /// Called by the aligner on the audio thread: two relaxed stores.
    pub(crate) fn publish_alignment(&self, fill_frames: f64, ratio: f64) {
        self.fill_bits
            .store(fill_frames.to_bits(), Ordering::Relaxed);
        self.ratio_bits.store(ratio.to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn record_underrun(&self) {
        self.underruns.fetch_add(1, Ordering::Relaxed);
    }
}

/// Writing end of the reference ring, owned by the loopback capture thread.
pub struct ReferenceProducer {
    producer: Producer<f32>,
    status: Arc<ReferenceStatus>,
}

impl ReferenceProducer {
    /// Pushes interleaved frames, averaging the channels to mono. Non-finite samples become
    /// silence. Frames that do not fit are dropped and counted. Never allocates or blocks.
    pub fn push_interleaved(&mut self, samples: &[f32], channels: usize) {
        let channels = channels.max(1);
        let scale = 1.0 / channels as f32;
        let mut dropped = 0u64;
        for frame in samples.chunks_exact(channels) {
            let mono = frame.iter().sum::<f32>() * scale;
            let mono = if mono.is_finite() { mono } else { 0.0 };
            if self.producer.push(mono).is_err() {
                dropped += 1;
            }
        }
        self.record_dropped(dropped);
    }

    /// Pushes `frames` frames of silence (a packet flagged silent by the capture API).
    pub fn push_silence(&mut self, frames: usize) {
        let mut dropped = 0u64;
        for _ in 0..frames {
            if self.producer.push(0.0).is_err() {
                dropped += 1;
            }
        }
        self.record_dropped(dropped);
    }

    /// Publishes whether a loopback stream is currently open.
    pub fn set_stream_open(&self, open: bool) {
        self.status.stream_open.store(open, Ordering::Relaxed);
    }

    /// The shared status, for metering.
    pub fn status(&self) -> &Arc<ReferenceStatus> {
        &self.status
    }

    fn record_dropped(&self, dropped: u64) {
        if dropped > 0 {
            self.status
                .dropped_frames
                .fetch_add(dropped, Ordering::Relaxed);
        }
    }
}

impl std::fmt::Debug for ReferenceProducer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReferenceProducer")
            .field("free_slots", &self.producer.slots())
            .field("status", &self.status)
            .finish()
    }
}

/// Creates the reference ring. The consumer goes to the canceller's aligner.
pub(crate) fn reference_channel() -> (ReferenceProducer, Consumer<f32>, Arc<ReferenceStatus>) {
    let (producer, consumer) = RingBuffer::new(REFERENCE_RING_CAPACITY);
    let status = Arc::new(ReferenceStatus::default());
    (
        ReferenceProducer {
            producer,
            status: Arc::clone(&status),
        },
        consumer,
        status,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_frames_are_averaged_to_mono() {
        let (mut producer, mut consumer, _) = reference_channel();
        producer.push_interleaved(&[0.2, 0.4, -1.0, 1.0, f32::NAN, 0.0], 2);
        let read: Vec<f32> = std::iter::from_fn(|| consumer.pop().ok()).collect();
        assert_eq!(read.len(), 3);
        assert!((read[0] - 0.3).abs() < 1e-6);
        assert_eq!(read[1], 0.0);
        assert_eq!(read[2], 0.0, "non-finite input becomes silence");
    }

    #[test]
    fn a_full_ring_drops_and_counts() {
        let (mut producer, _consumer, status) = reference_channel();
        producer.push_silence(REFERENCE_RING_CAPACITY + 10);
        assert_eq!(status.dropped_frames(), 10);
    }

    #[test]
    fn stream_state_is_shared() {
        let (producer, _consumer, status) = reference_channel();
        assert!(!status.is_stream_open());
        producer.set_stream_open(true);
        assert!(status.is_stream_open());
    }
}
