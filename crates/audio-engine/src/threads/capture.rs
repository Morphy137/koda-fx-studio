//! Capture thread: reads the microphone, runs the processor, mixes the post-chain source and
//! feeds the stereo output rings.
//!
//! The processor reaches the thread through a hand-off channel after the thread started, so a
//! failed spawn never drops it, and it leaves through the join handle when the thread ends.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use fs_dsp::processor::Processor;
use rtrb::Producer;
use windows::Win32::Media::Audio::IAudioCaptureClient;

use super::{
    E_FAIL_BITS, EVENT_WAIT_TIMEOUT_MS, ExitGuard, RealtimeThread, SetupFailure, SetupMessage,
    SetupSender, enter_realtime_thread, spawn_error, wait_for_start_gate,
};
use crate::devices::DeviceInfo;
use crate::error::{EngineError, Result, hresult_bits};
use crate::pipeline::CapturePipeline;
use crate::shared::SharedState;
use crate::signals::StreamSignals;
use crate::status::StreamRole;
use crate::streams::{OpenedCapture, open_capture};
use crate::sys::{CapturePacket, WaitOutcome, create_enumerator, next_packet_frames};

pub struct CaptureArgs {
    pub shared: Arc<SharedState>,
    pub signals: Arc<StreamSignals>,
    pub endpoint: DeviceInfo,
    pub cable: Producer<[f32; 2]>,
    pub monitor: Option<Producer<[f32; 2]>>,
    pub setup: SetupSender,
}

/// The capture thread of one session. Joining it returns the processor (`None` when the thread
/// never received it).
pub struct CaptureThread {
    pub handle: JoinHandle<Option<Box<dyn Processor>>>,
    pub signals: Arc<StreamSignals>,
}

/// A spawn failure; the processor is still the caller's.
pub struct SpawnFailure {
    pub error: EngineError,
    pub processor: Box<dyn Processor>,
}

pub fn spawn(
    args: CaptureArgs,
    processor: Box<dyn Processor>,
) -> std::result::Result<CaptureThread, SpawnFailure> {
    let signals = Arc::clone(&args.signals);
    let (hand_off, receiver) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("fs-capture".to_owned())
        .spawn(move || thread_main(args, receiver));
    let handle = match spawned {
        Ok(handle) => handle,
        Err(error) => {
            return Err(SpawnFailure {
                error: spawn_error(StreamRole::Capture, &error),
                processor,
            });
        }
    };
    // A thread that already died cannot take the processor; it is handed back in the error.
    if let Err(mpsc::SendError(processor)) = hand_off.send(processor) {
        signals.request_stop();
        return Err(SpawnFailure {
            error: EngineError::ThreadEnded {
                role: StreamRole::Capture,
            },
            processor,
        });
    }
    Ok(CaptureThread { handle, signals })
}

fn thread_main(
    args: CaptureArgs,
    processor_receiver: Receiver<Box<dyn Processor>>,
) -> Option<Box<dyn Processor>> {
    let _exit = ExitGuard::new(Arc::clone(&args.signals), StreamRole::Capture);
    let processor = processor_receiver.recv().ok()?;
    let setup = args.setup.clone();
    match CaptureWorker::prepare(args, processor) {
        Ok(worker) => Some(worker.run()),
        Err(failure) => {
            let _ = setup.send(SetupMessage::Failed {
                error: failure.error,
            });
            Some(failure.returned)
        }
    }
}

/// Field order matters: the stream is released before MMCSS and COM are torn down.
struct CaptureWorker {
    opened: OpenedCapture,
    pipeline: CapturePipeline,
    shared: Arc<SharedState>,
    signals: Arc<StreamSignals>,
    channels: usize,
    _realtime: RealtimeThread,
}

impl CaptureWorker {
    /// Opens the stream and prepares the processor; nothing is started yet. On failure the
    /// processor is returned untouched.
    fn prepare(
        args: CaptureArgs,
        processor: Box<dyn Processor>,
    ) -> std::result::Result<Self, SetupFailure<Box<dyn Processor>>> {
        let CaptureArgs {
            shared,
            signals,
            endpoint,
            cable,
            monitor,
            setup,
        } = args;
        let (realtime, opened) = match open_stream(&endpoint) {
            Ok(parts) => parts,
            Err(error) => {
                return Err(SetupFailure {
                    error,
                    returned: processor,
                });
            }
        };
        shared.set_capture_period_frames(opened.info.period_frames);
        let reported = setup.send(SetupMessage::Opened(opened.info.clone()));
        if reported.is_err() {
            return Err(SetupFailure {
                error: EngineError::ThreadEnded {
                    role: StreamRole::Capture,
                },
                returned: processor,
            });
        }
        let pipeline = CapturePipeline::new(
            processor,
            opened.info.period_frames,
            Arc::clone(&shared),
            cable,
            monitor,
        )
        .with_mic_profile(endpoint.profile);
        Ok(Self {
            channels: usize::from(opened.info.channels),
            opened,
            pipeline,
            shared,
            signals,
            _realtime: realtime,
        })
    }

    /// Runs until stopped and returns the processor.
    fn run(mut self) -> Box<dyn Processor> {
        if wait_for_start_gate(&self.signals) {
            self.stream_until_stopped();
        }
        self.pipeline.into_processor()
    }

    fn stream_until_stopped(&mut self) {
        if let Err(error) = self.opened.client.start() {
            self.signals
                .record_fatal(StreamRole::Capture, hresult_bits(&error));
            return;
        }
        while !self.signals.stop_requested() {
            match self.opened.event.wait(EVENT_WAIT_TIMEOUT_MS) {
                WaitOutcome::Signaled => {
                    if let Err(error) = self.drain_packets() {
                        self.signals
                            .record_fatal(StreamRole::Capture, hresult_bits(&error));
                    }
                }
                WaitOutcome::TimedOut => {}
                WaitOutcome::Failed => self.signals.record_fatal(StreamRole::Capture, E_FAIL_BITS),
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

/// Real-time registration plus the opened capture stream.
fn open_stream(endpoint: &DeviceInfo) -> Result<(RealtimeThread, OpenedCapture)> {
    let realtime = enter_realtime_thread()?;
    let enumerator = create_enumerator()?;
    let opened = open_capture(&enumerator, endpoint)?;
    Ok((realtime, opened))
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
        shared.record_capture_burst(
            u32::try_from(packet.frames()).unwrap_or(u32::MAX),
            Instant::now(),
        );
    }
    Ok(())
}
