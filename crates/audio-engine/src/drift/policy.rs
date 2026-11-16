//! Pure arithmetic of the queue targets: ring fill, shared-mode device padding.

/// Extra audio kept on top of one capture period for the cable path, in milliseconds, to absorb
/// scheduling jitter. The cable pulls small requests, so this margin is enough.
pub const CABLE_FILL_MARGIN_MS: u32 = 2;
/// Same for the monitor path. It pulls a whole capture period per request, so a request that
/// lands just before a late capture burst needs more slack.
pub const MONITOR_FILL_MARGIN_MS: u32 = 5;
/// Frames a ring can hold, independent of the stream periods (about 341 ms at 48 kHz).
pub const RING_CAPACITY_FRAMES: usize = 16_384;
/// The ring is resynchronised when it holds more than this many times its target fill.
pub const MAX_FILL_TARGET_MULTIPLE: usize = 4;
const MS_PER_SECOND: u64 = 1_000;

/// Target (mean) ring fill, in frames.
///
/// Capture delivers bursts of one capture period while the output pulls much smaller requests,
/// so the ring must hold at least one capture period plus a small margin; with the measured
/// 480-frame period and the cable's 2 ms margin that is 576 frames (12 ms).
pub fn target_fill_frames(capture_period_frames: usize, sample_rate: u32, margin_ms: u32) -> usize {
    let margin = u64::from(sample_rate) * u64::from(margin_ms) / MS_PER_SECOND;
    capture_period_frames.saturating_add(usize::try_from(margin).unwrap_or(usize::MAX))
}

/// Ring fill at which playback starts (anything above it is discarded).
///
/// The fill measured at a request swings over about `capture_period - request` frames within one
/// capture burst, and playback may start at any point of that swing. Starting at the target plus
/// half the swing keeps the start safe whichever point it lands on, and the controller then
/// brings the mean back to the target.
pub fn priming_fill_frames(
    target_fill_frames: usize,
    capture_period_frames: usize,
    request_frames: usize,
) -> usize {
    target_fill_frames.saturating_add(capture_period_frames.saturating_sub(request_frames) / 2)
}

/// Ring fill above which the ring is resynchronised instead of adding permanent latency.
pub fn max_fill_frames(target_fill_frames: usize) -> usize {
    target_fill_frames.saturating_mul(MAX_FILL_TARGET_MULTIPLE)
}

/// Frames of padding a shared-mode render loop keeps queued: one device period, never more than
/// the whole device buffer. A zero period falls back to the whole buffer.
pub fn shared_target_padding_frames(period_frames: u32, buffer_frames: u32) -> u32 {
    if period_frames == 0 {
        return buffer_frames;
    }
    period_frames.min(buffer_frames)
}

/// Frames of the last capture burst that a steady producer would not have delivered yet,
/// `elapsed_seconds` after the burst was queued: the whole burst right after it arrived, nothing
/// once its duration has passed.
pub fn producer_lead_frames(burst_frames: u32, elapsed_seconds: f64, sample_rate: u32) -> f64 {
    let burst = f64::from(burst_frames);
    let delivered = elapsed_seconds.max(0.0) * f64::from(sample_rate);
    (burst - delivered).clamp(0.0, burst)
}

/// Frames to write so the padding reaches `target_frames`; zero when it is already there.
pub fn writable_frames(target_frames: u32, padding_frames: u32) -> u32 {
    target_frames.saturating_sub(padding_frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    #[test]
    fn cable_target_is_a_capture_period_plus_two_milliseconds() {
        assert_eq!(
            target_fill_frames(480, SAMPLE_RATE, CABLE_FILL_MARGIN_MS),
            576
        );
        assert_eq!(
            target_fill_frames(441, 44_100, CABLE_FILL_MARGIN_MS),
            441 + 88
        );
    }

    #[test]
    fn monitor_target_has_a_larger_margin() {
        assert_eq!(
            target_fill_frames(480, SAMPLE_RATE, MONITOR_FILL_MARGIN_MS),
            720
        );
    }

    #[test]
    fn target_always_exceeds_one_capture_period() {
        for period in [1, 128, 480, 1_024] {
            assert!(target_fill_frames(period, SAMPLE_RATE, CABLE_FILL_MARGIN_MS) > period);
        }
    }

    #[test]
    fn target_does_not_overflow() {
        assert_eq!(
            target_fill_frames(usize::MAX, SAMPLE_RATE, CABLE_FILL_MARGIN_MS),
            usize::MAX
        );
        assert_eq!(max_fill_frames(usize::MAX), usize::MAX);
    }

    #[test]
    fn priming_adds_half_the_burst_swing() {
        // Cable: 480-frame bursts, 96-frame requests: swing 384, half 192.
        assert_eq!(priming_fill_frames(576, 480, 96), 768);
        // Monitor: request as large as the burst, no swing.
        assert_eq!(priming_fill_frames(720, 480, 480), 720);
        assert_eq!(priming_fill_frames(720, 480, 960), 720);
    }

    #[test]
    fn resync_threshold_is_a_multiple_of_the_target() {
        assert_eq!(max_fill_frames(576), 2_304);
    }

    #[test]
    fn the_ring_is_large_enough_for_the_resync_threshold() {
        let target = target_fill_frames(480, SAMPLE_RATE, MONITOR_FILL_MARGIN_MS);
        assert!(max_fill_frames(priming_fill_frames(target, 480, 96)) < RING_CAPACITY_FRAMES);
    }

    #[test]
    fn shared_padding_is_one_period_bounded_by_the_buffer() {
        assert_eq!(shared_target_padding_frames(480, 1_056), 480);
        assert_eq!(shared_target_padding_frames(480, 300), 300);
        assert_eq!(shared_target_padding_frames(0, 1_056), 1_056);
    }

    #[test]
    fn the_producer_lead_runs_down_over_one_burst() {
        assert_eq!(producer_lead_frames(480, 0.0, SAMPLE_RATE), 480.0);
        assert_eq!(producer_lead_frames(480, 0.005, SAMPLE_RATE), 240.0);
        assert_eq!(producer_lead_frames(480, 0.010, SAMPLE_RATE), 0.0);
        assert_eq!(producer_lead_frames(480, 3.0, SAMPLE_RATE), 0.0);
        // A clock read just before the burst was stamped must not exceed the burst.
        assert_eq!(producer_lead_frames(480, -0.001, SAMPLE_RATE), 480.0);
        assert_eq!(producer_lead_frames(0, 0.0, SAMPLE_RATE), 0.0);
    }

    #[test]
    fn writable_is_the_gap_to_the_target() {
        assert_eq!(writable_frames(480, 0), 480);
        assert_eq!(writable_frames(480, 352), 128);
        assert_eq!(writable_frames(480, 480), 0);
        assert_eq!(writable_frames(480, 900), 0);
    }
}
