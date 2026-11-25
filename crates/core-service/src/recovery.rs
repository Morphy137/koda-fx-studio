//! Rebuilding the engine after it died.
//!
//! The engine recovers from device loss and stream failures by itself (its supervisor reopens the
//! streams with backoff). It cannot recover when the supervisor thread ends or the processor is
//! lost (`EngineState::Failed`): the whole engine must then be rebuilt with a new chain. This
//! module is the pure policy for that: when to try again, with exponential backoff that is reset
//! once a rebuilt engine has stayed healthy for a while.

use std::time::{Duration, Instant};

use serde::Serialize;

/// First wait before rebuilding a dead engine.
pub const RECOVERY_BACKOFF_INITIAL: Duration = Duration::from_secs(1);
/// The wait doubles after every death or failed rebuild up to this bound.
pub const RECOVERY_BACKOFF_MAX: Duration = Duration::from_secs(30);
/// A rebuilt engine that stays healthy this long resets the backoff.
pub const RECOVERY_STABLE_AFTER: Duration = Duration::from_secs(60);

/// What the UI is told while a rebuild is pending.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryStatus {
    /// The rebuild attempt that comes next (1 for the first).
    pub attempt: u32,
    /// Why the engine had to be rebuilt.
    pub reason: String,
    /// Milliseconds until the next attempt (0 when it is due).
    pub retry_in_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pending {
    reason: String,
    due: Instant,
}

/// The rebuild schedule. Times are passed in so the policy is testable without waiting.
#[derive(Debug, Clone, Default)]
pub struct EngineRecovery {
    pending: Option<Pending>,
    /// Consecutive deaths and failed rebuilds since the engine was last stable.
    attempts: u32,
    /// When the last rebuild succeeded, until the engine is deemed stable.
    rebuilt_at: Option<Instant>,
    /// Engines rebuilt successfully since the application started (for the diagnostic report).
    recoveries: u32,
}

impl EngineRecovery {
    /// The running engine died: schedules a rebuild.
    pub fn engine_lost(&mut self, reason: impl Into<String>, now: Instant) {
        self.rebuilt_at = None;
        self.schedule(reason.into(), now);
    }

    /// Whether a rebuild should be attempted now.
    pub fn is_due(&self, now: Instant) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| now >= pending.due)
    }

    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The rebuild failed: schedules the next one, further away.
    pub fn attempt_failed(&mut self, now: Instant) {
        let reason = self
            .pending
            .take()
            .map(|pending| pending.reason)
            .unwrap_or_default();
        self.schedule(reason, now);
    }

    /// An engine started (a rebuild, or the user's own start): nothing is pending any more.
    /// Returns true when this ended a pending rebuild.
    pub fn engine_started(&mut self, now: Instant) -> bool {
        let was_pending = self.pending.take().is_some();
        if was_pending {
            self.recoveries += 1;
            self.rebuilt_at = Some(now);
        }
        was_pending
    }

    /// The engine is running fine: once it has been for long enough, the backoff starts over.
    pub fn observe_healthy(&mut self, now: Instant) {
        if let Some(rebuilt_at) = self.rebuilt_at
            && now.saturating_duration_since(rebuilt_at) >= RECOVERY_STABLE_AFTER
        {
            self.rebuilt_at = None;
            self.attempts = 0;
        }
    }

    /// The user stopped the engine: no rebuild is wanted.
    pub fn cancel(&mut self) {
        self.pending = None;
        self.rebuilt_at = None;
        self.attempts = 0;
    }

    /// Engines rebuilt since the application started.
    pub fn recoveries(&self) -> u32 {
        self.recoveries
    }

    pub fn status(&self, now: Instant) -> Option<RecoveryStatus> {
        self.pending.as_ref().map(|pending| RecoveryStatus {
            attempt: self.attempts,
            reason: pending.reason.clone(),
            retry_in_ms: u64::try_from(pending.due.saturating_duration_since(now).as_millis())
                .unwrap_or(u64::MAX),
        })
    }

    fn schedule(&mut self, reason: String, now: Instant) {
        let delay = backoff_delay(self.attempts);
        self.attempts = self.attempts.saturating_add(1);
        self.pending = Some(Pending {
            reason,
            due: now + delay,
        });
    }
}

