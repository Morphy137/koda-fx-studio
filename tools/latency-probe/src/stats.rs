//! Lock-free statistics shared between the audio threads and the main thread.
//!
//! The audio threads only perform relaxed atomic updates; the main thread takes snapshots
//! and does all the arithmetic and printing.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::flow::Flow;
use crate::units::frames_to_ms;

const NO_ERROR: u32 = 0;
const NO_MINIMUM: u64 = u64::MAX;
const UNKNOWN_PERIOD: u32 = 0;

#[derive(Debug)]
pub struct SharedStats {
    stop: AtomicBool,
    primed: AtomicBool,
    startup_discarded_frames: AtomicU64,
    fill_sum: AtomicU64,
    fill_count: AtomicU64,
    fill_min: AtomicU64,
    fill_max: AtomicU64,
    fill_last: AtomicU64,
    queued_sum: AtomicU64,
    queued_count: AtomicU64,
    underrun_events: AtomicU64,
    underrun_frames: AtomicU64,
    overrun_events: AtomicU64,
    overrun_frames: AtomicU64,
    capture_discontinuities: AtomicU64,
    frames_captured: AtomicU64,
    frames_rendered: AtomicU64,
    capture_error: AtomicU32,
    render_error: AtomicU32,
    capture_period_frames: AtomicU32,
}

impl Default for SharedStats {
    fn default() -> Self {
        Self {
            stop: AtomicBool::new(false),
            primed: AtomicBool::new(false),
            startup_discarded_frames: AtomicU64::new(0),
            fill_sum: AtomicU64::new(0),
            fill_count: AtomicU64::new(0),
            fill_min: AtomicU64::new(NO_MINIMUM),
            fill_max: AtomicU64::new(0),
            fill_last: AtomicU64::new(0),
            queued_sum: AtomicU64::new(0),
            queued_count: AtomicU64::new(0),
            underrun_events: AtomicU64::new(0),
            underrun_frames: AtomicU64::new(0),
            overrun_events: AtomicU64::new(0),
            overrun_frames: AtomicU64::new(0),
            capture_discontinuities: AtomicU64::new(0),
            frames_captured: AtomicU64::new(0),
            frames_rendered: AtomicU64::new(0),
            capture_error: AtomicU32::new(NO_ERROR),
            render_error: AtomicU32::new(NO_ERROR),
            capture_period_frames: AtomicU32::new(UNKNOWN_PERIOD),
        }
    }
}

impl SharedStats {
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Published by the capture thread once its stream is open; the render thread needs it to
    /// decide when the ring holds enough audio to start playback.
    pub fn set_capture_period_frames(&self, frames: u32) {
        self.capture_period_frames.store(frames, Ordering::Relaxed);
    }

    /// Zero until the capture stream has reported its period.
    pub fn capture_period_frames(&self) -> u32 {
        self.capture_period_frames.load(Ordering::Relaxed)
    }

    /// Frames of start-up backlog dropped from the ring when playback started.
    pub fn record_startup_discard(&self, frames: u64) {
        self.startup_discarded_frames
            .store(frames, Ordering::Relaxed);
    }

    pub fn mark_primed(&self) {
        self.primed.store(true, Ordering::Relaxed);
    }

    /// Records the ring fill level (frames) seen by the render thread before reading.
    pub fn record_fill(&self, frames: u64) {
        self.fill_sum.fetch_add(frames, Ordering::Relaxed);
        self.fill_count.fetch_add(1, Ordering::Relaxed);
        self.fill_min.fetch_min(frames, Ordering::Relaxed);
        self.fill_max.fetch_max(frames, Ordering::Relaxed);
        self.fill_last.store(frames, Ordering::Relaxed);
    }

