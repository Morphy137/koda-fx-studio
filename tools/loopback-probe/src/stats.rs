//! Lock-free statistics published by the capture thread and read by the main thread.
//!
//! The capture thread is the only writer. Every update is a single atomic operation, so the
//! real-time loop never blocks or allocates. Cumulative counters are diffed by the reader to
//! derive per-interval values; only the interval peak is reset (swapped) by the reader.

use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};

use crate::com::HUNDRED_NS_PER_SECOND;
use crate::levels::{BlockLevels, rms};

/// Timestamp jumps below this are treated as scheduling jitter, not missing audio (1 ms).
pub const TIMESTAMP_GAP_TOLERANCE_HNS: u64 = 10_000;

/// Information about one packet returned by `IAudioCaptureClient::GetBuffer`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PacketRecord {
    pub frames: u32,
    pub levels: BlockLevels,
    pub silent_flag: bool,
    pub discontinuity: bool,
    pub timestamp_error: bool,
    /// Time between the packet's capture timestamp and the moment it was read, in 100 ns units.
    pub read_latency_hns: Option<u64>,
    /// Frames that did not fit in the preallocated WAV buffer.
    pub frames_not_stored: u32,
    /// Frames skipped by the stream before this packet, according to the device position.
    pub position_gap_frames: u64,
    /// Wall-clock time missing before this packet, according to the QPC timestamps.
    pub timestamp_gap_hns: u64,
}

/// Detects jumps in `GetBuffer`'s QPC timestamp (wall-clock time without delivered audio).
#[derive(Debug, Clone, Copy)]
pub struct TimestampTracker {
    sample_rate: u32,
    expected_next_hns: Option<u64>,
}

impl TimestampTracker {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            expected_next_hns: None,
        }
    }

    /// Returns the time missing before a packet stamped `qpc_hns` (0 within the tolerance).
    pub fn observe(&mut self, qpc_hns: u64, frames: u32) -> u64 {
        let gap = self
            .expected_next_hns
            .map_or(0, |expected| qpc_hns.saturating_sub(expected));
        let duration_hns =
            u64::from(frames) * HUNDRED_NS_PER_SECOND / u64::from(self.sample_rate.max(1));
        self.expected_next_hns = Some(qpc_hns.saturating_add(duration_hns));
        if gap > TIMESTAMP_GAP_TOLERANCE_HNS {
            gap
        } else {
            0
        }
    }
}

/// Detects jumps in `GetBuffer`'s device position (frames the stream never delivered).
#[derive(Debug, Clone, Copy, Default)]
pub struct PositionTracker {
    expected_next: Option<u64>,
}

impl PositionTracker {
    /// Returns how many frames were skipped before a packet starting at `device_position`.
    pub fn observe(&mut self, device_position: u64, frames: u32) -> u64 {
        let gap = self
            .expected_next
            .map_or(0, |expected| device_position.saturating_sub(expected));
        self.expected_next = Some(device_position.saturating_add(u64::from(frames)));
        gap
    }
}

#[derive(Debug)]
pub struct SharedStats {
    frames: AtomicU64,
    packets: AtomicU64,
    /// Cumulative sum of squares as `f64` bits; written by the single capture thread only.
    sum_of_squares_bits: AtomicU64,
    interval_peak_bits: AtomicU32,
    overall_peak_bits: AtomicU32,
    min_packet_frames: AtomicU32,
    max_packet_frames: AtomicU32,
    silent_packets: AtomicU64,
    discontinuities: AtomicU64,
    timestamp_errors: AtomicU64,
    wakeups: AtomicU64,
    empty_wakeups: AtomicU64,
    wait_timeouts: AtomicU64,
    frames_not_stored: AtomicU64,
    position_gaps: AtomicU64,
    position_gap_frames: AtomicU64,
    max_position_gap_frames: AtomicU64,
    timestamp_gaps: AtomicU64,
    timestamp_gap_hns: AtomicU64,
    max_timestamp_gap_hns: AtomicU64,
    latency_sum_hns: AtomicU64,
    latency_count: AtomicU64,
    latency_min_hns: AtomicU64,
    latency_max_hns: AtomicU64,
    stream_error: AtomicI32,
}

