//! Render thread: WASAPI event-driven playback fed from the SPSC ring buffer. Shared mode by
//! default; a virtual cable can opt into exclusive mode, where the whole device buffer is written
//! on every event after converting the internal f32 frames to the device's sample format.
//!
//! Real-time rules for everything reachable from `RenderWorker::run`: no allocation, no locks,
//! no printing, no panics. Statistics are published through relaxed atomics only.
//!
//! The render loop keeps the device buffer padding near a target of N device periods instead of
//! topping it up to the whole buffer, so the measured render padding is realistic.
//!
//! For the ring source, the render thread is also the sampling point for the ring fill level:
//! each time it writes it records how many frames are queued before it reads. Until the ring holds
//! one full capture period plus one render request ("priming"), silence is played and neither fill
//! nor underruns are recorded, so the start-up transient does not pollute the figures.

use std::io;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use rtrb::Consumer;
use windows::Win32::Media::Audio::{IAudioClient, IAudioRenderClient};

use crate::exclusive::{ExclusiveSampleFormat, write_samples};
use crate::flow::Flow;
use crate::queue_policy::{
    ring_is_primed, startup_backlog_frames, target_padding_frames, writable_frames,
};
use crate::stats::SharedStats;
use crate::stream::{
    E_FAIL_CODE, OpenedStream, ReportSender, StreamPlan, hresult_bits, prepare_thread,
};
use crate::wasapi::{
    RenderPacket, WaitOutcome, current_padding_frames, render_service, start_stream, stop_stream,
};

/// Wake-up interval used to notice a stop request when no buffer event arrives.
const EVENT_WAIT_TIMEOUT_MS: u32 = 100;

/// Producer of the frames written into the render buffer; runs on the real-time render thread,
/// so implementations must not allocate, lock, print or panic.
pub trait FrameSource {
    /// Fills `output` (interleaved frames). `padding_frames` is the audio already queued in the
    /// device buffer before this write. Returns false when the packet must be played as silence.
    fn fill(&mut self, output: &mut [f32], padding_frames: u32) -> bool;
}

/// Plays the SPSC ring filled by the capture thread (the `run` command).
pub fn spawn(
    plan: StreamPlan,
    consumer: Consumer<f32>,
    stats: Arc<SharedStats>,
    reports: ReportSender,
    render_periods: u32,
) -> io::Result<JoinHandle<()>> {
    let channels = usize::from(plan.format.channels);
    let reader_stats = Arc::clone(&stats);
    spawn_source(plan, stats, reports, render_periods, move |_| RingReader {
        consumer,
        stats: reader_stats,
        channels,
        primed: false,
    })
}

/// Plays any [`FrameSource`]. The source is built on the render thread, after the stream has
/// been opened. The render buffer is kept near `render_periods` device periods of padding.
pub fn spawn_source<S, B>(
    plan: StreamPlan,
    stats: Arc<SharedStats>,
    reports: ReportSender,
    render_periods: u32,
    build_source: B,
) -> io::Result<JoinHandle<()>>
where
    S: FrameSource,
    B: FnOnce(&OpenedStream) -> S + Send + 'static,
{
    thread::Builder::new()
        .name("render".to_owned())
        .spawn(move || {
            thread_main(plan, stats, reports, render_periods, build_source);
        })
}

fn thread_main<S, B>(
    plan: StreamPlan,
    stats: Arc<SharedStats>,
    reports: ReportSender,
    render_periods: u32,
    build_source: B,
) where
    S: FrameSource,
    B: FnOnce(&OpenedStream) -> S,
{
    let context = match prepare_thread(&plan) {
        Ok(context) => context,
        Err(error) => {
            let _ = reports.send(Err(error));
            return;
        }
    };
    let render = match render_service(&context.opened.client) {
        Ok(render) => render,
        Err(error) => {
            let _ = reports.send(Err(error));
            return;
        }
    };
    let report = &context.opened.report;
    let source = build_source(&context.opened);
    let channels = usize::from(plan.format.channels);
    let mut worker = RenderWorker {
        render,
        source,
        stats,
        channels,
        exclusive: report.exclusive.as_ref().map(|exclusive| {
            ExclusiveOutput::new(
                exclusive.sample_format,
                plan.format.channels,
                report.buffer_frames,
            )
        }),
        target_padding_frames: target_padding_frames(
            report.period_frames,
            render_periods,
            report.buffer_frames,
        ),
    };

    if reports.send(Ok(report.clone())).is_err() {
        return;
    }
    worker.run(&context.opened);
}

/// State of an exclusive-mode stream: the device sample format and a scratch buffer, allocated
/// before the real-time loop, that holds one whole device buffer of internal f32 frames.
struct ExclusiveOutput {
    format: ExclusiveSampleFormat,
    bytes_per_frame: usize,
    buffer_frames: u32,
    scratch: Vec<f32>,
}

impl ExclusiveOutput {
    fn new(format: ExclusiveSampleFormat, channels: u16, buffer_frames: u32) -> Self {
        Self {
            format,
            bytes_per_frame: format.bytes_per_frame(channels),
            buffer_frames,
            scratch: vec![0.0; buffer_frames as usize * usize::from(channels)],
        }
    }
}

