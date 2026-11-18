//! Tap processors that copy the audio flowing through the chain to the visualiser.
//!
//! A tap is a pass-through processor. While the visualiser is enabled it copies each mono block
//! into a lock-free single-producer ring; the control side drains the ring through the matching
//! [`TapReader`]. While disabled (the default) `process` returns before touching anything, so an
//! idle or hidden window costs nothing. When the ring is full the newest samples are dropped and
//! counted, never blocking the audio thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use fs_dsp::chain::ProcessorId;
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use rtrb::{Consumer, Producer, RingBuffer};

/// Id of the tap right after the input gain.
pub const INPUT_TAP_ID: ProcessorId = ProcessorId(11);
/// Id of the tap at the very end of the chain.
pub const OUTPUT_TAP_ID: ProcessorId = ProcessorId(12);

/// Capacity of a tap's ring, in samples (about 340 ms at 48 kHz, ten publisher periods).
pub const TAP_RING_CAPACITY: usize = 16_384;

/// State shared by the two halves of a tap.
#[derive(Debug, Default)]
struct TapShared {
    enabled: AtomicBool,
    /// Samples that did not fit in the ring, since the tap was created.
    dropped_samples: AtomicU64,
}

/// The audio-thread half: a pass-through processor.
pub struct VisualTap {
    producer: Producer<f32>,
    shared: Arc<TapShared>,
}

/// The control-thread half: enables the tap and drains what it copied.
pub struct TapReader {
    consumer: Consumer<f32>,
    shared: Arc<TapShared>,
}

/// Creates a tap and its reader, with the tap disabled.
pub fn tap_pair() -> (VisualTap, TapReader) {
    tap_pair_with_capacity(TAP_RING_CAPACITY)
}

fn tap_pair_with_capacity(capacity: usize) -> (VisualTap, TapReader) {
    let (producer, consumer) = RingBuffer::new(capacity);
    let shared = Arc::new(TapShared::default());
    (
        VisualTap {
            producer,
            shared: Arc::clone(&shared),
        },
        TapReader { consumer, shared },
    )
}

impl TapReader {
    /// Switches the copy on or off. Enabling discards stale samples first, so the next frame
    /// starts from fresh audio.
    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled {
            self.drain(|_| {});
        }
        self.shared.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn is_enabled(&self) -> bool {
        self.shared.enabled.load(Ordering::Relaxed)
    }

    /// Samples that did not fit in the ring, in total.
    pub fn dropped_samples(&self) -> u64 {
        self.shared.dropped_samples.load(Ordering::Relaxed)
    }

    /// Hands everything copied so far, oldest first, to `consume` (up to two slices, because the
    /// ring wraps around). Returns the number of samples drained.
    pub fn drain(&mut self, mut consume: impl FnMut(&[f32])) -> usize {
        let available = self.consumer.slots();
        if available == 0 {
            return 0;
        }
        let Ok(chunk) = self.consumer.read_chunk(available) else {
            return 0;
        };
        let (first, second) = chunk.as_slices();
        consume(first);
        consume(second);
        chunk.commit_all();
        available
    }
}

impl Processor for VisualTap {
    fn prepare(&mut self, _spec: &ProcessSpec) {}

    fn process(&mut self, buffer: &mut AudioBuffer) {
        if !self.shared.enabled.load(Ordering::Relaxed) {
            return;
        }
        let (_, dropped) = self.producer.push_partial_slice(buffer.channel(0));
        if !dropped.is_empty() {
            self.shared
                .dropped_samples
                .fetch_add(dropped.len() as u64, Ordering::Relaxed);
        }
    }

    fn reset(&mut self) {}

    fn latency_frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK_FRAMES: usize = 480;

    fn ramp_block(first_value: usize) -> AudioBuffer {
        let mut buffer = AudioBuffer::new(1, BLOCK_FRAMES);
        for (index, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = (first_value + index) as f32;
        }
        buffer
    }

    fn drained(reader: &mut TapReader) -> Vec<f32> {
        let mut samples = Vec::new();
        reader.drain(|chunk| samples.extend_from_slice(chunk));
        samples
    }

    #[test]
    fn a_disabled_tap_copies_nothing() {
        let (mut tap, mut reader) = tap_pair();
        let mut buffer = ramp_block(0);
        tap.process(&mut buffer);
        assert!(drained(&mut reader).is_empty());
        assert_eq!(reader.dropped_samples(), 0);
        assert!(!reader.is_enabled());
    }

    #[test]
    fn an_enabled_tap_copies_in_order_and_leaves_the_audio_untouched() {
        let (mut tap, mut reader) = tap_pair();
        reader.set_enabled(true);
        let mut first = ramp_block(0);
        let mut second = ramp_block(BLOCK_FRAMES);
        let expected: Vec<f32> = first
            .channel(0)
            .iter()
            .chain(second.channel(0))
            .copied()
            .collect();
        tap.process(&mut first);
        tap.process(&mut second);
        assert_eq!(first.channel(0), ramp_block(0).channel(0));
        assert_eq!(drained(&mut reader), expected);
        assert!(drained(&mut reader).is_empty());
        assert_eq!(tap.latency_frames(), 0);
    }

    #[test]
    fn a_full_ring_drops_the_newest_samples_and_counts_them() {
        let capacity = 1_000;
        let (mut tap, mut reader) = tap_pair_with_capacity(capacity);
        reader.set_enabled(true);
        for block in 0..3 {
            tap.process(&mut ramp_block(block * BLOCK_FRAMES));
        }
        let kept = drained(&mut reader);
        assert_eq!(kept.len(), capacity);
        let expected: Vec<f32> = (0..capacity).map(|index| index as f32).collect();
        assert_eq!(kept, expected, "the oldest samples are the ones kept");
        assert_eq!(
            reader.dropped_samples(),
            (3 * BLOCK_FRAMES - capacity) as u64
        );
        // Draining made room again.
        tap.process(&mut ramp_block(0));
        assert_eq!(drained(&mut reader).len(), BLOCK_FRAMES);
    }

    #[test]
    fn enabling_discards_stale_samples() {
        let (mut tap, mut reader) = tap_pair();
        reader.set_enabled(true);
        tap.process(&mut ramp_block(0));
        reader.set_enabled(false);
        tap.process(&mut ramp_block(0));
        reader.set_enabled(true);
        assert!(drained(&mut reader).is_empty());
    }
}