impl Default for SharedStats {
    fn default() -> Self {
        Self {
            frames: AtomicU64::new(0),
            packets: AtomicU64::new(0),
            sum_of_squares_bits: AtomicU64::new(0.0_f64.to_bits()),
            interval_peak_bits: AtomicU32::new(0),
            overall_peak_bits: AtomicU32::new(0),
            min_packet_frames: AtomicU32::new(u32::MAX),
            max_packet_frames: AtomicU32::new(0),
            silent_packets: AtomicU64::new(0),
            discontinuities: AtomicU64::new(0),
            timestamp_errors: AtomicU64::new(0),
            wakeups: AtomicU64::new(0),
            empty_wakeups: AtomicU64::new(0),
            wait_timeouts: AtomicU64::new(0),
            frames_not_stored: AtomicU64::new(0),
            position_gaps: AtomicU64::new(0),
            position_gap_frames: AtomicU64::new(0),
            max_position_gap_frames: AtomicU64::new(0),
            timestamp_gaps: AtomicU64::new(0),
            timestamp_gap_hns: AtomicU64::new(0),
            max_timestamp_gap_hns: AtomicU64::new(0),
            latency_sum_hns: AtomicU64::new(0),
            latency_count: AtomicU64::new(0),
            latency_min_hns: AtomicU64::new(u64::MAX),
            latency_max_hns: AtomicU64::new(0),
            stream_error: AtomicI32::new(0),
        }
    }
}

fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

impl SharedStats {
    // ----- writer side (capture thread, real-time safe) -----------------------------------

    pub fn record_wakeup(&self, had_data: bool) {
        bump(&self.wakeups);
        if !had_data {
            bump(&self.empty_wakeups);
        }
    }

    pub fn record_wait_timeout(&self) {
        bump(&self.wait_timeouts);
    }

    pub fn record_stream_error(&self, hresult: i32) {
        self.stream_error.store(hresult, Ordering::Relaxed);
    }

    pub fn record_packet(&self, packet: &PacketRecord) {
        self.frames
            .fetch_add(u64::from(packet.frames), Ordering::Relaxed);
        bump(&self.packets);
        self.add_sum_of_squares(packet.levels.sum_of_squares);
        // Non-negative, non-NaN f32 values order the same way as their bit patterns.
        let peak_bits = packet.levels.peak.to_bits();
        self.interval_peak_bits
            .fetch_max(peak_bits, Ordering::Relaxed);
        self.overall_peak_bits
            .fetch_max(peak_bits, Ordering::Relaxed);
        self.min_packet_frames
            .fetch_min(packet.frames, Ordering::Relaxed);
        self.max_packet_frames
            .fetch_max(packet.frames, Ordering::Relaxed);
        if packet.silent_flag {
            bump(&self.silent_packets);
        }
        if packet.discontinuity {
            bump(&self.discontinuities);
        }
        if packet.timestamp_error {
            bump(&self.timestamp_errors);
        }
        self.frames_not_stored
            .fetch_add(u64::from(packet.frames_not_stored), Ordering::Relaxed);
        if let Some(latency) = packet.read_latency_hns {
            self.record_latency(latency);
        }
        if packet.position_gap_frames > 0 {
            self.record_position_gap(packet.position_gap_frames);
        }
        if packet.timestamp_gap_hns > 0 {
            self.record_timestamp_gap(packet.timestamp_gap_hns);
        }
    }

    fn record_timestamp_gap(&self, gap_hns: u64) {
        bump(&self.timestamp_gaps);
        self.timestamp_gap_hns.fetch_add(gap_hns, Ordering::Relaxed);
        self.max_timestamp_gap_hns
            .fetch_max(gap_hns, Ordering::Relaxed);
    }