/// The wait before attempt `previous_attempts + 1`: doubling from the initial wait, capped.
pub fn backoff_delay(previous_attempts: u32) -> Duration {
    let factor = 1_u32.checked_shl(previous_attempts).unwrap_or(u32::MAX);
    RECOVERY_BACKOFF_INITIAL
        .checked_mul(factor)
        .map_or(RECOVERY_BACKOFF_MAX, |delay| {
            delay.min(RECOVERY_BACKOFF_MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    #[test]
    fn backoff_doubles_up_to_the_cap() {
        let delays: Vec<_> = (0..8).map(backoff_delay).collect();
        assert_eq!(
            delays,
            [1, 2, 4, 8, 16, 30, 30, 30].map(secs).to_vec(),
            "doubling, then capped at the maximum"
        );
        assert_eq!(backoff_delay(u32::MAX), RECOVERY_BACKOFF_MAX);
    }

    #[test]
    fn nothing_is_pending_by_default() {
        let recovery = EngineRecovery::default();
        let now = Instant::now();
        assert!(!recovery.is_pending());
        assert!(!recovery.is_due(now));
        assert_eq!(recovery.status(now), None);
    }

    #[test]
    fn a_lost_engine_is_rebuilt_after_the_initial_wait() {
        let start = Instant::now();
        let mut recovery = EngineRecovery::default();
        recovery.engine_lost("processor lost", start);

        assert!(!recovery.is_due(start));
        assert!(!recovery.is_due(start + Duration::from_millis(999)));
        assert!(recovery.is_due(start + secs(1)));
        let status = recovery.status(start).unwrap();
        assert_eq!(status.attempt, 1);
        assert_eq!(status.reason, "processor lost");
        assert_eq!(status.retry_in_ms, 1000);
        assert_eq!(recovery.status(start + secs(5)).unwrap().retry_in_ms, 0);
    }

    #[test]
    fn failed_rebuilds_wait_longer_and_keep_the_reason() {
        let mut now = Instant::now();
        let mut recovery = EngineRecovery::default();
        recovery.engine_lost("supervisor ended", now);
        let mut waits = Vec::new();
        for _ in 0..6 {
            let status = recovery.status(now).unwrap();
            waits.push(status.retry_in_ms / 1000);
            now += Duration::from_millis(status.retry_in_ms);
            assert!(recovery.is_due(now));
            recovery.attempt_failed(now);
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 30]);
        assert_eq!(recovery.status(now).unwrap().reason, "supervisor ended");
        assert_eq!(recovery.status(now).unwrap().attempt, 7);
    }

    #[test]
    fn a_crash_loop_keeps_backing_off() {
        let mut now = Instant::now();
        let mut recovery = EngineRecovery::default();
        recovery.engine_lost("first", now);
        now += secs(1);
        assert!(recovery.engine_started(now));
        // Dies again before it was stable: the next wait is longer.
        now += secs(5);
        recovery.observe_healthy(now);
        recovery.engine_lost("second", now);
        assert_eq!(recovery.status(now).unwrap().retry_in_ms, 2000);
        assert_eq!(recovery.recoveries(), 1);
    }

    #[test]
    fn a_stable_engine_resets_the_backoff() {
        let mut now = Instant::now();
        let mut recovery = EngineRecovery::default();
        recovery.engine_lost("first", now);
        recovery.attempt_failed(now);
        now += secs(2);
        assert!(recovery.engine_started(now));
        now += RECOVERY_STABLE_AFTER;
        recovery.observe_healthy(now);
        recovery.engine_lost("later", now);
        assert_eq!(recovery.status(now).unwrap().retry_in_ms, 1000);
        assert_eq!(recovery.status(now).unwrap().attempt, 1);
    }

    #[test]
    fn stopping_cancels_a_pending_rebuild() {
        let now = Instant::now();
        let mut recovery = EngineRecovery::default();
        recovery.engine_lost("lost", now);
        recovery.cancel();
        assert!(!recovery.is_pending());
        assert!(!recovery.is_due(now + secs(60)));
        recovery.engine_lost("again", now);
        assert_eq!(recovery.status(now).unwrap().retry_in_ms, 1000);
    }

    #[test]
    fn a_manual_start_without_a_pending_rebuild_is_not_a_recovery() {
        let mut recovery = EngineRecovery::default();
        assert!(!recovery.engine_started(Instant::now()));
        assert_eq!(recovery.recoveries(), 0);
    }
}
