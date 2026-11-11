//! State shared between the control side, the supervisor and the real-time threads.
//!
//! Everything here is an atomic: the real-time threads never lock, allocate or wait on it. It
//! lives as long as the engine and is reused by every session, so counters and meters keep
//! accumulating across reconnections. Per-thread lifecycle flags are in `signals`.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use crate::config::{clamp_monitor_gain_db, db_to_linear};
use crate::drift::PullReport;
use crate::meter::AtomicMeter;
use crate::status::{EngineState, PathStatus};

/// Counters and gauges of one output path, written by that path's thread.
#[derive(Debug, Default)]
pub struct PathCounters {
    primed: AtomicBool,
    smoothed_fill_bits: AtomicU32,
    ratio_bits: AtomicU64,
    underruns: AtomicU64,
    underrun_frames: AtomicU64,
    overrun_frames: AtomicU64,
}

impl PathCounters {
    /// Publishes the outcome of one `DriftCompensator::pull`.
    pub fn record_pull(&self, report: &PullReport, primed_now: bool) {
        self.primed.store(primed_now, Ordering::Relaxed);
        if report.audible {
            self.smoothed_fill_bits
                .store(report.smoothed_fill_frames.to_bits(), Ordering::Relaxed);
            self.ratio_bits
                .store(report.ratio.to_bits(), Ordering::Relaxed);
        }
        if report.underrun_frames > 0 {
            self.underruns.fetch_add(1, Ordering::Relaxed);
            self.underrun_frames
                .fetch_add(report.underrun_frames as u64, Ordering::Relaxed);
        }
        if report.resync_discarded_frames > 0 {
            self.record_overrun(report.resync_discarded_frames as u64);
        }
    }

    /// Counts frames dropped because the ring was full or had to be resynchronised.
    pub fn record_overrun(&self, frames: u64) {
        self.overrun_frames.fetch_add(frames, Ordering::Relaxed);
    }

