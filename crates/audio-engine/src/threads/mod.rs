//! The real-time threads (capture, cable, monitor).
//!
//! Every real-time thread registers with MMCSS "Pro Audio", initialises COM (MTA), flushes
//! denormals, opens its stream, reports the result, waits at the start gate and then runs its
//! allocation-free, lock-free loop until its stop flag is set. Each thread belongs to one
//! session of the supervisor and hands back what the supervisor must keep for the next one (the
//! processor, a ring consumer) through its join handle.

pub mod cable;
pub mod capture;
pub mod monitor;

use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::drift::{priming_fill_frames, target_fill_frames};
use crate::error::{EngineError, Result};
use crate::format::ENGINE_SAMPLE_RATE;
use crate::shared::SharedState;
use crate::signals::StreamSignals;
use crate::status::{StreamInfo, StreamRole};
use crate::sys::{ComGuard, MmcssRegistration, flush_denormals};

/// Wake-up interval used to notice a stop request when no buffer event arrives.
pub const EVENT_WAIT_TIMEOUT_MS: u32 = 100;
/// Poll interval while waiting at the start gate (setup phase, not real time).
const START_GATE_POLL: Duration = Duration::from_millis(1);
/// Generic failure code recorded when a thread ends unexpectedly or a wait fails (E_FAIL).
pub const E_FAIL_BITS: u32 = 0x8000_4005;

/// What a thread reports to the supervisor (the monitor also reports each lazy stream open).
#[derive(Debug)]
pub enum SetupMessage {
    Opened(StreamInfo),
    Failed { error: EngineError },
}

pub type SetupSender = Sender<SetupMessage>;

/// A thread that could not set up, with what it must give back to the supervisor.
pub struct SetupFailure<T> {
    pub error: EngineError,
    pub returned: T,
}

/// Treats any thread exit that nobody asked for as a failure of that stream.
///
/// Runs on drop, so it also fires when the thread unwinds from a panic in a processor.
pub struct ExitGuard {
    signals: Arc<StreamSignals>,
    role: StreamRole,
}

impl ExitGuard {
    pub fn new(signals: Arc<StreamSignals>, role: StreamRole) -> Self {
        Self { signals, role }
    }
}

impl Drop for ExitGuard {
    fn drop(&mut self) {
        if !self.signals.stop_requested() {
            self.signals.record_fatal(self.role, E_FAIL_BITS);
        }
    }
}

/// Per-thread real-time setup. Fields drop in order: MMCSS is reverted before COM shuts down.
pub struct RealtimeThread {
    _mmcss: Option<MmcssRegistration>,
    _com: ComGuard,
}

/// Flushes denormals, initialises COM and registers with MMCSS on the current thread.
/// A failed MMCSS registration is not fatal (the thread just keeps its normal priority).
pub fn enter_realtime_thread() -> Result<RealtimeThread> {
    flush_denormals();
    let com = ComGuard::init_mta()?;
    let mmcss = MmcssRegistration::register_pro_audio().ok();
    Ok(RealtimeThread {
        _mmcss: mmcss,
        _com: com,
    })
}

/// Blocks (setup phase) until the supervisor opens the start gate; false if a stop came first.
pub fn wait_for_start_gate(signals: &StreamSignals) -> bool {
    loop {
        if signals.start_gate_open() {
            return true;
        }
        if signals.stop_requested() {
            return false;
        }
        std::thread::sleep(START_GATE_POLL);
    }
}

/// Target and priming ring fill for the capture period reported by the capture thread and the
/// number of frames the output requests per event.
pub fn fill_levels(shared: &SharedState, margin_ms: u32, request_frames: usize) -> (usize, usize) {
    let capture_period = shared.capture_period_frames() as usize;
    let target = target_fill_frames(capture_period, ENGINE_SAMPLE_RATE, margin_ms);
    (
        target,
        priming_fill_frames(target, capture_period, request_frames),
    )
}

/// Builds the spawn error for a thread that could not be created.
pub fn spawn_error(role: StreamRole, error: &std::io::Error) -> EngineError {
    EngineError::ThreadSpawn {
        role,
        reason: error.to_string(),
    }
}