    /// Records the frames queued in the render buffer right after a write.
    pub fn record_render_queue(&self, frames: u64) {
        self.queued_sum.fetch_add(frames, Ordering::Relaxed);
        self.queued_count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_underrun(&self, missing_frames: u64) {
        self.underrun_events.fetch_add(1, Ordering::Relaxed);
        self.underrun_frames
            .fetch_add(missing_frames, Ordering::Relaxed);
    }

    pub fn record_overrun(&self, dropped_frames: u64) {
        self.overrun_events.fetch_add(1, Ordering::Relaxed);
        self.overrun_frames
            .fetch_add(dropped_frames, Ordering::Relaxed);
    }

    pub fn record_capture_discontinuity(&self) {
        self.capture_discontinuities.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_frames_captured(&self, frames: u64) {
        self.frames_captured.fetch_add(frames, Ordering::Relaxed);
    }

    pub fn record_frames_rendered(&self, frames: u64) {
        self.frames_rendered.fetch_add(frames, Ordering::Relaxed);
    }

    /// Stores the first fatal HRESULT of a stream and asks every thread to stop.
    pub fn record_fatal(&self, flow: Flow, hresult: u32) {
        let slot = match flow {
            Flow::Capture => &self.capture_error,
            Flow::Render => &self.render_error,
        };
        let _ = slot.compare_exchange(NO_ERROR, hresult, Ordering::Relaxed, Ordering::Relaxed);
        self.request_stop();
    }

    pub fn fatal_error(&self, flow: Flow) -> Option<u32> {
        let slot = match flow {
            Flow::Capture => &self.capture_error,
            Flow::Render => &self.render_error,
        };
        match slot.load(Ordering::Relaxed) {
            NO_ERROR => None,
            code => Some(code),
        }
    }

    pub fn snapshot(&self) -> StatsSnapshot {
        StatsSnapshot {
            primed: self.primed.load(Ordering::Relaxed),
            startup_discarded_frames: self.startup_discarded_frames.load(Ordering::Relaxed),
            fill_sum: self.fill_sum.load(Ordering::Relaxed),
            fill_count: self.fill_count.load(Ordering::Relaxed),
            fill_min: self.fill_min.load(Ordering::Relaxed),
            fill_max: self.fill_max.load(Ordering::Relaxed),
            fill_last: self.fill_last.load(Ordering::Relaxed),
            queued_sum: self.queued_sum.load(Ordering::Relaxed),
            queued_count: self.queued_count.load(Ordering::Relaxed),
            underrun_events: self.underrun_events.load(Ordering::Relaxed),
            underrun_frames: self.underrun_frames.load(Ordering::Relaxed),
            overrun_events: self.overrun_events.load(Ordering::Relaxed),
            overrun_frames: self.overrun_frames.load(Ordering::Relaxed),
            capture_discontinuities: self.capture_discontinuities.load(Ordering::Relaxed),
            frames_captured: self.frames_captured.load(Ordering::Relaxed),
            frames_rendered: self.frames_rendered.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub primed: bool,
    pub startup_discarded_frames: u64,
    pub fill_sum: u64,
    pub fill_count: u64,
    pub fill_min: u64,
    pub fill_max: u64,
    pub fill_last: u64,
    pub queued_sum: u64,
    pub queued_count: u64,
    pub underrun_events: u64,
    pub underrun_frames: u64,
    pub overrun_events: u64,
    pub overrun_frames: u64,
    pub capture_discontinuities: u64,
    pub frames_captured: u64,
    pub frames_rendered: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillSummary {
    pub min_frames: u64,
    pub average_frames: f64,
    pub max_frames: u64,
    pub samples: u64,
}

impl StatsSnapshot {
    /// None until the render thread has sampled the ring at least once.
    pub fn fill_summary(&self) -> Option<FillSummary> {
        if self.fill_count == 0 {
            return None;
        }
        Some(FillSummary {
            min_frames: self.fill_min,
            average_frames: self.fill_sum as f64 / self.fill_count as f64,
            max_frames: self.fill_max,
            samples: self.fill_count,
        })
    }

    pub fn average_render_queue_frames(&self) -> Option<f64> {
        mean(self.queued_sum, self.queued_count)
    }

    /// Average ring fill over the interval between `previous` and `self`.
    pub fn interval_average_fill(&self, previous: &StatsSnapshot) -> Option<f64> {
        mean(
            self.fill_sum.saturating_sub(previous.fill_sum),
            self.fill_count.saturating_sub(previous.fill_count),
        )
    }
}

fn mean(sum: u64, count: u64) -> Option<f64> {
    if count == 0 {
        return None;
    }
    Some(sum as f64 / count as f64)
}

/// Least-squares slope of `values` against their index (units per sample), None below two samples.
pub fn linear_slope(values: &[f64]) -> Option<f64> {
    if values.len() < 2 {
        return None;
    }
    let count = values.len() as f64;
    let mean_x = (count - 1.0) / 2.0;
    let mean_y = values.iter().sum::<f64>() / count;
    let (covariance, variance) =
        values
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(cov, var), (index, value)| {
                let delta_x = index as f64 - mean_x;
                (cov + delta_x * (value - mean_y), var + delta_x * delta_x)
            });
    Some(covariance / variance)
}

/// Components of the end-to-end latency estimate, all in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LatencyEstimate {
    pub capture_period_ms: f64,
    pub ring_fill_ms: f64,
    pub render_queue_ms: f64,
}

impl LatencyEstimate {
    pub const FORMULA: &'static str =
        "capture period + average ring fill + average render padding (queue kept near the target)";

    pub fn from_frames(
        capture_period_frames: f64,
        average_fill_frames: f64,
        average_render_queue_frames: f64,
        sample_rate: u32,
    ) -> Self {
        Self {
            capture_period_ms: frames_to_ms(capture_period_frames, sample_rate),
            ring_fill_ms: frames_to_ms(average_fill_frames, sample_rate),
            render_queue_ms: frames_to_ms(average_render_queue_frames, sample_rate),
        }
    }

    pub fn total_ms(&self) -> f64 {
        self.capture_period_ms + self.ring_fill_ms + self.render_queue_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    #[test]
    fn fill_summary_tracks_min_avg_max() {
        let stats = SharedStats::default();
        assert!(stats.snapshot().fill_summary().is_none());
        for frames in [480, 240, 960] {
            stats.record_fill(frames);
        }
        let summary = stats.snapshot().fill_summary().unwrap();
        assert_eq!(summary.min_frames, 240);
        assert_eq!(summary.max_frames, 960);
        assert_eq!(summary.samples, 3);
        assert!((summary.average_frames - 560.0).abs() < 1e-9);
        assert_eq!(stats.snapshot().fill_last, 960);
    }

    #[test]
    fn capture_period_is_unknown_until_published() {
        let stats = SharedStats::default();
        assert_eq!(stats.capture_period_frames(), 0);
        stats.set_capture_period_frames(480);
        assert_eq!(stats.capture_period_frames(), 480);
    }

    #[test]
    fn startup_discard_is_reported_in_the_snapshot() {
        let stats = SharedStats::default();
        assert_eq!(stats.snapshot().startup_discarded_frames, 0);
        stats.record_startup_discard(480);
        assert_eq!(stats.snapshot().startup_discarded_frames, 480);
    }

    #[test]
    fn counters_accumulate() {
        let stats = SharedStats::default();
        stats.record_underrun(10);
        stats.record_underrun(5);
        stats.record_overrun(7);
        stats.record_capture_discontinuity();
        stats.record_frames_captured(100);
        stats.record_frames_rendered(90);
        let snapshot = stats.snapshot();
        assert_eq!(snapshot.underrun_events, 2);
        assert_eq!(snapshot.underrun_frames, 15);
        assert_eq!(snapshot.overrun_events, 1);
        assert_eq!(snapshot.overrun_frames, 7);
        assert_eq!(snapshot.capture_discontinuities, 1);
        assert_eq!(snapshot.frames_captured, 100);
        assert_eq!(snapshot.frames_rendered, 90);
    }

    #[test]
    fn render_queue_average_is_none_without_samples() {
        let stats = SharedStats::default();
        assert!(stats.snapshot().average_render_queue_frames().is_none());
        stats.record_render_queue(480);
        stats.record_render_queue(960);
        let average = stats.snapshot().average_render_queue_frames().unwrap();
        assert!((average - 720.0).abs() < 1e-9);
    }

    #[test]
    fn interval_average_uses_only_the_new_samples() {
        let stats = SharedStats::default();
        stats.record_fill(100);
        stats.record_fill(200);
        let first = stats.snapshot();
        stats.record_fill(400);
        stats.record_fill(600);
        let second = stats.snapshot();
        assert!((second.interval_average_fill(&first).unwrap() - 500.0).abs() < 1e-9);
        assert!(second.interval_average_fill(&second).is_none());
    }

    #[test]
    fn first_fatal_error_wins_and_requests_stop() {
        let stats = SharedStats::default();
        assert!(!stats.stop_requested());
        stats.record_fatal(Flow::Render, 0x8889_0004);
        stats.record_fatal(Flow::Render, 0x1234_5678);
        assert!(stats.stop_requested());
        assert_eq!(stats.fatal_error(Flow::Render), Some(0x8889_0004));
        assert_eq!(stats.fatal_error(Flow::Capture), None);
    }

    #[test]
    fn slope_of_a_line_is_exact() {
        let values = [10.0, 12.0, 14.0, 16.0];
        assert!((linear_slope(&values).unwrap() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn slope_of_constant_series_is_zero() {
        assert!(linear_slope(&[5.0, 5.0, 5.0]).unwrap().abs() < 1e-12);
    }

    #[test]
    fn slope_needs_two_samples() {
        assert!(linear_slope(&[]).is_none());
        assert!(linear_slope(&[1.0]).is_none());
    }

    #[test]
    fn latency_estimate_sums_components() {
        let estimate = LatencyEstimate::from_frames(480.0, 240.0, 480.0, SAMPLE_RATE);
        assert!((estimate.capture_period_ms - 10.0).abs() < 1e-9);
        assert!((estimate.ring_fill_ms - 5.0).abs() < 1e-9);
        assert!((estimate.render_queue_ms - 10.0).abs() < 1e-9);
        assert!((estimate.total_ms() - 25.0).abs() < 1e-9);
    }
}