    /// Marks the path as not playing (stream closed).
    pub fn mark_idle(&self) {
        self.primed.store(false, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> PathStatus {
        PathStatus {
            primed: self.primed.load(Ordering::Relaxed),
            ring_fill_frames: f32::from_bits(self.smoothed_fill_bits.load(Ordering::Relaxed)),
            resample_ratio: f64::from_bits(self.ratio_bits.load(Ordering::Relaxed)),
            underruns: self.underruns.load(Ordering::Relaxed),
            underrun_frames: self.underrun_frames.load(Ordering::Relaxed),
            overrun_frames: self.overrun_frames.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug)]
pub struct SharedState {
    state: AtomicU8,
    reconnections: AtomicU64,
    cable_fallback_hresult: AtomicU32,

    monitor_enabled: AtomicBool,
    /// Written by the monitor thread: the capture thread feeds the monitor ring only while true.
    monitor_feed: AtomicBool,
    monitor_stream_open: AtomicBool,
    monitor_gain_db_bits: AtomicU32,
    monitor_gain_linear_bits: AtomicU32,

    hardware_muted: AtomicBool,
    capture_period_frames: AtomicU32,
    processor_latency_frames: AtomicU32,
    captured_frames: AtomicU64,
    capture_discontinuities: AtomicU64,

    pub input_meter: AtomicMeter,
    pub output_meter: AtomicMeter,
    pub cable: PathCounters,
    pub monitor: PathCounters,
}

impl SharedState {
    pub fn new(monitor_enabled: bool, monitor_gain_db: f32) -> Self {
        let state = Self {
            state: AtomicU8::new(EngineState::Starting.code()),
            reconnections: AtomicU64::new(0),
            cable_fallback_hresult: AtomicU32::new(0),
            monitor_enabled: AtomicBool::new(monitor_enabled),
            monitor_feed: AtomicBool::new(false),
            monitor_stream_open: AtomicBool::new(false),
            monitor_gain_db_bits: AtomicU32::new(0),
            monitor_gain_linear_bits: AtomicU32::new(0),
            hardware_muted: AtomicBool::new(false),
            capture_period_frames: AtomicU32::new(0),
            processor_latency_frames: AtomicU32::new(0),
            captured_frames: AtomicU64::new(0),
            capture_discontinuities: AtomicU64::new(0),
            input_meter: AtomicMeter::default(),
            output_meter: AtomicMeter::default(),
            cable: PathCounters::default(),
            monitor: PathCounters::default(),
        };
        state.set_monitor_gain_db(monitor_gain_db);
        state
    }

    // --- lifecycle ---------------------------------------------------------------------------

    pub fn engine_state(&self) -> EngineState {
        EngineState::from_code(self.state.load(Ordering::Relaxed))
    }

    /// Publishes the lifecycle state computed by the supervisor.
    pub fn set_state(&self, state: EngineState) {
        self.state.store(state.code(), Ordering::Relaxed);
    }

    pub fn set_reconnections(&self, count: u64) {
        self.reconnections.store(count, Ordering::Relaxed);
    }

    pub fn reconnections(&self) -> u64 {
        self.reconnections.load(Ordering::Relaxed)
    }

    /// Notes that the cable could not be opened exclusively; the watcher turns it into an event.
    pub fn record_cable_fallback(&self, hresult: u32) {
        // Zero means "not recorded", so a (never used) zero HRESULT is stored as E_FAIL.
        let stored = if hresult == 0 { 0x8000_4005 } else { hresult };
        self.cable_fallback_hresult.store(stored, Ordering::Release);
    }

    pub fn cable_fallback_hresult(&self) -> Option<u32> {
        match self.cable_fallback_hresult.load(Ordering::Acquire) {
            0 => None,
            hresult => Some(hresult),
        }
    }

    /// Forgets the recorded fallback; called before a new cable stream is opened.
    pub fn clear_cable_fallback(&self) {
        self.cable_fallback_hresult.store(0, Ordering::Release);
    }

    // --- monitor controls --------------------------------------------------------------------

    pub fn monitor_enabled(&self) -> bool {
        self.monitor_enabled.load(Ordering::Relaxed)
    }

    pub fn set_monitor_enabled(&self, enabled: bool) {
        self.monitor_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn monitor_feed(&self) -> bool {
        self.monitor_feed.load(Ordering::Relaxed)
    }

    pub fn set_monitor_feed(&self, feed: bool) {
        self.monitor_feed.store(feed, Ordering::Relaxed);
    }

    pub fn monitor_stream_open(&self) -> bool {
        self.monitor_stream_open.load(Ordering::Relaxed)
    }

    pub fn set_monitor_stream_open(&self, open: bool) {
        self.monitor_stream_open.store(open, Ordering::Relaxed);
    }

    pub fn set_monitor_gain_db(&self, gain_db: f32) {
        let clamped = clamp_monitor_gain_db(gain_db);
        self.monitor_gain_db_bits
            .store(clamped.to_bits(), Ordering::Relaxed);
        self.monitor_gain_linear_bits
            .store(db_to_linear(clamped).to_bits(), Ordering::Relaxed);
    }

    pub fn monitor_gain_db(&self) -> f32 {
        f32::from_bits(self.monitor_gain_db_bits.load(Ordering::Relaxed))
    }

    pub fn monitor_gain_linear(&self) -> f32 {
        f32::from_bits(self.monitor_gain_linear_bits.load(Ordering::Relaxed))
    }

    // --- capture facts -----------------------------------------------------------------------

    pub fn hardware_muted(&self) -> bool {
        self.hardware_muted.load(Ordering::Relaxed)
    }

    pub fn set_hardware_muted(&self, muted: bool) {
        self.hardware_muted.store(muted, Ordering::Relaxed);
    }

    pub fn capture_period_frames(&self) -> u32 {
        self.capture_period_frames.load(Ordering::Acquire)
    }

    pub fn set_capture_period_frames(&self, frames: u32) {
        self.capture_period_frames.store(frames, Ordering::Release);
    }

    pub fn processor_latency_frames(&self) -> u32 {
        self.processor_latency_frames.load(Ordering::Relaxed)
    }

    pub fn set_processor_latency_frames(&self, frames: u32) {
        self.processor_latency_frames
            .store(frames, Ordering::Relaxed);
    }

    pub fn record_captured_frames(&self, frames: u64) {
        self.captured_frames.fetch_add(frames, Ordering::Relaxed);
    }

    pub fn captured_frames(&self) -> u64 {
        self.captured_frames.load(Ordering::Relaxed)
    }

    pub fn record_capture_discontinuity(&self) {
        self.capture_discontinuities.fetch_add(1, Ordering::Relaxed);
    }

    pub fn capture_discontinuities(&self) -> u64 {
        self.capture_discontinuities.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audible_report() -> PullReport {
        PullReport {
            audible: true,
            just_primed: false,
            startup_discarded_frames: 0,
            resync_discarded_frames: 0,
            underrun_frames: 0,
            smoothed_fill_frames: 576.0,
            ratio: 1.0002,
        }
    }

    #[test]
    fn the_state_is_published_by_the_supervisor() {
        let shared = SharedState::new(false, 0.0);
        assert_eq!(shared.engine_state(), EngineState::Starting);
        shared.set_state(EngineState::Reconnecting);
        assert_eq!(shared.engine_state(), EngineState::Reconnecting);
        shared.set_reconnections(3);
        assert_eq!(shared.reconnections(), 3);
    }

    #[test]
    fn path_snapshot_reflects_pulls() {
        let counters = PathCounters::default();
        counters.record_pull(&audible_report(), true);
        let mut starved = audible_report();
        starved.underrun_frames = 12;
        starved.resync_discarded_frames = 30;
        counters.record_pull(&starved, false);
        counters.record_overrun(5);
        let snapshot = counters.snapshot();
        assert!(!snapshot.primed);
        assert_eq!(snapshot.ring_fill_frames, 576.0);
        assert!((snapshot.resample_ratio - 1.0002).abs() < 1e-12);
        assert_eq!(snapshot.underruns, 1);
        assert_eq!(snapshot.underrun_frames, 12);
        assert_eq!(snapshot.overrun_frames, 35);
    }

    #[test]
    fn priming_pulls_do_not_overwrite_the_gauges() {
        let counters = PathCounters::default();
        counters.record_pull(&audible_report(), true);
        let mut priming = audible_report();
        priming.audible = false;
        priming.smoothed_fill_frames = 0.0;
        counters.record_pull(&priming, false);
        assert_eq!(counters.snapshot().ring_fill_frames, 576.0);
    }

    #[test]
    fn monitor_gain_is_clamped_and_mirrored_in_linear() {
        let shared = SharedState::new(true, 100.0);
        assert_eq!(shared.monitor_gain_db(), crate::config::MAX_MONITOR_GAIN_DB);
        shared.set_monitor_gain_db(-6.0);
        assert!((shared.monitor_gain_linear() - 0.501_187).abs() < 1e-4);
        shared.set_monitor_gain_db(f32::NAN);
        assert_eq!(shared.monitor_gain_db(), crate::config::MIN_MONITOR_GAIN_DB);
    }

    #[test]
    fn cable_fallback_is_recorded_once_set() {
        let shared = SharedState::new(false, 0.0);
        assert_eq!(shared.cable_fallback_hresult(), None);
        shared.record_cable_fallback(0x8889_000A);
        assert_eq!(shared.cable_fallback_hresult(), Some(0x8889_000A));
        shared.clear_cable_fallback();
        assert_eq!(shared.cable_fallback_hresult(), None);
    }
}