    fn record_position_gap(&self, gap_frames: u64) {
        bump(&self.position_gaps);
        self.position_gap_frames
            .fetch_add(gap_frames, Ordering::Relaxed);
        self.max_position_gap_frames
            .fetch_max(gap_frames, Ordering::Relaxed);
    }

    fn add_sum_of_squares(&self, delta: f64) {
        // Single writer: a plain load + store cannot race with another writer.
        let current = f64::from_bits(self.sum_of_squares_bits.load(Ordering::Relaxed));
        self.sum_of_squares_bits
            .store((current + delta).to_bits(), Ordering::Relaxed);
    }

    fn record_latency(&self, latency_hns: u64) {
        self.latency_sum_hns
            .fetch_add(latency_hns, Ordering::Relaxed);
        bump(&self.latency_count);
        self.latency_min_hns
            .fetch_min(latency_hns, Ordering::Relaxed);
        self.latency_max_hns
            .fetch_max(latency_hns, Ordering::Relaxed);
    }

    // ----- reader side (main thread) -------------------------------------------------------

    /// Returns the highest peak since the previous call and resets it.
    pub fn take_interval_peak(&self) -> f32 {
        f32::from_bits(self.interval_peak_bits.swap(0, Ordering::Relaxed))
    }

    pub fn snapshot(&self) -> StatsSnapshot {
        let latency_count = self.latency_count.load(Ordering::Relaxed);
        StatsSnapshot {
            frames: self.frames.load(Ordering::Relaxed),
            packets: self.packets.load(Ordering::Relaxed),
            sum_of_squares: f64::from_bits(self.sum_of_squares_bits.load(Ordering::Relaxed)),
            overall_peak: f32::from_bits(self.overall_peak_bits.load(Ordering::Relaxed)),
            min_packet_frames: none_if_sentinel(
                self.min_packet_frames.load(Ordering::Relaxed),
                u32::MAX,
            ),
            max_packet_frames: self.max_packet_frames.load(Ordering::Relaxed),
            silent_packets: self.silent_packets.load(Ordering::Relaxed),
            discontinuities: self.discontinuities.load(Ordering::Relaxed),
            timestamp_errors: self.timestamp_errors.load(Ordering::Relaxed),
            wakeups: self.wakeups.load(Ordering::Relaxed),
            empty_wakeups: self.empty_wakeups.load(Ordering::Relaxed),
            wait_timeouts: self.wait_timeouts.load(Ordering::Relaxed),
            frames_not_stored: self.frames_not_stored.load(Ordering::Relaxed),
            position_gaps: self.position_gaps.load(Ordering::Relaxed),
            position_gap_frames: self.position_gap_frames.load(Ordering::Relaxed),
            max_position_gap_frames: self.max_position_gap_frames.load(Ordering::Relaxed),
            timestamp_gaps: self.timestamp_gaps.load(Ordering::Relaxed),
            timestamp_gap_hns: self.timestamp_gap_hns.load(Ordering::Relaxed),
            max_timestamp_gap_hns: self.max_timestamp_gap_hns.load(Ordering::Relaxed),
            latency_sum_hns: self.latency_sum_hns.load(Ordering::Relaxed),
            latency_count,
            latency_min_hns: none_if_sentinel(
                self.latency_min_hns.load(Ordering::Relaxed),
                u64::MAX,
            ),
            latency_max_hns: self.latency_max_hns.load(Ordering::Relaxed),
            stream_error: match self.stream_error.load(Ordering::Relaxed) {
                0 => None,
                code => Some(code),
            },
        }
    }
}

fn none_if_sentinel<T: PartialEq>(value: T, sentinel: T) -> Option<T> {
    (value != sentinel).then_some(value)
}

