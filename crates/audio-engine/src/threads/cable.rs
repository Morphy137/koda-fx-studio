//! Cable thread: plays the processed voice and the post-chain mix into the virtual cable
//! (exclusive when possible).

use std::sync::Arc;
use std::thread::{self, JoinHandle};

use rtrb::Consumer;

use super::{
    E_FAIL_BITS, EVENT_WAIT_TIMEOUT_MS, ExitGuard, RealtimeThread, SetupFailure, SetupMessage,
    SetupSender, enter_realtime_thread, fill_levels, spawn_error, wait_for_start_gate,
};
use crate::devices::DeviceInfo;
use crate::drift::{CABLE_FILL_MARGIN_MS, DriftCompensator, DriftSettings};
use crate::error::{EngineError, Result, hresult_bits};
use crate::format::ENGINE_SAMPLE_RATE;
use crate::render::{RenderLoop, StereoSource};
use crate::shared::SharedState;
use crate::signals::StreamSignals;
use crate::status::StreamRole;
use crate::streams::{OpenedRender, open_cable};
use crate::sys::{WaitOutcome, create_enumerator};

/// Fill level used until the capture period is known (replaced at the start gate).
const PLACEHOLDER_FILL_FRAMES: usize = 1;

pub struct CableArgs {
    pub shared: Arc<SharedState>,
    pub signals: Arc<StreamSignals>,
    pub endpoint: DeviceInfo,
    pub ring: Consumer<[f32; 2]>,
    pub setup: SetupSender,
}

/// The cable thread. Joining it returns the ring, so the cable path can restart on its own
/// while the capture thread keeps producing.
pub struct CableThread {
    pub handle: JoinHandle<Consumer<[f32; 2]>>,
    pub signals: Arc<StreamSignals>,
}

pub fn spawn(args: CableArgs) -> Result<CableThread> {
    let signals = Arc::clone(&args.signals);
    let handle = thread::Builder::new()
        .name("fs-cable".to_owned())
        .spawn(move || thread_main(args))
        .map_err(|error| spawn_error(StreamRole::Cable, &error))?;
    Ok(CableThread { handle, signals })
}

fn thread_main(args: CableArgs) -> Consumer<[f32; 2]> {
    let _exit = ExitGuard::new(Arc::clone(&args.signals), StreamRole::Cable);
    let setup = args.setup.clone();
    match CableWorker::prepare(args) {
        Ok(worker) => worker.run(),
        Err(failure) => {
            let _ = setup.send(SetupMessage::Failed {
                error: failure.error,
            });
            failure.returned
        }
    }
}

/// Reads the cable ring through the drift compensator.
struct CableSource {
    compensator: DriftCompensator<[f32; 2]>,
    shared: Arc<SharedState>,
}

impl StereoSource for CableSource {
    fn fill(&mut self, out: &mut [[f32; 2]]) -> bool {
        let report = self.compensator.pull(out);
        self.shared
            .cable
            .record_pull(&report, self.compensator.is_primed());
        report.audible
    }
}

/// Field order matters: the stream is released before MMCSS and COM are torn down.
struct CableWorker {
    render: RenderLoop,
    source: CableSource,
    shared: Arc<SharedState>,
    signals: Arc<StreamSignals>,
    _realtime: RealtimeThread,
}

impl CableWorker {
    fn prepare(args: CableArgs) -> std::result::Result<Self, SetupFailure<Consumer<[f32; 2]>>> {
        let CableArgs {
            shared,
            signals,
            endpoint,
            ring,
            setup,
        } = args;
        let (realtime, opened) = match open_stream(&endpoint) {
            Ok(parts) => parts,
            Err(error) => {
                return Err(SetupFailure {
                    error,
                    returned: ring,
                });
            }
        };
        if let Some(hresult) = opened.fallback_hresult {
            shared.record_cable_fallback(hresult);
        }
        if setup
            .send(SetupMessage::Opened(opened.info.clone()))
            .is_err()
        {
            return Err(SetupFailure {
                error: EngineError::ThreadEnded {
                    role: StreamRole::Cable,
                },
                returned: ring,
            });
        }
        let settings = DriftSettings::new(
            ENGINE_SAMPLE_RATE,
            PLACEHOLDER_FILL_FRAMES,
            PLACEHOLDER_FILL_FRAMES,
        );
        Ok(Self {
            render: RenderLoop::new(opened),
            source: CableSource {
                compensator: DriftCompensator::new(ring, settings),
                shared: Arc::clone(&shared),
            },
            shared,
            signals,
            _realtime: realtime,
        })
    }

    /// Runs until stopped and returns the ring.
    fn run(mut self) -> Consumer<[f32; 2]> {
        if wait_for_start_gate(&self.signals) {
            self.stream_until_stopped();
        }
        self.source.compensator.into_consumer()
    }

    fn stream_until_stopped(&mut self) {
        // The capture period is known now that every stream has been opened.
        let (target, priming) = fill_levels(
            &self.shared,
            CABLE_FILL_MARGIN_MS,
            self.render.request_frames(),
        );
        self.source.compensator.set_fill_levels(target, priming);
        if let Err(error) = self.render.start() {
            self.signals
                .record_fatal(StreamRole::Cable, hresult_bits(&error));
            return;
        }
        while !self.signals.stop_requested() {
            match self.render.wait(EVENT_WAIT_TIMEOUT_MS) {
                WaitOutcome::Signaled => {
                    if let Err(error) = self.render.service(&mut self.source) {
                        self.signals
                            .record_fatal(StreamRole::Cable, hresult_bits(&error));
                    }
                }
                WaitOutcome::TimedOut => {}
                WaitOutcome::Failed => self.signals.record_fatal(StreamRole::Cable, E_FAIL_BITS),
            }
        }
        self.render.stop();
    }
}

/// Real-time registration plus the opened cable stream (exclusive when possible).
fn open_stream(endpoint: &DeviceInfo) -> Result<(RealtimeThread, OpenedRender)> {
    let realtime = enter_realtime_thread()?;
    let enumerator = create_enumerator()?;
    let opened = open_cable(&enumerator, endpoint)?;
    Ok((realtime, opened))
}
