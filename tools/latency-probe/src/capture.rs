//! Capture thread: WASAPI shared-mode event-driven capture, delivered packet by packet to a
//! [`PacketSink`] (the SPSC ring forwarder for `run`, analysers for the other commands).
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

/// Consumer of captured packets; runs on the real-time capture thread, so implementations must
/// not allocate, lock, print or panic.
pub trait PacketSink {
    fn on_packet(&mut self, packet: &CapturePacket<'_>);
}

/// Captures into the SPSC ring consumed by the render thread (the `run` command).
pub fn spawn(
    plan: StreamPlan,
    ring_channels: u16,
    producer: Producer<f32>,
    stats: Arc<SharedStats>,
    reports: ReportSender,
) -> io::Result<JoinHandle<()>> {
    let input_channels = plan.format.channels;
    let shared_stats = Arc::clone(&stats);
    spawn_sink(plan, stats, reports, move |opened| {
        shared_stats.set_capture_period_frames(opened.report.period_frames);
        Forwarder::new(
            opened,
            input_channels,
            ring_channels,
            producer,
            Arc::clone(&shared_stats),
        )
    })
}

/// Captures into any [`PacketSink`]. The sink is built on the capture thread, after the stream
/// has been opened, so it may size its buffers from the negotiated stream report.
pub fn spawn_sink<S, B>(
    plan: StreamPlan,
    stats: Arc<SharedStats>,
    reports: ReportSender,
    build_sink: B,
) -> io::Result<JoinHandle<()>>
where
    S: PacketSink,
    B: FnOnce(&OpenedStream) -> S + Send + 'static,
{
    thread::Builder::new()
        .name("capture".to_owned())
        .spawn(move || thread_main(plan, stats, reports, build_sink))
}

fn thread_main<S, B>(
    plan: StreamPlan,
    stats: Arc<SharedStats>,
    reports: ReportSender,
    build_sink: B,
) where
    S: PacketSink,
    B: FnOnce(&OpenedStream) -> S,
{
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
    let sink = build_sink(&context.opened);
    let mut worker = CaptureWorker {
        capture,
        sink,
        stats,
    };

    if reports.send(Ok(context.opened.report.clone())).is_err() {
        return;
    }
    worker.run(&context.opened);
}

struct CaptureWorker<S: PacketSink> {
    capture: IAudioCaptureClient,
    sink: S,
    stats: Arc<SharedStats>,
}

impl<S: PacketSink> CaptureWorker<S> {
    fn run(&mut self, opened: &OpenedStream) {
        if let Err(error) = start_stream(&opened.client) {
            self.stats.record_fatal(Flow::Capture, hresult_bits(&error));
            return;
        }

        while !self.stats.stop_requested() {
            match opened.event.wait(EVENT_WAIT_TIMEOUT_MS) {
                WaitOutcome::Signaled => {
                    if let Err(error) = self.drain_packets() {
                        self.stats.record_fatal(Flow::Capture, hresult_bits(&error));
                    }
                }
                WaitOutcome::TimedOut => {}
                WaitOutcome::Failed => self.stats.record_fatal(Flow::Capture, E_FAIL_CODE),
            }
        }
        let _ = stop_stream(&opened.client);
    }

    fn drain_packets(&mut self) -> windows::core::Result<()> {
        while next_packet_frames(&self.capture)? > 0 {
            let Some(packet) = CapturePacket::acquire(&self.capture)? else {
                break;
            };
            self.sink.on_packet(&packet);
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

impl PacketSink for Forwarder {
    fn on_packet(&mut self, packet: &CapturePacket<'_>) {
        self.forward(packet);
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
