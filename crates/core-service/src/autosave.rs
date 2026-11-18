//! When to save: a change marks the settings dirty, and they are written once nothing has
//! changed for [`QUIET_PERIOD`] (so dragging a slider is one write), but no later than
//! [`MAX_DELAY`] after the first unsaved change (so a long session of tweaking is not lost).

use std::time::{Duration, Instant};

/// How long the settings must stay unchanged before they are written.
pub const QUIET_PERIOD: Duration = Duration::from_secs(1);
/// The longest an unsaved change waits, however busy the UI is.
pub const MAX_DELAY: Duration = Duration::from_secs(10);

/// Tracks unsaved changes.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct AutosaveTracker {
    first_change: Option<Instant>,
    last_change: Option<Instant>,
}

impl AutosaveTracker {
    /// Records a change at `now`.
    pub(crate) fn mark(&mut self, now: Instant) {
        self.first_change.get_or_insert(now);
        self.last_change = Some(now);
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.last_change.is_some()
    }

    /// True when there are unsaved changes and the quiet period or the maximum delay has passed.
    pub(crate) fn is_due(&self, now: Instant) -> bool {
        let (Some(first), Some(last)) = (self.first_change, self.last_change) else {
            return false;
        };
        now.saturating_duration_since(last) >= QUIET_PERIOD
            || now.saturating_duration_since(first) >= MAX_DELAY
    }

    /// Forgets all unsaved changes (they were written, or are being written).
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_tracker_is_never_due() {
        let tracker = AutosaveTracker::default();
        assert!(!tracker.is_dirty());
        assert!(!tracker.is_due(Instant::now() + Duration::from_secs(3_600)));
    }

    #[test]
    fn a_change_is_due_after_the_quiet_period() {
        let start = Instant::now();
        let mut tracker = AutosaveTracker::default();
        tracker.mark(start);
        assert!(tracker.is_dirty());
        assert!(!tracker.is_due(start + QUIET_PERIOD / 2));
        assert!(tracker.is_due(start + QUIET_PERIOD));
    }

    #[test]
    fn further_changes_postpone_the_save() {
        let start = Instant::now();
        let mut tracker = AutosaveTracker::default();
        tracker.mark(start);
        tracker.mark(start + Duration::from_millis(800));
        assert!(!tracker.is_due(start + Duration::from_millis(1_500)));
        assert!(tracker.is_due(start + Duration::from_millis(1_800)));
    }

    #[test]
    fn continuous_changes_cannot_postpone_the_save_forever() {
        let start = Instant::now();
        let mut tracker = AutosaveTracker::default();
        let step = Duration::from_millis(500);
        let mut now = start;
        while now < start + MAX_DELAY {
            tracker.mark(now);
            now += step;
        }
        assert!(tracker.is_due(start + MAX_DELAY));
    }

    #[test]
    fn clearing_forgets_the_changes() {
        let start = Instant::now();
        let mut tracker = AutosaveTracker::default();
        tracker.mark(start);
        tracker.clear();
        assert!(!tracker.is_dirty());
        assert!(!tracker.is_due(start + MAX_DELAY));
    }
}