/// Plain copy of the shared statistics at one instant.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StatsSnapshot {
    pub frames: u64,
    pub packets: u64,
    pub sum_of_squares: f64,
    pub overall_peak: f32,
    pub min_packet_frames: Option<u32>,
    pub max_packet_frames: u32,
    pub silent_packets: u64,
    pub discontinuities: u64,
    pub timestamp_errors: u64,
    pub wakeups: u64,
    pub empty_wakeups: u64,
    pub wait_timeouts: u64,
    pub frames_not_stored: u64,
    pub position_gaps: u64,
    pub position_gap_frames: u64,
    pub max_position_gap_frames: u64,
    pub timestamp_gaps: u64,
    pub timestamp_gap_hns: u64,
    pub max_timestamp_gap_hns: u64,
    pub latency_sum_hns: u64,
    pub latency_count: u64,
    pub latency_min_hns: Option<u64>,
    pub latency_max_hns: u64,
    pub stream_error: Option<i32>,
}

impl StatsSnapshot {
    pub fn rms(&self, channels: u16) -> f64 {
        rms(self.sum_of_squares, self.frames * u64::from(channels))
    }

    pub fn mean_packet_frames(&self) -> Option<f64> {
        // Precision loss is irrelevant at probe scale.
        (self.packets > 0).then(|| self.frames as f64 / self.packets as f64)
    }

    pub fn mean_latency_hns(&self) -> Option<f64> {
        (self.latency_count > 0).then(|| self.latency_sum_hns as f64 / self.latency_count as f64)
    }
}

/// Levels of one reporting interval, derived from two consecutive snapshots.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IntervalLevels {
    pub frames: u64,
    pub packets: u64,
    pub rms: f64,
    pub peak: f32,
}

