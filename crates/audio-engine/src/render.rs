//! Event-driven render loop shared by the cable (exclusive or shared) and the monitor (shared).
//!
//! Exclusive streams are handed the whole device buffer on every event; shared streams keep
//! about one period queued (`target - current padding` frames are written).
//!
//! Real-time rules for everything reachable from [`RenderLoop::service`]: no allocation, no
//! locks, no logging, no panics.

use crate::convert::{bytes_per_frame, write_stereo_as_frames};
use crate::drift::writable_frames;
use crate::status::SampleFormat;
use crate::streams::OpenedRender;
use crate::sys::{RenderPacket, WaitOutcome};

/// Produces stereo audio for an output device.
pub trait StereoSource {
    /// Fills `out`; returns false when the block is silence (the packet is then flagged silent).
    fn fill(&mut self, out: &mut [[f32; 2]]) -> bool;
}

pub struct RenderLoop {
    opened: OpenedRender,
    scratch: Vec<[f32; 2]>,
    format: SampleFormat,
    channels: usize,
    bytes_per_frame: usize,
}

impl RenderLoop {
    /// Preallocates the stereo scratch buffer: one whole device buffer.
    pub fn new(opened: OpenedRender) -> Self {
        let format = opened.info.sample_format;
        let channels = usize::from(opened.info.channels);
        Self {
            scratch: vec![[0.0; 2]; opened.info.buffer_frames as usize],
            bytes_per_frame: bytes_per_frame(format, channels),
            format,
            channels,
            opened,
        }
    }

    /// Frames the device asks for per buffer event (the whole buffer in exclusive mode).
    pub fn request_frames(&self) -> usize {
        self.opened.info.period_frames as usize
    }

    pub fn wait(&self, timeout_ms: u32) -> WaitOutcome {
        self.opened.event.wait(timeout_ms)
    }

    /// Queues the initial silence and starts the stream.
    pub fn start(&self) -> windows::core::Result<()> {
        self.prefill_with_silence()?;
        self.opened.client.start()
    }

    pub fn stop(&self) {
        let _ = self.opened.client.stop();
    }

    /// Exclusive devices are primed with a whole buffer of zero bytes; shared ones with the
    /// same amount of silence the loop then maintains.
    fn prefill_with_silence(&self) -> windows::core::Result<()> {
        if self.opened.is_exclusive() {
            let frames = self.opened.info.buffer_frames;
            let mut packet = RenderPacket::acquire(&self.opened.service, frames)?;
            packet.bytes_mut(self.bytes_per_frame).fill(0);
            return Ok(());
        }
        let mut packet =
            RenderPacket::acquire(&self.opened.service, self.opened.target_padding_frames)?;
        packet.mark_silent();
        Ok(())
    }

    /// Writes as many frames as the device wants after one buffer event.
    pub fn service(&mut self, source: &mut impl StereoSource) -> windows::core::Result<()> {
        let frames = self.frames_to_write()?;
        if frames == 0 {
            return Ok(());
        }
        let mut packet = RenderPacket::acquire(&self.opened.service, frames)?;
        let Some(stereo) = self.scratch.get_mut(..frames as usize) else {
            packet.mark_silent();
            packet.bytes_mut(self.bytes_per_frame).fill(0);
            return Ok(());
        };
        if !source.fill(stereo) {
            stereo.fill([0.0; 2]);
            packet.mark_silent();
        }
        write_stereo_as_frames(
            self.format,
            self.channels,
            stereo,
            packet.bytes_mut(self.bytes_per_frame),
        );
        Ok(())
    }

    fn frames_to_write(&self) -> windows::core::Result<u32> {
        if self.opened.is_exclusive() {
            return Ok(self.opened.info.buffer_frames);
        }
        let padding = self.opened.client.current_padding_frames()?;
        Ok(writable_frames(self.opened.target_padding_frames, padding)
            .min(self.opened.info.buffer_frames))
    }
}
