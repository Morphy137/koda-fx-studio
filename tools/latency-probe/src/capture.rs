//! Capture thread: WASAPI shared-mode event-driven capture into the SPSC ring buffer.
//!
//! Real-time rules for everything reachable from `CaptureWorker::run`: no allocation, no locks,
//! no printing, no panics. All buffers are preallocated before the stream starts and statistics
//! are published through relaxed atomics only.

use std::io;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use rtrb::Producer;
use windows::Win32::Media::Audio::IAudioCaptureClient;

use crate::channels::convert_channels;
use crate::flow::Flow;
use crate::stats::SharedStats;
use crate::stream::{
    E_FAIL_CODE, OpenedStream, ReportSender, StreamPlan, hresult_bits, prepare_thread,
};
use crate::wasapi::{
    CapturePacket, WaitOutcome, capture_service, next_packet_frames, start_stream, stop_stream,
};

/// Wake-up interval used to notice a stop request when no buffer event arrives.
const EVENT_WAIT_TIMEOUT_MS: u32 = 100;

pub fn spawn(
    plan: StreamPlan,
    ring_channels: u16,
    producer: Producer<f32>,
    stats: Arc<SharedStats>,
    reports: ReportSender,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("capture".to_owned())
        .spawn(move || thread_main(plan, ring_channels, producer, stats, reports))
}

fn thread_main(
    plan: StreamPlan,
    ring_channels: u16,
    producer: Producer<f32>,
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
    let capture = match capture_service(&context.opened.client) {
        Ok(capture) => capture,
        Err(error) => {
            let _ = reports.send(Err(error));
            return;
        }
    };
    let forwarder = Forwarder::new(
        &context.opened,
        plan.format.channels,
        ring_channels,
        producer,
        stats,
    );
    let mut worker = CaptureWorker { capture, forwarder };

    if reports.send(Ok(context.opened.report.clone())).is_err() {
        return;
    }
    worker.run(&context.opened);
}

struct CaptureWorker {
    capture: IAudioCaptureClient,
    forwarder: Forwarder,
}

impl CaptureWorker {
    fn run(&mut self, opened: &OpenedStream) {
        if let Err(error) = start_stream(&opened.client) {
            self.forwarder
                .stats
                .record_fatal(Flow::Capture, hresult_bits(&error));
            return;
        }

        while !self.forwarder.stats.stop_requested() {
            match opened.event.wait(EVENT_WAIT_TIMEOUT_MS) {
                WaitOutcome::Signaled => {
                    if let Err(error) = self.drain_packets() {
                        self.forwarder
                            .stats
                            .record_fatal(Flow::Capture, hresult_bits(&error));
                    }
                }
                WaitOutcome::TimedOut => {}
                WaitOutcome::Failed => self
                    .forwarder
                    .stats
                    .record_fatal(Flow::Capture, E_FAIL_CODE),
            }
        }
        let _ = stop_stream(&opened.client);
    }

    fn drain_packets(&mut self) -> windows::core::Result<()> {
        while next_packet_frames(&self.capture)? > 0 {
            let Some(packet) = CapturePacket::acquire(&self.capture)? else {
                break;
            };
            self.forwarder.forward(&packet);
        }
        Ok(())
    }
}

/// Converts packets to the ring channel layout and pushes them, counting overruns.
struct Forwarder {
    input_channels: usize,
    output_channels: usize,
    scratch: Vec<f32>,
    scratch_frames: usize,
    producer: Producer<f32>,
    stats: Arc<SharedStats>,
}

impl Forwarder {
    /// Preallocates a scratch buffer able to hold a whole WASAPI buffer in the ring layout.
    fn new(
        opened: &OpenedStream,
        input_channels: u16,
        output_channels: u16,
        producer: Producer<f32>,
        stats: Arc<SharedStats>,
    ) -> Self {
        let scratch_frames = opened.report.buffer_frames.max(1) as usize;
        let output_channels = usize::from(output_channels);
        Self {
            input_channels: usize::from(input_channels),
            output_channels,
            scratch: vec![0.0; scratch_frames * output_channels],
            scratch_frames,
            producer,
            stats,
        }
    }

    fn forward(&mut self, packet: &CapturePacket<'_>) {
        if packet.has_discontinuity() {
            self.stats.record_capture_discontinuity();
        }
        let frames = packet.frames();
        self.stats.record_frames_captured(frames as u64);

        let silent = packet.is_silent();
        let input: &[f32] = if silent {
            &[]
        } else {
            packet.samples(self.input_channels)
        };

        let mut done = 0;
        while done < frames {
            let chunk_frames = (frames - done).min(self.scratch_frames);
            let output = &mut self.scratch[..chunk_frames * self.output_channels];
            if silent {
                output.fill(0.0);
            } else {
                let chunk_input =
                    &input[done * self.input_channels..(done + chunk_frames) * self.input_channels];
                convert_channels(
                    chunk_input,
                    self.input_channels,
                    output,
                    self.output_channels,
                );
            }
            push_frames(
                &mut self.producer,
                &self.stats,
                &self.scratch[..chunk_frames * self.output_channels],
                self.output_channels,
            );
            done += chunk_frames;
        }
    }
}

/// Pushes whole frames; whatever does not fit is dropped and counted as an overrun.
fn push_frames(
    producer: &mut Producer<f32>,
    stats: &SharedStats,
    samples: &[f32],
    channels: usize,
) {
    let (_, dropped) = producer.push_partial_slice(samples);
    if !dropped.is_empty() {
        stats.record_overrun((dropped.len() / channels) as u64);
    }
}