struct RenderWorker<S: FrameSource> {
    render: IAudioRenderClient,
    source: S,
    stats: Arc<SharedStats>,
    channels: usize,
    target_padding_frames: u32,
    exclusive: Option<ExclusiveOutput>,
}

impl<S: FrameSource> RenderWorker<S> {
    fn run(&mut self, opened: &OpenedStream) {
        if let Err(error) = self.prefill_with_silence() {
            self.stats.record_fatal(Flow::Render, hresult_bits(&error));
            return;
        }
        if let Err(error) = start_stream(&opened.client) {
            self.stats.record_fatal(Flow::Render, hresult_bits(&error));
            return;
        }

        while !self.stats.stop_requested() {
            match opened.event.wait(EVENT_WAIT_TIMEOUT_MS) {
                WaitOutcome::Signaled => {
                    if let Err(error) = self.service_buffer(&opened.client) {
                        self.stats.record_fatal(Flow::Render, hresult_bits(&error));
                    }
                }
                WaitOutcome::TimedOut => {}
                WaitOutcome::Failed => self.stats.record_fatal(Flow::Render, E_FAIL_CODE),
            }
        }
        let _ = stop_stream(&opened.client);
    }

    /// Starts the stream with the same amount of queued silence the loop then maintains, so the
    /// start-up padding matches the steady-state target.
    fn prefill_with_silence(&self) -> windows::core::Result<()> {
        if let Some(output) = &self.exclusive {
            // Exclusive devices are primed with a whole buffer of zero bytes (silence in every
            // supported format).
            let mut packet = RenderPacket::acquire(&self.render, output.buffer_frames)?;
            packet.bytes_mut(output.bytes_per_frame).fill(0);
            return Ok(());
        }
        let mut packet = RenderPacket::acquire(&self.render, self.target_padding_frames)?;
        packet.mark_silent();
        Ok(())
    }

    /// Exclusive event mode: the whole buffer is refilled on every event.
    fn service_exclusive(&mut self) -> windows::core::Result<()> {
        let Some(output) = self.exclusive.as_mut() else {
            return Ok(());
        };
        let mut packet = RenderPacket::acquire(&self.render, output.buffer_frames)?;
        // Frames queued ahead of this write cannot be observed in exclusive mode; report none.
        if !self.source.fill(&mut output.scratch, 0) {
            output.scratch.fill(0.0);
        }
        write_samples(
            output.format,
            &output.scratch,
            packet.bytes_mut(output.bytes_per_frame),
        );
        self.stats
            .record_render_queue(u64::from(output.buffer_frames));
        Ok(())
    }

    /// Tops the queue up to the target padding, never to the whole device buffer.
    fn service_buffer(&mut self, client: &IAudioClient) -> windows::core::Result<()> {
        if self.exclusive.is_some() {
            return self.service_exclusive();
        }
        let padding = current_padding_frames(client)?;
        let writable = writable_frames(self.target_padding_frames, padding);
        if writable == 0 {
            return Ok(());
        }

        let mut packet = RenderPacket::acquire(&self.render, writable)?;
        let produced_audio = self.source.fill(packet.samples_mut(self.channels), padding);
        if !produced_audio {
            packet.mark_silent();
        }
        self.stats
            .record_render_queue(u64::from(padding) + u64::from(writable));
        Ok(())
    }
}

/// Reads whole frames from the ring and accounts for underruns.
struct RingReader {
    consumer: Consumer<f32>,
    stats: Arc<SharedStats>,
    channels: usize,
    primed: bool,
}

impl RingReader {
    /// Drops the oldest `frames` frames from the ring.
    fn discard_frames(&mut self, frames: usize) {
        if frames == 0 {
            return;
        }
        if let Ok(chunk) = self.consumer.read_chunk(frames * self.channels) {
            chunk.commit_all();
        }
    }
}

impl FrameSource for RingReader {
    /// Fills `output` from the ring, padding with silence on underrun.
    /// Returns false while still priming (the caller then marks the packet silent).
    fn fill(&mut self, output: &mut [f32], _padding_frames: u32) -> bool {
        let requested_frames = output.len() / self.channels;
        let mut queued_frames = self.consumer.slots() / self.channels;

        if !self.primed {
            let capture_period_frames = self.stats.capture_period_frames() as usize;
            if !ring_is_primed(queued_frames, capture_period_frames, requested_frames) {
                return false;
            }
            let backlog =
                startup_backlog_frames(queued_frames, capture_period_frames, requested_frames);
            self.discard_frames(backlog);
            queued_frames -= backlog;
            self.stats.record_startup_discard(backlog as u64);
            self.primed = true;
            self.stats.mark_primed();
        }

        self.stats.record_fill(queued_frames as u64);
        let (popped, missing) = self.consumer.pop_partial_slice(output);
        let popped_frames = popped.len() / self.channels;
        missing.fill(0.0);
        let missing_frames = missing.len() / self.channels;

        self.stats.record_frames_rendered(popped_frames as u64);
        if missing_frames > 0 {
            self.stats.record_underrun(missing_frames as u64);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_scratch_holds_one_whole_device_buffer() {
        let output = ExclusiveOutput::new(ExclusiveSampleFormat::Pcm24Packed, 2, 480);
        assert_eq!(output.scratch.len(), 960);
        assert_eq!(output.bytes_per_frame, 6);
        assert_eq!(output.buffer_frames, 480);
    }
}
