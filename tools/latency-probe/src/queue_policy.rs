//! Pure arithmetic of the render queue target and of the ring priming rule.

/// Default number of device periods of audio kept queued in the render buffer.
pub const DEFAULT_RENDER_PERIODS: u32 = 1;

/// Frames of padding the render loop tries to keep queued: `periods` device periods, never more
/// than the whole device buffer. A zero period falls back to the whole buffer.
pub fn target_padding_frames(period_frames: u32, periods: u32, buffer_frames: u32) -> u32 {
    if period_frames == 0 {
        return buffer_frames;
    }
    period_frames
        .saturating_mul(periods.max(1))
        .min(buffer_frames)
}

/// Frames to write so that the padding reaches `target_frames`; zero when it is already there.
pub fn writable_frames(target_frames: u32, padding_frames: u32) -> u32 {
    target_frames.saturating_sub(padding_frames)
}

/// Whether the ring holds enough audio to start playback without underrunning.
///
/// Capture delivers whole capture periods in bursts while render pulls (possibly smaller) device
/// periods, so the ring must hold one full capture period plus one render request. An unknown
/// capture period (zero, the capture stream is not open yet) never counts as primed.
pub fn ring_is_primed(
    queued_frames: usize,
    capture_period_frames: usize,
    requested_frames: usize,
) -> bool {
    capture_period_frames > 0
        && queued_frames >= capture_period_frames.saturating_add(requested_frames)
}

/// Frames queued beyond what priming needs. They are start-up backlog (the capture stream runs
/// before the render stream), so they are discarded instead of becoming permanent latency.
pub fn startup_backlog_frames(
    queued_frames: usize,
    capture_period_frames: usize,
    requested_frames: usize,
) -> usize {
    queued_frames.saturating_sub(capture_period_frames.saturating_add(requested_frames))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_is_a_multiple_of_the_period() {
        assert_eq!(target_padding_frames(480, 1, 1056), 480);
        assert_eq!(target_padding_frames(128, 2, 280), 256);
    }

    #[test]
    fn target_never_exceeds_the_buffer() {
        assert_eq!(target_padding_frames(480, 3, 1056), 1056);
        assert_eq!(target_padding_frames(u32::MAX, u32::MAX, 1056), 1056);
    }

    #[test]
    fn zero_periods_behaves_like_one() {
        assert_eq!(target_padding_frames(480, 0, 1056), 480);
    }

    #[test]
    fn zero_period_falls_back_to_the_buffer() {
        assert_eq!(target_padding_frames(0, 1, 1056), 1056);
    }

    #[test]
    fn writable_is_the_gap_to_the_target() {
        assert_eq!(writable_frames(480, 0), 480);
        assert_eq!(writable_frames(480, 352), 128);
        assert_eq!(writable_frames(480, 480), 0);
        assert_eq!(writable_frames(480, 900), 0);
    }

    #[test]
    fn priming_needs_a_capture_period_plus_one_request() {
        assert!(!ring_is_primed(479 + 128, 480, 128));
        assert!(ring_is_primed(480 + 128, 480, 128));
        assert!(ring_is_primed(2_000, 480, 128));
    }

    #[test]
    fn backlog_is_what_exceeds_the_priming_threshold() {
        assert_eq!(startup_backlog_frames(1_440, 480, 480), 480);
        assert_eq!(startup_backlog_frames(960, 480, 480), 0);
        assert_eq!(startup_backlog_frames(100, 480, 480), 0);
    }

    #[test]
    fn unknown_capture_period_is_never_primed() {
        assert!(!ring_is_primed(10_000, 0, 128));
    }
}
