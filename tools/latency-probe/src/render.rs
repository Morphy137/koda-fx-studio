//! Render thread: WASAPI shared-mode event-driven playback fed from the SPSC ring buffer.
//!
//! Real-time rules for everything reachable from `RenderWorker::run`: no allocation, no locks,
//! no printing, no panics. Statistics are published through relaxed atomics only.
//!
//! The render thread is also the sampling point for the ring fill level: once per wake-up it
//! records how many frames are queued before it reads. Until the ring holds at least one render
//! request ("priming"), silence is played and neither fill nor underruns are recorded, so the
//! start-up transient does not pollute the figures.

use std::io;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use rtrb::Consumer;
use windows::Win32::Media::Audio::IAudioRenderClient;

use crate::flow::Flow;
use crate::stats::SharedStats;
use crate::stream::{
    E_FAIL_CODE, OpenedStream, ReportSender, StreamPlan, hresult_bits, prepare_thread,
};
use crate::wasapi::{
    RenderPacket, WaitOutcome, current_padding_frames, render_service, start_stream, stop_stream,
};

/// Wake-up interval used to notice a stop request when no buffer event arrives.
const EVENT_WAIT_TIMEOUT_MS: u32 = 100;

pub fn spawn(
    plan: StreamPlan,
    consumer: Consumer<f32>,
    stats: Arc<SharedStats>,
    reports: ReportSender,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("render".to_owned())
        .spawn(move || thread_main(plan, consumer, stats, reports))
}

fn thread_main(
    plan: StreamPlan,
    consumer: Consumer<f32>,
    stats: Arc<SharedStats>,
    reports: ReportSender,
) {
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
    let mut worker = RenderWorker {
        render,
        reader: RingReader {
            consumer,
            stats,
            channels: usize::from(plan.format.channels),
            primed: false,
        },
        buffer_frames: context.opened.report.buffer_frames,
    };

    if reports.send(Ok(context.opened.report.clone())).is_err() {
        return;
    }
    worker.run(&context.opened);
}

struct RenderWorker {
    render: IAudioRenderClient,
    reader: RingReader,
    buffer_frames: u32,
}

impl RenderWorker {
    fn run(&mut self, opened: &OpenedStream) {
        if let Err(error) = self.prefill_with_silence() {
            self.reader
                .stats
                .record_fatal(Flow::Render, hresult_bits(&error));
            return;
        }
        if let Err(error) = start_stream(&opened.client) {
            self.reader
                .stats
                .record_fatal(Flow::Render, hresult_bits(&error));
            return;
        }

        while !self.reader.stats.stop_requested() {
            match opened.event.wait(EVENT_WAIT_TIMEOUT_MS) {
                WaitOutcome::Signaled => {
                    if let Err(error) = self.service_buffer(&opened.client) {
                        self.reader
                            .stats
                            .record_fatal(Flow::Render, hresult_bits(&error));
                    }
                }
                WaitOutcome::TimedOut => {}
                WaitOutcome::Failed => self.reader.stats.record_fatal(Flow::Render, E_FAIL_CODE),
            }
        }
        let _ = stop_stream(&opened.client);
    }

    /// Event-driven render streams must start with a full buffer; silence adds no latency
    /// because it is the engine's own first period.
    fn prefill_with_silence(&self) -> windows::core::Result<()> {
        let mut packet = RenderPacket::acquire(&self.render, self.buffer_frames)?;
        packet.mark_silent();
        Ok(())
    }

    fn service_buffer(
        &mut self,
        client: &windows::Win32::Media::Audio::IAudioClient,
    ) -> windows::core::Result<()> {
        let padding = current_padding_frames(client)?;
        let writable = self.buffer_frames.saturating_sub(padding);
        if writable == 0 {
            return Ok(());
        }

        let channels = self.reader.channels;
        let mut packet = RenderPacket::acquire(&self.render, writable)?;
        let produced_audio = self.reader.fill(packet.samples_mut(channels));
        if !produced_audio {
            packet.mark_silent();
        }
        self.reader
            .stats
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
    /// Fills `output` from the ring, padding with silence on underrun.
    /// Returns false while still priming (the caller then marks the packet silent).
    fn fill(&mut self, output: &mut [f32]) -> bool {
        let requested_frames = output.len() / self.channels;
        let queued_frames = self.consumer.slots() / self.channels;

        if !self.primed {
            if queued_frames < requested_frames {
                return false;
            }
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
