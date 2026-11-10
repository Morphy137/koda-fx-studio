//! Cable thread: plays the processed voice into the virtual cable (exclusive when possible).

use std::sync::Arc;
use std::thread::{self, JoinHandle};

use rtrb::Consumer;

use super::{
    E_FAIL_BITS, EVENT_WAIT_TIMEOUT_MS, ExitGuard, RealtimeThread, SetupMessage, SetupSender,
    enter_realtime_thread, fill_levels, spawn_error, wait_for_start_gate,
};
use crate::devices::DeviceInfo;
use crate::drift::{CABLE_FILL_MARGIN_MS, DriftCompensator, DriftSettings};
use crate::error::{EngineError, Result, hresult_bits};
use crate::format::ENGINE_SAMPLE_RATE;
use crate::render::{MonoSource, RenderLoop};
use crate::shared::SharedState;
use crate::status::StreamRole;
use crate::streams::open_cable;
use crate::sys::{WaitOutcome, create_enumerator};

/// Fill level used until the capture period is known (replaced at the start gate).
const PLACEHOLDER_FILL_FRAMES: usize = 1;

pub struct CableArgs {
    pub shared: Arc<SharedState>,
    pub endpoint: DeviceInfo,
    pub ring: Consumer<f32>,
    pub setup: SetupSender,
}

pub fn spawn(args: CableArgs) -> Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("fs-cable".to_owned())
        .spawn(move || thread_main(args))
        .map_err(|error| spawn_error(StreamRole::Cable, &error))
}

fn thread_main(args: CableArgs) {
    let _exit = ExitGuard::new(Arc::clone(&args.shared), StreamRole::Cable);
    let setup = args.setup.clone();
    match CableWorker::prepare(args) {
        Ok(worker) => worker.run(),
        Err(error) => {
            let _ = setup.send(SetupMessage::Failed { error });
        }
    }
}

/// Reads the cable ring through the drift compensator.
struct CableSource {
    compensator: DriftCompensator,
    shared: Arc<SharedState>,
}

impl MonoSource for CableSource {
    fn fill(&mut self, out: &mut [f32]) -> bool {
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
    _realtime: RealtimeThread,
}

impl CableWorker {
    fn prepare(args: CableArgs) -> Result<Self> {
        let realtime = enter_realtime_thread()?;
        let enumerator = create_enumerator()?;
        let opened = open_cable(&enumerator, &args.endpoint)?;
        if let Some(hresult) = opened.fallback_hresult {
            args.shared.record_cable_fallback(hresult);
        }
        args.setup
            .send(SetupMessage::Opened(opened.info.clone()))
            .map_err(|_| EngineError::ThreadEnded {
                role: StreamRole::Cable,
            })?;
        let settings = DriftSettings::new(
            ENGINE_SAMPLE_RATE,
            PLACEHOLDER_FILL_FRAMES,
            PLACEHOLDER_FILL_FRAMES,
        );
        Ok(Self {
            render: RenderLoop::new(opened),
            source: CableSource {
                compensator: DriftCompensator::new(args.ring, settings),
                shared: Arc::clone(&args.shared),
            },
            shared: args.shared,
            _realtime: realtime,
        })
    }

    fn run(mut self) {
        if !wait_for_start_gate(&self.shared) {
            return;
        }
        // The capture period is known now that every stream has been opened.
        let (target, priming) = fill_levels(
            &self.shared,
            CABLE_FILL_MARGIN_MS,
            self.render.request_frames(),
        );
        self.source.compensator.set_fill_levels(target, priming);
        if let Err(error) = self.render.start() {
            self.shared
                .record_fatal(StreamRole::Cable, hresult_bits(&error));
            return;
        }
        while !self.shared.stop_requested() {
            match self.render.wait(EVENT_WAIT_TIMEOUT_MS) {
                WaitOutcome::Signaled => {
                    if let Err(error) = self.render.service(&mut self.source) {
                        self.shared
                            .record_fatal(StreamRole::Cable, hresult_bits(&error));
                    }
                }
                WaitOutcome::TimedOut => {}
                WaitOutcome::Failed => self.shared.record_fatal(StreamRole::Cable, E_FAIL_BITS),
            }
        }
        self.render.stop();
    }
}
