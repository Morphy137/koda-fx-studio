//! The contract every audio processor implements, and the buffer it works on.
//!
//! This module is the boundary between the real-time engine and all DSP code:
//! the engine owns the audio thread and calls [`Processor::process`] once per
//! block; processors never touch the OS.

/// Largest channel count a buffer can carry (stereo).
pub const MAX_CHANNELS: usize = 2;

/// Stream properties handed to a processor before it runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessSpec {
    /// Sample rate in hertz.
    pub sample_rate: f32,
    /// Upper bound for the number of frames in any block passed to `process`.
    pub max_block_frames: usize,
    /// Number of channels in every block (1 for the voice chain, up to [`MAX_CHANNELS`]).
    pub channels: usize,
}

/// A block of planar `f32` audio with a fixed capacity.
///
/// All storage is allocated in [`AudioBuffer::new`]; afterwards the buffer is
/// only resized logically with [`AudioBuffer::set_frames`], so it is safe to
/// use on the real-time thread.
#[derive(Debug, Clone)]
pub struct AudioBuffer {
    channels: [Vec<f32>; MAX_CHANNELS],
    channel_count: usize,
    frames: usize,
}

impl AudioBuffer {
    /// Allocates a silent buffer able to hold `max_frames` frames per channel.
    ///
    /// # Panics
    /// Panics if `channel_count` is zero or greater than [`MAX_CHANNELS`].
    /// Call this outside the real-time thread.
    pub fn new(channel_count: usize, max_frames: usize) -> Self {
        assert!(
            (1..=MAX_CHANNELS).contains(&channel_count),
            "channel count must be between 1 and {MAX_CHANNELS}"
        );
        Self {
            channels: [vec![0.0; max_frames], vec![0.0; max_frames]],
            channel_count,
            frames: max_frames,
        }
    }

    /// Allocates a buffer matching `spec`.
    pub fn for_spec(spec: &ProcessSpec) -> Self {
        Self::new(spec.channels, spec.max_block_frames)
    }

    /// Number of channels carried by this buffer.
    pub fn channel_count(&self) -> usize {
        self.channel_count
    }

    /// Number of valid frames in the current block.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Maximum number of frames the buffer can hold.
    pub fn capacity(&self) -> usize {
        self.channels[0].len()
    }

    /// Sets the number of valid frames, clamped to the capacity. Never allocates.
    pub fn set_frames(&mut self, frames: usize) {
        self.frames = frames.min(self.capacity());
    }

    /// Samples of one channel for the current block.
    ///
    /// Out-of-range channel indices are clamped to the last channel so the
    /// audio path can never panic.
    pub fn channel(&self, index: usize) -> &[f32] {
        &self.channels[self.clamp_channel(index)][..self.frames]
    }

    /// Mutable samples of one channel for the current block.
    pub fn channel_mut(&mut self, index: usize) -> &mut [f32] {
        let index = self.clamp_channel(index);
        &mut self.channels[index][..self.frames]
    }

    /// Both channels at once, for processors that need cross-channel access.
    /// For a mono buffer the second slice is empty.
    pub fn split_stereo_mut(&mut self) -> (&mut [f32], &mut [f32]) {
        let frames = self.frames;
        let second_len = if self.channel_count > 1 { frames } else { 0 };
        let (first, second) = self.channels.split_at_mut(1);
        (&mut first[0][..frames], &mut second[0][..second_len])
    }

    /// Zeroes the current block.
    pub fn clear(&mut self) {
        for index in 0..self.channel_count {
            self.channel_mut(index).fill(0.0);
        }
    }

    fn clamp_channel(&self, index: usize) -> usize {
        index.min(self.channel_count - 1)
    }
}

/// A real-time audio processor.
///
/// Lifecycle: the control thread calls [`Processor::prepare`] (allocation is
/// allowed there), then hands the processor to the audio thread, which calls
/// [`Processor::process`] once per block.
///
/// # Real-time contract for `process` and `reset`
/// No allocation, no locks, no blocking I/O, no logging and no panics.
/// Parameters are read from atomics or lock-free queues owned by the processor.
pub trait Processor: Send {
    /// Sizes internal state for `spec`. Called off the audio thread, before the
    /// first `process` call and again whenever the stream format changes.
    fn prepare(&mut self, spec: &ProcessSpec);

    /// Processes one block in place. `buffer.frames()` never exceeds
    /// `spec.max_block_frames` and the channel count matches `spec.channels`.
    fn process(&mut self, buffer: &mut AudioBuffer);

    /// Clears internal state (filter memories, delay lines) without
    /// reallocating, e.g. after a device reconnection or a bypass toggle.
    fn reset(&mut self);

    /// Delay this processor adds, in frames, at the prepared sample rate.
    fn latency_frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX_FRAMES: usize = 480;

    #[test]
    fn new_buffer_is_silent_and_full_length() {
        let buffer = AudioBuffer::new(2, MAX_FRAMES);
        assert_eq!(buffer.channel_count(), 2);
        assert_eq!(buffer.frames(), MAX_FRAMES);
        assert!(buffer.channel(0).iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn set_frames_is_clamped_to_capacity() {
        let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
        buffer.set_frames(MAX_FRAMES * 2);
        assert_eq!(buffer.frames(), MAX_FRAMES);
        buffer.set_frames(128);
        assert_eq!(buffer.channel(0).len(), 128);
    }

    #[test]
    fn out_of_range_channel_is_clamped() {
        let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
        buffer.channel_mut(0)[0] = 0.5;
        assert_eq!(buffer.channel(7)[0], 0.5);
    }

    #[test]
    fn split_stereo_gives_empty_second_slice_for_mono() {
        let mut mono = AudioBuffer::new(1, MAX_FRAMES);
        let (left, right) = mono.split_stereo_mut();
        assert_eq!(left.len(), MAX_FRAMES);
        assert!(right.is_empty());

        let mut stereo = AudioBuffer::new(2, MAX_FRAMES);
        let (left, right) = stereo.split_stereo_mut();
        assert_eq!(left.len(), right.len());
    }

    #[test]
    fn clear_zeroes_the_current_block() {
        let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
        buffer.channel_mut(1).fill(1.0);
        buffer.clear();
        assert!(buffer.channel(1).iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn for_spec_matches_the_spec() {
        let spec = ProcessSpec {
            sample_rate: 48_000.0,
            max_block_frames: 256,
            channels: 1,
        };
        let buffer = AudioBuffer::for_spec(&spec);
        assert_eq!(buffer.channel_count(), 1);
        assert_eq!(buffer.capacity(), 256);
    }
}
