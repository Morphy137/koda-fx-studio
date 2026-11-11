//! Lifecycle flags of one real-time stream thread, shared with the supervisor.
//!
//! Every stream thread (capture, cable, monitor) owns one [`StreamSignals`]: the supervisor asks
//! it to stop and opens its start gate, the thread reports its first failure through it. All of
//! it is atomics, so the real-time loops never lock, allocate or wait on it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::status::StreamRole;

const FATAL_NONE: u64 = 0;
const FATAL_ROLE_SHIFT: u32 = 32;
const FATAL_HRESULT_MASK: u64 = 0xFFFF_FFFF;

/// The failure that ended a stream: which stream and the HRESULT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FatalRecord {
    pub role: StreamRole,
    pub hresult: u32,
}

#[derive(Debug, Default)]
pub struct StreamSignals {
    stop: AtomicBool,
    go: AtomicBool,
    fatal: AtomicU64,
}

impl StreamSignals {
    /// Releases the thread waiting at the start gate.
    pub fn open_start_gate(&self) {
        self.go.store(true, Ordering::Release);
    }

    pub fn start_gate_open(&self) -> bool {
        self.go.load(Ordering::Acquire)
    }

    /// Asks the thread to leave its loop and release its stream.
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Records the first failure and stops the thread. Later failures are ignored (they are
    /// usually consequences of the first).
    pub fn record_fatal(&self, role: StreamRole, hresult: u32) {
        let packed = (u64::from(role.code()) << FATAL_ROLE_SHIFT) | u64::from(hresult);
        let _ =
            self.fatal
                .compare_exchange(FATAL_NONE, packed, Ordering::AcqRel, Ordering::Acquire);
        self.stop.store(true, Ordering::Release);
    }

    pub fn fatal_record(&self) -> Option<FatalRecord> {
        let packed = self.fatal.load(Ordering::Acquire);
        if packed == FATAL_NONE {
            return None;
        }
        let role = StreamRole::from_code((packed >> FATAL_ROLE_SHIFT) as u8)?;
        Some(FatalRecord {
            role,
            hresult: (packed & FATAL_HRESULT_MASK) as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_fatal_error_wins_and_stops_the_thread() {
        let signals = StreamSignals::default();
        signals.record_fatal(StreamRole::Cable, 0x8889_0004);
        signals.record_fatal(StreamRole::Capture, 0x8000_4005);
        let record = signals.fatal_record().unwrap();
        assert_eq!(record.role, StreamRole::Cable);
        assert_eq!(record.hresult, 0x8889_0004);
        assert!(signals.stop_requested());
    }

    #[test]
    fn a_requested_stop_is_not_a_failure() {
        let signals = StreamSignals::default();
        signals.request_stop();
        assert!(signals.stop_requested());
        assert!(signals.fatal_record().is_none());
    }

    #[test]
    fn the_start_gate_opens_once() {
        let signals = StreamSignals::default();
        assert!(!signals.start_gate_open());
        signals.open_start_gate();
        assert!(signals.start_gate_open());
    }

    #[test]
    fn signals_of_different_threads_are_independent() {
        let capture = StreamSignals::default();
        let monitor = StreamSignals::default();
        monitor.record_fatal(StreamRole::Monitor, 1);
        assert!(monitor.stop_requested());
        assert!(!capture.stop_requested());
        assert!(capture.fatal_record().is_none());
    }
}