impl IntervalLevels {
    pub fn between(
        previous: &StatsSnapshot,
        current: &StatsSnapshot,
        interval_peak: f32,
        channels: u16,
    ) -> Self {
        let frames = current.frames.saturating_sub(previous.frames);
        let energy = (current.sum_of_squares - previous.sum_of_squares).max(0.0);
        Self {
            frames,
            packets: current.packets.saturating_sub(previous.packets),
            rms: rms(energy, frames * u64::from(channels)),
            peak: interval_peak,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(frames: u32, samples: &[f32]) -> PacketRecord {
        let mut levels = BlockLevels::default();
        samples.iter().for_each(|&sample| levels.accumulate(sample));
        PacketRecord {
            frames,
            levels,
            ..PacketRecord::default()
        }
    }

    #[test]
    fn empty_stats_have_no_packet_or_latency_extremes() {
        let snapshot = SharedStats::default().snapshot();
        assert_eq!(snapshot.min_packet_frames, None);
        assert_eq!(snapshot.latency_min_hns, None);
        assert_eq!(snapshot.mean_packet_frames(), None);
        assert_eq!(snapshot.stream_error, None);
    }

    #[test]
    fn packets_accumulate_frames_sizes_and_peaks() {
        let stats = SharedStats::default();
        stats.record_packet(&packet(480, &[0.5, -0.25]));
        stats.record_packet(&packet(441, &[0.1]));
        let snapshot = stats.snapshot();
        assert_eq!(snapshot.frames, 921);
        assert_eq!(snapshot.packets, 2);
        assert_eq!(snapshot.min_packet_frames, Some(441));
        assert_eq!(snapshot.max_packet_frames, 480);
        assert_eq!(snapshot.overall_peak, 0.5);
        assert_eq!(snapshot.mean_packet_frames(), Some(460.5));
    }

    #[test]
    fn interval_peak_resets_but_overall_peak_does_not() {
        let stats = SharedStats::default();
        stats.record_packet(&packet(10, &[0.8]));
        assert_eq!(stats.take_interval_peak(), 0.8);
        stats.record_packet(&packet(10, &[0.2]));
        assert_eq!(stats.take_interval_peak(), 0.2);
        assert_eq!(stats.snapshot().overall_peak, 0.8);
    }

    #[test]
    fn flags_latency_and_errors_are_counted() {
        let stats = SharedStats::default();
        let mut record = packet(4, &[0.0]);
        record.silent_flag = true;
        record.discontinuity = true;
        record.read_latency_hns = Some(100_000);
        record.frames_not_stored = 3;
        stats.record_packet(&record);
        record.read_latency_hns = Some(300_000);
        stats.record_packet(&record);
        stats.record_wakeup(false);
        stats.record_wait_timeout();
        stats.record_stream_error(-1);
        let snapshot = stats.snapshot();
        assert_eq!(snapshot.silent_packets, 2);
        assert_eq!(snapshot.discontinuities, 2);
        assert_eq!(snapshot.frames_not_stored, 6);
        assert_eq!(snapshot.latency_min_hns, Some(100_000));
        assert_eq!(snapshot.latency_max_hns, 300_000);
        assert_eq!(snapshot.mean_latency_hns(), Some(200_000.0));
        assert_eq!(snapshot.empty_wakeups, 1);
        assert_eq!(snapshot.wait_timeouts, 1);
        assert_eq!(snapshot.stream_error, Some(-1));
    }

    #[test]
    fn interval_levels_are_derived_from_snapshot_differences() {
        let previous = StatsSnapshot {
            frames: 100,
            packets: 1,
            sum_of_squares: 10.0,
            ..StatsSnapshot::default()
        };
        let current = StatsSnapshot {
            frames: 300,
            packets: 3,
            sum_of_squares: 410.0,
            ..StatsSnapshot::default()
        };
        let interval = IntervalLevels::between(&previous, &current, 0.9, 2);
        assert_eq!(interval.frames, 200);
        assert_eq!(interval.packets, 2);
        assert!((interval.rms - 1.0).abs() < 1e-12);
        assert_eq!(interval.peak, 0.9);
    }

    #[test]
    fn position_tracker_reports_skipped_frames() {
        let mut tracker = PositionTracker::default();
        assert_eq!(tracker.observe(1_000, 480), 0);
        assert_eq!(tracker.observe(1_480, 480), 0);
        assert_eq!(tracker.observe(2_960, 480), 1_000);
        // A position that goes backwards is not a gap.
        assert_eq!(tracker.observe(0, 480), 0);
    }

    #[test]
    fn timestamp_tracker_ignores_jitter_and_reports_holes() {
        let mut tracker = TimestampTracker::new(48_000);
        // 480 frames at 48 kHz last 10 ms = 100_000 hns.
        assert_eq!(tracker.observe(1_000_000, 480), 0);
        assert_eq!(tracker.observe(1_105_000, 480), 0); // 0.5 ms late: jitter
        assert_eq!(tracker.observe(1_405_000, 480), 200_000); // 20 ms hole
    }

    #[test]
    fn timestamp_gaps_are_accumulated() {
        let stats = SharedStats::default();
        let mut record = packet(480, &[0.0]);
        record.timestamp_gap_hns = 200_000;
        stats.record_packet(&record);
        record.timestamp_gap_hns = 100_000;
        stats.record_packet(&record);
        let snapshot = stats.snapshot();
        assert_eq!(snapshot.timestamp_gaps, 2);
        assert_eq!(snapshot.timestamp_gap_hns, 300_000);
        assert_eq!(snapshot.max_timestamp_gap_hns, 200_000);
    }

    #[test]
    fn position_gaps_are_accumulated() {
        let stats = SharedStats::default();
        let mut record = packet(480, &[0.0]);
        record.position_gap_frames = 960;
        stats.record_packet(&record);
        record.position_gap_frames = 480;
        stats.record_packet(&record);
        let snapshot = stats.snapshot();
        assert_eq!(snapshot.position_gaps, 2);
        assert_eq!(snapshot.position_gap_frames, 1_440);
        assert_eq!(snapshot.max_position_gap_frames, 960);
    }

    #[test]
    fn snapshot_rms_uses_all_channels() {
        let snapshot = StatsSnapshot {
            frames: 2,
            sum_of_squares: 1.0,
            ..StatsSnapshot::default()
        };
        assert!((snapshot.rms(2) - 0.5).abs() < 1e-12);
    }
}
