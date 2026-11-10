//! Capture and render packets: real-time access to WASAPI buffers (no allocation, no locks).

use std::ptr;

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT, IAudioCaptureClient,
    IAudioRenderClient,
};

/// Frames available to read from a capture client; zero when the buffer is empty.
pub fn next_packet_frames(client: &IAudioCaptureClient) -> windows::core::Result<u32> {
    // SAFETY: plain COM call on an initialised capture client.
    unsafe { client.GetNextPacketSize() }
}

/// A mapped capture packet, released back to WASAPI on drop.
pub struct CapturePacket<'a> {
    client: &'a IAudioCaptureClient,
    data: *const f32,
    frames: u32,
    flags: u32,
}

impl<'a> CapturePacket<'a> {
    /// Maps the next packet; `Ok(None)` when WASAPI reports an empty buffer.
    pub fn acquire(client: &'a IAudioCaptureClient) -> windows::core::Result<Option<Self>> {
        let mut data: *mut u8 = ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        // SAFETY: all out-pointers refer to live locals; a successful call is paired with
        // ReleaseBuffer in `Drop`.
        unsafe { client.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }?;
        if frames == 0 || data.is_null() {
            return Ok(None);
        }
        Ok(Some(Self {
            client,
            data: data.cast_const().cast::<f32>(),
            frames,
            flags,
        }))
    }

    pub fn frames(&self) -> usize {
        self.frames as usize
    }

    pub fn is_silent(&self) -> bool {
        self.flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0
    }

    pub fn has_discontinuity(&self) -> bool {
        self.flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0
    }

    /// Interleaved f32 samples of the packet. The stream is always opened as 32-bit float.
    pub fn samples(&self, channels: usize) -> &[f32] {
        // SAFETY: WASAPI guarantees `frames * channels` f32 samples (the stream format is
        // 32-bit float with `channels` channels) at a suitably aligned address, valid until
        // ReleaseBuffer, which only happens in `Drop` after this borrow ends.
        unsafe { std::slice::from_raw_parts(self.data, self.frames as usize * channels) }
    }
}

impl Drop for CapturePacket<'_> {
    fn drop(&mut self) {
        // SAFETY: releases exactly the frames obtained by the matching GetBuffer.
        let _ = unsafe { self.client.ReleaseBuffer(self.frames) };
    }
}

/// A mapped render buffer, released (with its flags) back to WASAPI on drop.
pub struct RenderPacket<'a> {
    client: &'a IAudioRenderClient,
    data: *mut u8,
    frames: u32,
    flags: u32,
}

impl<'a> RenderPacket<'a> {
    pub fn acquire(client: &'a IAudioRenderClient, frames: u32) -> windows::core::Result<Self> {
        // SAFETY: a successful call is paired with ReleaseBuffer in `Drop`.
        let data = unsafe { client.GetBuffer(frames) }?;
        Ok(Self {
            client,
            data,
            frames,
            flags: 0,
        })
    }

    /// Tells the engine to treat the packet as silence, whatever it contains.
    pub fn mark_silent(&mut self) {
        self.flags |= AUDCLNT_BUFFERFLAGS_SILENT.0 as u32;
    }

    /// Writable raw bytes of the packet.
    pub fn bytes_mut(&mut self, bytes_per_frame: usize) -> &mut [u8] {
        // SAFETY: WASAPI hands out `frames * nBlockAlign` bytes, exclusively ours until
        // ReleaseBuffer in `Drop`; callers pass the stream's `nBlockAlign` as `bytes_per_frame`.
        unsafe { std::slice::from_raw_parts_mut(self.data, self.frames as usize * bytes_per_frame) }
    }
}

impl Drop for RenderPacket<'_> {
    fn drop(&mut self) {
        // SAFETY: releases exactly the frames obtained by the matching GetBuffer.
        let _ = unsafe { self.client.ReleaseBuffer(self.frames, self.flags) };
    }
}
