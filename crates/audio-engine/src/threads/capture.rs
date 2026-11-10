//! Capture thread: reads the microphone, runs the processor and feeds the output rings.

use std::sync::Arc;
use std::thread::{self, JoinHandle};

use fs_dsp::processor::Processor;
use rtrb::Producer;
use windows::Win32::Media::Audio::IAudioCaptureClient;

use super::{
    E_FAIL_BITS, EVENT_WAIT_TIMEOUT_MS, ExitGuard, RealtimeThread, SetupMessage, SetupSender,
    enter_realtime_thread, spawn_error, wait_for_start_gate,
};
use crate::devices::DeviceInfo;
use crate::error::{EngineError, Result, hresult_bits};
use crate::pipeline::CapturePipeline;
use crate::shared::SharedState;
use crate::status::StreamRole;
use crate::streams::{OpenedCapture, open_capture};
use crate::sys::{CapturePacket, WaitOutcome, create_enumerator, next_packet_frames};

pub struct CaptureArgs {
    pub shared: Arc<SharedState>,
    pub endpoint: DeviceInfo,
    pub processor: Box<dyn Processor>,
    pub cable: Producer<f32>,
    pub monitor: Option<Producer<f32>>,
    pub setup: SetupSender,
}

pub fn spawn(args: CaptureArgs) -> Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("fs-capture".to_owned())
        .spawn(move || thread_main(args))
        .map_err(|error| spawn_error(StreamRole::Capture, &error))
}

fn thread_main(args: CaptureArgs) {
    let _exit = ExitGuard::new(Arc::clone(&args.shared), StreamRole::Capture);
    let setup = args.setup.clone();
    match CaptureWorker::prepare(args) {
        Ok(worker) => worker.run(),
        Err(error) => {
            let _ = setup.send(SetupMessage::Failed { error });
        }
    }
}

/// Field order matters: the stream is released before MMCSS and COM are torn down.
struct CaptureWorker {
    opened: OpenedCapture,
    pipeline: CapturePipeline,
    shared: Arc<SharedState>,
    channels: usize,
    _realtime: RealtimeThread,
}

impl CaptureWorker {
    /// Opens the stream and prepares the processor; nothing is started yet.
    fn prepare(args: CaptureArgs) -> Result<Self> {
        let realtime = enter_realtime_thread()?;
        let enumerator = create_enumerator()?;
        let opened = open_capture(&enumerator, &args.endpoint)?;
        args.shared
            .set_capture_period_frames(opened.info.period_frames);
        let pipeline = CapturePipeline::new(
            args.processor,
            opened.info.period_frames,
            Arc::clone(&args.shared),
            args.cable,
            args.monitor,
        );
        args.setup
            .send(SetupMessage::Opened(opened.info.clone()))
            .map_err(|_| EngineError::ThreadEnded {
                role: StreamRole::Capture,
            })?;
        Ok(Self {
            channels: usize::from(opened.info.channels),
            opened,
            pipeline,
            shared: args.shared,
            _realtime: realtime,
        })
    }

    fn run(mut self) {
        if !wait_for_start_gate(&self.shared) {
            return;
        }
        if let Err(error) = self.opened.client.start() {
            self.shared
                .record_fatal(StreamRole::Capture, hresult_bits(&error));
            return;
        }
        while !self.shared.stop_requested() {
            match self.opened.event.wait(EVENT_WAIT_TIMEOUT_MS) {
                WaitOutcome::Signaled => {
                    if let Err(error) = self.drain_packets() {
                        self.shared
                            .record_fatal(StreamRole::Capture, hresult_bits(&error));
                    }
                }
                WaitOutcome::TimedOut => {}
                WaitOutcome::Failed => self.shared.record_fatal(StreamRole::Capture, E_FAIL_BITS),
            }
        }
        let _ = self.opened.client.stop();
    }

    fn drain_packets(&mut self) -> windows::core::Result<()> {
        drain_capture_packets(
            &self.opened.service,
            &mut self.pipeline,
            &self.shared,
            self.channels,
        )
    }
}

/// Reads every pending packet and runs it through the pipeline.
fn drain_capture_packets(
    service: &IAudioCaptureClient,
    pipeline: &mut CapturePipeline,
    shared: &SharedState,
    channels: usize,
) -> windows::core::Result<()> {
    while next_packet_frames(service)? > 0 {
        let Some(packet) = CapturePacket::acquire(service)? else {
            break;
        };
        if packet.has_discontinuity() {
            shared.record_capture_discontinuity();
        }
        shared.record_captured_frames(packet.frames() as u64);
        let silent = packet.is_silent();
        let samples = if silent {
            &[][..]
        } else {
            packet.samples(channels)
        };
        pipeline.process_packet(samples, channels, packet.frames(), silent);
    }
    Ok(())
}
