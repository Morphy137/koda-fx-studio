//! The supervisor's decision logic as a pure state machine.
//!
//! No clocks, threads, devices or channels in here: the caller passes the current time with every
//! input and executes the returned actions. That keeps the recovery policy (backoff, debouncing,
//! what restarts what) exhaustively unit-testable without hardware.
//!
//! Two paths are tracked independently:
//!
//! * the **voice** path (capture and cable): `NotStarted -> Attempting -> Running`, falling to
//!   `Waiting` (backoff) when a session cannot start or ends;
//! * the **monitor** path: restarts on its own and never touches the voice path.

use std::time::Duration;

use crate::plan::DeviceDelta;
use crate::status::{EngineState, MonitorAvailability, MonitorUnavailableReason, ReconnectReason};

/// Time since the supervisor started, supplied by the caller.
pub type Timestamp = Duration;

/// First wait before a new attempt after a failure.
pub const BACKOFF_INITIAL: Duration = Duration::from_millis(500);
/// The wait doubles after every failed attempt up to this bound.
pub const BACKOFF_MAX: Duration = Duration::from_secs(5);
const BACKOFF_GROWTH_FACTOR: u32 = 2;
/// Notifications closer together than this belong to the same burst (Windows fires several per
/// plug event).
pub const DEBOUNCE_QUIET: Duration = Duration::from_millis(250);
/// A burst that never goes quiet is acted upon after this long anyway.
pub const DEBOUNCE_MAX_WAIT: Duration = Duration::from_secs(1);
/// How often the cable retries exclusive mode while it runs in the shared fallback.
pub const EXCLUSIVE_RETRY_PERIOD: Duration = Duration::from_secs(10);
/// Longest wait between exclusive-mode retries. Every retry restarts the cable (a short gap), so
/// while exclusive mode stays unavailable the period doubles after each failed retry up to this.
pub const EXCLUSIVE_RETRY_MAX_PERIOD: Duration = Duration::from_secs(300);
/// How soon a cable retry postponed because the voice was audible checks again.
pub const CABLE_QUIET_RECHECK: Duration = Duration::from_millis(250);

/// Exponential wait between attempts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    next: Duration,
}

impl Backoff {
    pub fn new() -> Self {
        Self {
            next: BACKOFF_INITIAL,
        }
    }

    /// The wait to use now; the following one is longer, up to [`BACKOFF_MAX`].
    pub fn take(&mut self) -> Duration {
        let current = self.next;
        self.next = (self.next * BACKOFF_GROWTH_FACTOR).min(BACKOFF_MAX);
        current
    }

    pub fn reset(&mut self) {
        self.next = BACKOFF_INITIAL;
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

/// Coalesces a burst of notifications into one decision point.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Debounce {
    first: Option<Timestamp>,
    last: Option<Timestamp>,
}

impl Debounce {
    fn notify(&mut self, now: Timestamp) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// When the pending burst is acted upon: the end of a quiet period, or the maximum wait.
    fn deadline(&self) -> Option<Timestamp> {
        let (first, last) = (self.first?, self.last?);
        Some((last + DEBOUNCE_QUIET).min(first + DEBOUNCE_MAX_WAIT))
    }

    /// True once, when the burst is due; the debouncer is then ready for the next burst.
    fn take_if_due(&mut self, now: Timestamp) -> bool {
        match self.deadline() {
            Some(deadline) if now >= deadline => {
                *self = Self::default();
                true
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VoicePhase {
    NotStarted,
    /// An attempt was requested and its result has not been reported yet.
    Attempting,
    Running,
    Waiting {
        retry_at: Timestamp,
    },
    Stopped,
    /// The processor was lost: nothing can start again.
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MonitorPhase {
    /// The voice path is not running, so there is nothing to monitor.
    Off,
    Attempting,
    Running,
    Backoff {
        retry_at: Timestamp,
    },
    /// No monitor device; waits for a device notification.
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CablePhase {
    /// Exclusive mode, or not running: nothing to retry.
    Settled,
    /// Running in the shared fallback; exclusive mode is retried at `retry_at`.
    Fallback { retry_at: Timestamp },
    /// An exclusive retry is in progress.
    Retrying,
}

/// What the supervisor learned; the machine reacts to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// Begin: the first start attempt.
    Start,
    /// Time passed: fire whatever is due.
    Tick,
    /// Windows reported a device change (raw, possibly one of a burst).
    DeviceNotification,
    /// Result of [`Action::EvaluateDevices`].
    DevicesEvaluated(DeviceDelta),
    /// A session is running.
    VoiceStarted { cable_fallback: bool },
    /// A start attempt failed (device missing or could not be opened).
    VoiceStartFailed(ReconnectReason),
    /// The running session ended on its own and was torn down.
    VoiceFailed(ReconnectReason),
    /// The processor did not come back from a session.
    ProcessorLost,
    /// Result of [`Action::RetryExclusiveCable`]; `still_fallback` when exclusive was not obtained.
    CableRetryDone { still_fallback: bool },
    /// [`Action::RetryExclusiveCable`] was postponed (the voice is audible); check again soon.
    CableRetryDeferred,
    /// The monitor path is running (its stream opens lazily while monitoring is on).
    MonitorStarted,
    /// There is no monitor device to start on.
    MonitorUnavailable(MonitorUnavailableReason),
    /// The monitor path failed while running or could not be started.
    MonitorFailed(MonitorUnavailableReason),
    /// The engine is stopping.
    Stop,
}

/// What the supervisor must do. Executed in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Resolve devices and start a session.
    StartVoice,
    /// Tear the running session down and start a new one (devices changed).
    RestartVoice,
    /// Try to take the cable back into exclusive mode; only the cable path restarts.
    RetryExclusiveCable,
    /// Resolve the monitor device and start the monitor path.
    StartMonitor,
    /// Stop the monitor path only.
    StopMonitor,
    /// List the devices and compare them with the running session.
    EvaluateDevices,
    Emit(MachineEvent),
    /// Tear everything down and end the supervisor.
    Shutdown,
}

/// Notifications for the caller, produced on state changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineEvent {
    Reconnecting(ReconnectReason),
    Reconnected,
    MonitorUnavailable(MonitorUnavailableReason),
    MonitorRestored,
    DevicesChanged,
    CableRestoredToExclusive,
}

#[derive(Debug)]
pub struct Machine {
    voice: VoicePhase,
    monitor: MonitorPhase,
    cable: CablePhase,
    voice_backoff: Backoff,
    monitor_backoff: Backoff,
    debounce: Debounce,
    /// `Reconnecting` was announced and `Reconnected` has not followed yet.
    reconnecting: bool,
    reason: Option<ReconnectReason>,
    monitor_announced_unavailable: bool,
    reconnections: u64,
    /// Wait before the next exclusive-mode retry; doubles after each failed one.
    cable_retry_period: Duration,
}

impl Machine {
    pub fn new() -> Self {
        Self {
            voice: VoicePhase::NotStarted,
            monitor: MonitorPhase::Off,
            cable: CablePhase::Settled,
            voice_backoff: Backoff::new(),
            monitor_backoff: Backoff::new(),
            debounce: Debounce::default(),
            reconnecting: false,
            reason: None,
            monitor_announced_unavailable: false,
            reconnections: 0,
            cable_retry_period: EXCLUSIVE_RETRY_PERIOD,
        }
    }

    // --- views -------------------------------------------------------------------------------

    pub fn engine_state(&self) -> EngineState {
        match self.voice {
            VoicePhase::NotStarted => EngineState::Starting,
            VoicePhase::Attempting if self.reconnecting => EngineState::Reconnecting,
            VoicePhase::Attempting => EngineState::Starting,
            VoicePhase::Running => EngineState::Running,
            VoicePhase::Waiting { .. } => EngineState::Reconnecting,
            VoicePhase::Stopped => EngineState::Stopped,
            VoicePhase::Lost => EngineState::Failed,
        }
    }

    pub fn monitor_availability(&self) -> MonitorAvailability {
        match self.monitor {
            MonitorPhase::Attempting | MonitorPhase::Running => MonitorAvailability::Available,
            MonitorPhase::Backoff { .. } => MonitorAvailability::Recovering,
            MonitorPhase::Off | MonitorPhase::Unavailable => MonitorAvailability::Unavailable,
        }
    }

    /// Why the voice path is down, while it is.
    pub fn reconnect_reason(&self) -> Option<&ReconnectReason> {
        self.reason.as_ref()
    }

    pub fn reconnections(&self) -> u64 {
        self.reconnections
    }

    pub fn voice_running(&self) -> bool {
        self.voice == VoicePhase::Running
    }

    /// True once nothing more will happen (stopped, or the processor was lost).
    pub fn is_terminal(&self) -> bool {
        matches!(self.voice, VoicePhase::Stopped | VoicePhase::Lost)
    }

    /// The earliest time at which [`Input::Tick`] has something to do.
    pub fn next_deadline(&self) -> Option<Timestamp> {
        if self.is_terminal() {
            return None;
        }
        let voice = match self.voice {
            VoicePhase::Waiting { retry_at } => Some(retry_at),
            _ => None,
        };
        let running = self.voice == VoicePhase::Running;
        let monitor = match self.monitor {
            MonitorPhase::Backoff { retry_at } if running => Some(retry_at),
            _ => None,
        };
        let cable = match self.cable {
            CablePhase::Fallback { retry_at } if running => Some(retry_at),
            _ => None,
        };
        [voice, monitor, cable, self.debounce.deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    // --- transitions -------------------------------------------------------------------------

    pub fn handle(&mut self, now: Timestamp, input: Input) -> Vec<Action> {
        if self.voice == VoicePhase::Stopped
            || (self.voice == VoicePhase::Lost && input != Input::Stop)
        {
            return Vec::new();
        }
        match input {
            Input::Start => self.on_start(),
            Input::Tick => self.on_tick(now),
            Input::DeviceNotification => {
                self.debounce.notify(now);
                Vec::new()
            }
            Input::DevicesEvaluated(delta) => self.on_devices_evaluated(now, delta),
            Input::VoiceStarted { cable_fallback } => self.on_voice_started(now, cable_fallback),
            Input::VoiceStartFailed(reason) | Input::VoiceFailed(reason) => {
                self.on_voice_down(now, reason)
            }
            Input::ProcessorLost => self.on_processor_lost(),
            Input::CableRetryDone { still_fallback } => {
                self.on_cable_retry_done(now, still_fallback)
            }
            Input::CableRetryDeferred => self.on_cable_retry_deferred(now),
            Input::MonitorStarted => self.on_monitor_started(),
            Input::MonitorUnavailable(reason) => self.on_monitor_unavailable(reason),
            Input::MonitorFailed(reason) => self.on_monitor_failed(now, reason),
            Input::Stop => self.on_stop(),
        }
    }

    fn on_start(&mut self) -> Vec<Action> {
        if self.voice != VoicePhase::NotStarted {
            return Vec::new();
        }
        self.voice = VoicePhase::Attempting;
        vec![Action::StartVoice]
    }

    fn on_tick(&mut self, now: Timestamp) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.debounce.take_if_due(now) {
            // The evaluation also retries a waiting voice path, so the timer must not.
            actions.push(Action::Emit(MachineEvent::DevicesChanged));
            actions.push(Action::EvaluateDevices);
        } else if let VoicePhase::Waiting { retry_at } = self.voice
            && now >= retry_at
        {
            self.voice = VoicePhase::Attempting;
            actions.push(Action::StartVoice);
        }
        if self.voice == VoicePhase::Running {
            actions.extend(self.due_running_timers(now));
        }
        actions
    }

    /// Timers that only run while a session is up: monitor backoff and exclusive-mode retry.
    fn due_running_timers(&mut self, now: Timestamp) -> Vec<Action> {
        let mut actions = Vec::new();
        if let MonitorPhase::Backoff { retry_at } = self.monitor
            && now >= retry_at
        {
            self.monitor = MonitorPhase::Attempting;
            actions.push(Action::StartMonitor);
        }
        if let CablePhase::Fallback { retry_at } = self.cable
            && now >= retry_at
        {
            self.cable = CablePhase::Retrying;
            actions.push(Action::RetryExclusiveCable);
        }
        actions
    }

    fn on_devices_evaluated(&mut self, _now: Timestamp, delta: DeviceDelta) -> Vec<Action> {
        match self.voice {
            // A device may be back: try right now instead of waiting for the backoff.
            VoicePhase::Waiting { .. } => {
                self.voice = VoicePhase::Attempting;
                vec![Action::StartVoice]
            }
            VoicePhase::Running if delta.voice_stale => self.restart_voice_for_devices(),
            VoicePhase::Running => self.reevaluate_running_paths(delta),
            _ => Vec::new(),
        }
    }

    /// A better capture or cable device exists: restart the session on it.
    fn restart_voice_for_devices(&mut self) -> Vec<Action> {
        self.voice = VoicePhase::Attempting;
        self.monitor = MonitorPhase::Off;
        self.cable = CablePhase::Settled;
        self.reconnecting = true;
        let reason = ReconnectReason::DevicesChanged;
        self.reason = Some(reason.clone());
        vec![
            Action::Emit(MachineEvent::Reconnecting(reason)),
            Action::RestartVoice,
        ]
    }

    /// The voice devices are fine: retry what was waiting for a device change.
    fn reevaluate_running_paths(&mut self, delta: DeviceDelta) -> Vec<Action> {
        let mut actions = Vec::new();
        if matches!(self.cable, CablePhase::Fallback { .. }) {
            self.cable = CablePhase::Retrying;
            actions.push(Action::RetryExclusiveCable);
        }
        match self.monitor {
            MonitorPhase::Backoff { .. } | MonitorPhase::Unavailable => {
                self.monitor = MonitorPhase::Attempting;
                actions.push(Action::StartMonitor);
            }
            MonitorPhase::Running if delta.monitor_stale => {
                self.monitor = MonitorPhase::Attempting;
                actions.push(Action::StopMonitor);
                actions.push(Action::StartMonitor);
            }
            _ => {}
        }
        actions
    }

    fn on_voice_started(&mut self, now: Timestamp, cable_fallback: bool) -> Vec<Action> {
        if self.voice != VoicePhase::Attempting {
            return Vec::new();
        }
        self.voice = VoicePhase::Running;
        self.voice_backoff.reset();
        self.cable_retry_period = EXCLUSIVE_RETRY_PERIOD;
        self.cable = if cable_fallback {
            CablePhase::Fallback {
                retry_at: now + EXCLUSIVE_RETRY_PERIOD,
            }
        } else {
            CablePhase::Settled
        };
        let mut actions = Vec::new();
        if self.reconnecting {
            self.reconnecting = false;
            self.reason = None;
            self.reconnections += 1;
            actions.push(Action::Emit(MachineEvent::Reconnected));
        }
        self.monitor = MonitorPhase::Attempting;
        actions.push(Action::StartMonitor);
        actions
    }

    /// A start attempt failed or the running session ended: wait, then try again.
    fn on_voice_down(&mut self, now: Timestamp, reason: ReconnectReason) -> Vec<Action> {
        if !matches!(self.voice, VoicePhase::Attempting | VoicePhase::Running) {
            return Vec::new();
        }
        self.voice = VoicePhase::Waiting {
            retry_at: now + self.voice_backoff.take(),
        };
        self.monitor = MonitorPhase::Off;
        self.cable = CablePhase::Settled;
        let announce = !self.reconnecting || self.reason.as_ref() != Some(&reason);
        self.reconnecting = true;
        self.reason = Some(reason.clone());
        if announce {
            return vec![Action::Emit(MachineEvent::Reconnecting(reason))];
        }
        Vec::new()
    }

    fn on_processor_lost(&mut self) -> Vec<Action> {
        self.voice = VoicePhase::Lost;
        self.monitor = MonitorPhase::Off;
        self.cable = CablePhase::Settled;
        Vec::new()
    }

    fn on_cable_retry_done(&mut self, now: Timestamp, still_fallback: bool) -> Vec<Action> {
        if self.cable != CablePhase::Retrying {
            return Vec::new();
        }
        if still_fallback {
            self.cable_retry_period = (self.cable_retry_period * 2).min(EXCLUSIVE_RETRY_MAX_PERIOD);
            self.cable = CablePhase::Fallback {
                retry_at: now + self.cable_retry_period,
            };
            return Vec::new();
        }
        self.cable_retry_period = EXCLUSIVE_RETRY_PERIOD;
        self.cable = CablePhase::Settled;
        vec![Action::Emit(MachineEvent::CableRestoredToExclusive)]
    }

    fn on_cable_retry_deferred(&mut self, now: Timestamp) -> Vec<Action> {
        if self.cable == CablePhase::Retrying {
            self.cable = CablePhase::Fallback {
                retry_at: now + CABLE_QUIET_RECHECK,
            };
        }
        Vec::new()
    }

    fn on_monitor_started(&mut self) -> Vec<Action> {
        if self.monitor != MonitorPhase::Attempting {
            return Vec::new();
        }
        self.monitor = MonitorPhase::Running;
        self.monitor_backoff.reset();
        if self.monitor_announced_unavailable {
            self.monitor_announced_unavailable = false;
            return vec![Action::Emit(MachineEvent::MonitorRestored)];
        }
        Vec::new()
    }

    fn on_monitor_unavailable(&mut self, reason: MonitorUnavailableReason) -> Vec<Action> {
        if self.voice != VoicePhase::Running {
            return Vec::new();
        }
        self.monitor = MonitorPhase::Unavailable;
        self.announce_monitor_unavailable(reason)
    }

    fn on_monitor_failed(
        &mut self,
        now: Timestamp,
        reason: MonitorUnavailableReason,
    ) -> Vec<Action> {
        if self.voice != VoicePhase::Running {
            return Vec::new();
        }
        self.monitor = MonitorPhase::Backoff {
            retry_at: now + self.monitor_backoff.take(),
        };
        self.announce_monitor_unavailable(reason)
    }

    fn announce_monitor_unavailable(&mut self, reason: MonitorUnavailableReason) -> Vec<Action> {
        if self.monitor_announced_unavailable {
            return Vec::new();
        }
        self.monitor_announced_unavailable = true;
        vec![Action::Emit(MachineEvent::MonitorUnavailable(reason))]
    }

    fn on_stop(&mut self) -> Vec<Action> {
        self.voice = VoicePhase::Stopped;
        self.monitor = MonitorPhase::Off;
        self.cable = CablePhase::Settled;
        vec![Action::Shutdown]
    }
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::DeviceDelta;
    use crate::status::StreamRole;

    const MS: fn(u64) -> Duration = Duration::from_millis;
    const SECOND: Duration = Duration::from_secs(1);

    fn missing() -> ReconnectReason {
        ReconnectReason::DeviceMissing {
            detail: "no capture device".to_owned(),
        }
    }

    fn lost() -> ReconnectReason {
        ReconnectReason::DeviceLost {
            stream: StreamRole::Capture,
            hresult: 0x8889_0004,
        }
    }

    fn monitor_failure() -> MonitorUnavailableReason {
        MonitorUnavailableReason::DeviceFailed {
            hresult: Some(0x8889_0004),
            description: "unplugged".to_owned(),
        }
    }

    fn stale_voice() -> DeviceDelta {
        DeviceDelta {
            voice_stale: true,
            monitor_stale: false,
        }
    }

    fn stale_monitor() -> DeviceDelta {
        DeviceDelta {
            voice_stale: false,
            monitor_stale: true,
        }
    }

    /// A machine with a running session (exclusive cable) and a running monitor path.
    fn running_machine() -> Machine {
        let mut machine = Machine::new();
        assert_eq!(
            machine.handle(Duration::ZERO, Input::Start),
            [Action::StartVoice]
        );
        machine.handle(
            Duration::ZERO,
            Input::VoiceStarted {
                cable_fallback: false,
            },
        );
        machine.handle(Duration::ZERO, Input::MonitorStarted);
        machine
    }

    fn running_with_fallback(now: Timestamp) -> Machine {
        let mut machine = Machine::new();
        machine.handle(now, Input::Start);
        machine.handle(
            now,
            Input::VoiceStarted {
                cable_fallback: true,
            },
        );
        machine.handle(now, Input::MonitorStarted);
        machine
    }

    fn has_voice_action(actions: &[Action]) -> bool {
        actions
            .iter()
            .any(|action| matches!(action, Action::StartVoice | Action::RestartVoice))
    }

    // --- backoff -----------------------------------------------------------------------------

    #[test]
    fn backoff_doubles_up_to_its_bound() {
        let mut backoff = Backoff::new();
        let waits: Vec<_> = (0..6).map(|_| backoff.take()).collect();
        assert_eq!(
            waits,
            [
                MS(500),
                MS(1_000),
                MS(2_000),
                MS(4_000),
                MS(5_000),
                MS(5_000)
            ]
        );
    }

    #[test]
    fn backoff_restarts_from_the_beginning_after_a_reset() {
        let mut backoff = Backoff::new();
        backoff.take();
        backoff.take();
        backoff.reset();
        assert_eq!(backoff.take(), BACKOFF_INITIAL);
    }

    // --- voice path --------------------------------------------------------------------------

    #[test]
    fn start_requests_the_first_attempt_once() {
        let mut machine = Machine::new();
        assert_eq!(machine.engine_state(), EngineState::Starting);
        assert_eq!(
            machine.handle(Duration::ZERO, Input::Start),
            [Action::StartVoice]
        );
        assert!(machine.handle(Duration::ZERO, Input::Start).is_empty());
    }

    #[test]
    fn a_first_attempt_that_succeeds_is_not_a_reconnection() {
        let mut machine = Machine::new();
        machine.handle(Duration::ZERO, Input::Start);
        let actions = machine.handle(
            Duration::ZERO,
            Input::VoiceStarted {
                cable_fallback: false,
            },
        );
        assert_eq!(actions, [Action::StartMonitor]);
        assert_eq!(machine.engine_state(), EngineState::Running);
        assert_eq!(machine.reconnections(), 0);
    }

    #[test]
    fn a_failed_first_attempt_enters_reconnecting_with_the_reason() {
        let mut machine = Machine::new();
        machine.handle(Duration::ZERO, Input::Start);
        let actions = machine.handle(Duration::ZERO, Input::VoiceStartFailed(missing()));
        assert_eq!(
            actions,
            [Action::Emit(MachineEvent::Reconnecting(missing()))]
        );
        assert_eq!(machine.engine_state(), EngineState::Reconnecting);
        assert_eq!(machine.reconnect_reason(), Some(&missing()));
        assert_eq!(machine.next_deadline(), Some(BACKOFF_INITIAL));
    }

    #[test]
    fn retries_follow_the_backoff_and_grow_until_the_bound() {
        let mut machine = Machine::new();
        machine.handle(Duration::ZERO, Input::Start);
        let mut now = Duration::ZERO;
        machine.handle(now, Input::VoiceStartFailed(missing()));
        let mut observed = Vec::new();
        for _ in 0..6 {
            let deadline = machine.next_deadline().unwrap();
            observed.push(deadline - now);
            // Nothing happens a millisecond early.
            assert!(machine.handle(deadline - MS(1), Input::Tick).is_empty());
            now = deadline;
            assert_eq!(machine.handle(now, Input::Tick), [Action::StartVoice]);
            machine.handle(now, Input::VoiceStartFailed(missing()));
        }
        assert_eq!(
            observed,
            [
                MS(500),
                MS(1_000),
                MS(2_000),
                MS(4_000),
                MS(5_000),
                MS(5_000)
            ]
        );
    }

    #[test]
    fn the_same_failure_is_announced_once_but_a_new_reason_is_announced_again() {
        let mut machine = Machine::new();
        machine.handle(Duration::ZERO, Input::Start);
        machine.handle(Duration::ZERO, Input::VoiceStartFailed(missing()));
        machine.handle(BACKOFF_INITIAL, Input::Tick);
        assert!(
            machine
                .handle(BACKOFF_INITIAL, Input::VoiceStartFailed(missing()))
                .is_empty()
        );
        machine.handle(BACKOFF_INITIAL + SECOND, Input::Tick);
        let open_failed = ReconnectReason::OpenFailed {
            hresult: None,
            description: "busy".to_owned(),
        };
        assert_eq!(
            machine.handle(
                BACKOFF_INITIAL + SECOND,
                Input::VoiceStartFailed(open_failed.clone())
            ),
            [Action::Emit(MachineEvent::Reconnecting(open_failed))]
        );
    }

    #[test]
    fn success_after_failures_reports_reconnected_counts_it_and_resets_the_backoff() {
        let mut machine = Machine::new();
        machine.handle(Duration::ZERO, Input::Start);
        machine.handle(Duration::ZERO, Input::VoiceStartFailed(missing()));
        machine.handle(MS(500), Input::Tick);
        machine.handle(MS(500), Input::VoiceStartFailed(missing()));
        machine.handle(MS(1_500), Input::Tick);
        let actions = machine.handle(
            MS(1_500),
            Input::VoiceStarted {
                cable_fallback: false,
            },
        );
        assert_eq!(
            actions,
            [
                Action::Emit(MachineEvent::Reconnected),
                Action::StartMonitor
            ]
        );
        assert_eq!(machine.engine_state(), EngineState::Running);
        assert_eq!(machine.reconnections(), 1);
        assert!(machine.reconnect_reason().is_none());

        // The next loss starts from the initial wait again.
        machine.handle(MS(10_000), Input::VoiceFailed(lost()));
        assert_eq!(machine.next_deadline(), Some(MS(10_000) + BACKOFF_INITIAL));
    }

    #[test]
    fn a_running_session_that_ends_waits_for_the_backoff() {
        let mut machine = running_machine();
        let actions = machine.handle(MS(100), Input::VoiceFailed(lost()));
        assert_eq!(actions, [Action::Emit(MachineEvent::Reconnecting(lost()))]);
        assert_eq!(machine.engine_state(), EngineState::Reconnecting);
        assert_eq!(
            machine.monitor_availability(),
            MonitorAvailability::Unavailable
        );
        assert!(machine.handle(MS(599), Input::Tick).is_empty());
        assert_eq!(machine.handle(MS(600), Input::Tick), [Action::StartVoice]);
    }

    #[test]
    fn a_notification_triggers_an_immediate_retry_once_the_burst_settles() {
        let mut machine = Machine::new();
        machine.handle(Duration::ZERO, Input::Start);
        machine.handle(Duration::ZERO, Input::VoiceStartFailed(missing()));
        // Five notifications within 100 ms, long before the 500 ms backoff is due.
        for offset in [10, 30, 50, 80, 100] {
            assert!(
                machine
                    .handle(MS(offset), Input::DeviceNotification)
                    .is_empty()
            );
        }
        assert_eq!(machine.next_deadline(), Some(MS(100) + DEBOUNCE_QUIET));
        assert!(machine.handle(MS(349), Input::Tick).is_empty());
        let actions = machine.handle(MS(350), Input::Tick);
        assert_eq!(
            actions,
            [
                Action::Emit(MachineEvent::DevicesChanged),
                Action::EvaluateDevices
            ]
        );
        // The evaluation of a waiting engine is an immediate start attempt.
        assert_eq!(
            machine.handle(MS(350), Input::DevicesEvaluated(DeviceDelta::default())),
            [Action::StartVoice]
        );
        assert_eq!(machine.engine_state(), EngineState::Reconnecting);
    }

    #[test]
    fn a_failed_notification_attempt_keeps_growing_the_backoff() {
        let mut machine = Machine::new();
        machine.handle(Duration::ZERO, Input::Start);
        machine.handle(Duration::ZERO, Input::VoiceStartFailed(missing()));
        machine.handle(MS(10), Input::DeviceNotification);
        machine.handle(MS(260), Input::Tick);
        machine.handle(MS(260), Input::DevicesEvaluated(DeviceDelta::default()));
        machine.handle(MS(260), Input::VoiceStartFailed(missing()));
        // Second step of the backoff, measured from the failed attempt.
        assert_eq!(machine.next_deadline(), Some(MS(260) + MS(1_000)));
    }

    #[test]
    fn notifications_are_debounced_into_one_decision() {
        let mut machine = running_machine();
        let mut fired = 0;
        let mut now = Duration::ZERO;
        // A burst of 10 notifications 20 ms apart, then silence; tick every 25 ms.
        for index in 0..10 {
            machine.handle(MS(index * 20), Input::DeviceNotification);
        }
        while now < SECOND {
            now += MS(25);
            fired += machine
                .handle(now, Input::Tick)
                .iter()
                .filter(|action| matches!(action, Action::EvaluateDevices))
                .count();
        }
        assert_eq!(fired, 1);
    }

    #[test]
    fn a_burst_that_never_goes_quiet_is_acted_upon_after_the_maximum_wait() {
        let mut machine = running_machine();
        // One notification every 100 ms, forever: the quiet period never elapses.
        for index in 0..=10 {
            machine.handle(MS(index * 100), Input::DeviceNotification);
        }
        assert_eq!(machine.next_deadline(), Some(DEBOUNCE_MAX_WAIT));
        let actions = machine.handle(DEBOUNCE_MAX_WAIT, Input::Tick);
        assert!(actions.contains(&Action::EvaluateDevices));
        // The next burst starts fresh.
        assert_eq!(machine.next_deadline(), None);
    }

    #[test]
    fn a_notification_while_everything_is_in_place_changes_nothing() {
        let mut machine = running_machine();
        machine.handle(MS(10), Input::DeviceNotification);
        let actions = machine.handle(MS(300), Input::Tick);
        assert_eq!(
            actions,
            [
                Action::Emit(MachineEvent::DevicesChanged),
                Action::EvaluateDevices
            ]
        );
        let after = machine.handle(MS(300), Input::DevicesEvaluated(DeviceDelta::default()));
        assert!(after.is_empty());
        assert_eq!(machine.engine_state(), EngineState::Running);
    }

    #[test]
    fn a_better_device_restarts_the_voice_session_as_a_planned_reconnection() {
        let mut machine = running_machine();
        let actions = machine.handle(MS(500), Input::DevicesEvaluated(stale_voice()));
        assert_eq!(
            actions,
            [
                Action::Emit(MachineEvent::Reconnecting(ReconnectReason::DevicesChanged)),
                Action::RestartVoice
            ]
        );
        assert_eq!(machine.engine_state(), EngineState::Reconnecting);
        let started = machine.handle(
            MS(520),
            Input::VoiceStarted {
                cable_fallback: false,
            },
        );
        assert_eq!(
            started,
            [
                Action::Emit(MachineEvent::Reconnected),
                Action::StartMonitor
            ]
        );
        assert_eq!(machine.reconnections(), 1);
    }

    #[test]
    fn a_failed_planned_restart_falls_back_to_the_backoff() {
        let mut machine = running_machine();
        machine.handle(MS(500), Input::DevicesEvaluated(stale_voice()));
        machine.handle(MS(520), Input::VoiceStartFailed(missing()));
        assert_eq!(machine.engine_state(), EngineState::Reconnecting);
        assert_eq!(machine.next_deadline(), Some(MS(520) + BACKOFF_INITIAL));
    }

    // --- monitor path ------------------------------------------------------------------------

    #[test]
    fn a_monitor_failure_never_touches_the_voice_path() {
        let mut machine = running_machine();
        let actions = machine.handle(MS(100), Input::MonitorFailed(monitor_failure()));
        assert_eq!(
            actions,
            [Action::Emit(MachineEvent::MonitorUnavailable(
                monitor_failure()
            ))]
        );
        assert!(!has_voice_action(&actions));
        assert_eq!(machine.engine_state(), EngineState::Running);
        assert_eq!(machine.reconnections(), 0);
        assert_eq!(
            machine.monitor_availability(),
            MonitorAvailability::Recovering
        );

        // The retry only restarts the monitor.
        let retry = machine.handle(MS(600), Input::Tick);
        assert_eq!(retry, [Action::StartMonitor]);
        assert_eq!(machine.engine_state(), EngineState::Running);
    }

    #[test]
    fn the_monitor_backoff_grows_and_resets_when_it_runs_again() {
        let mut machine = running_machine();
        machine.handle(Duration::ZERO, Input::MonitorFailed(monitor_failure()));
        machine.handle(MS(500), Input::Tick);
        machine.handle(MS(500), Input::MonitorFailed(monitor_failure()));
        assert_eq!(machine.next_deadline(), Some(MS(500) + MS(1_000)));
        machine.handle(MS(1_500), Input::Tick);
        let restored = machine.handle(MS(1_500), Input::MonitorStarted);
        assert_eq!(restored, [Action::Emit(MachineEvent::MonitorRestored)]);
        assert_eq!(
            machine.monitor_availability(),
            MonitorAvailability::Available
        );
        machine.handle(MS(9_000), Input::MonitorFailed(monitor_failure()));
        assert_eq!(machine.next_deadline(), Some(MS(9_000) + BACKOFF_INITIAL));
    }

    #[test]
    fn monitor_unavailability_is_announced_once_until_it_is_restored() {
        let mut machine = running_machine();
        let first = machine.handle(MS(1), Input::MonitorFailed(monitor_failure()));
        assert_eq!(first.len(), 1);
        machine.handle(MS(501), Input::Tick);
        let again = machine.handle(MS(501), Input::MonitorFailed(monitor_failure()));
        assert!(again.is_empty());
    }

    #[test]
    fn without_a_monitor_device_the_monitor_waits_for_a_notification() {
        let mut machine = Machine::new();
        machine.handle(Duration::ZERO, Input::Start);
        machine.handle(
            Duration::ZERO,
            Input::VoiceStarted {
                cable_fallback: false,
            },
        );
        let actions = machine.handle(
            Duration::ZERO,
            Input::MonitorUnavailable(MonitorUnavailableReason::NoDevice),
        );
        assert_eq!(
            actions,
            [Action::Emit(MachineEvent::MonitorUnavailable(
                MonitorUnavailableReason::NoDevice
            ))]
        );
        assert_eq!(
            machine.monitor_availability(),
            MonitorAvailability::Unavailable
        );
        // No timer: a missing device is only retried when a device shows up.
        assert_eq!(machine.next_deadline(), None);
        assert!(machine.handle(SECOND * 60, Input::Tick).is_empty());

        machine.handle(SECOND * 61, Input::DeviceNotification);
        machine.handle(SECOND * 62, Input::Tick);
        let evaluated =
            machine.handle(SECOND * 62, Input::DevicesEvaluated(DeviceDelta::default()));
        assert_eq!(evaluated, [Action::StartMonitor]);
        let restored = machine.handle(SECOND * 62, Input::MonitorStarted);
        assert_eq!(restored, [Action::Emit(MachineEvent::MonitorRestored)]);
    }

    #[test]
    fn a_failed_monitor_retries_immediately_on_a_device_notification() {
        let mut machine = running_machine();
        machine.handle(Duration::ZERO, Input::MonitorFailed(monitor_failure()));
        machine.handle(MS(10), Input::DeviceNotification);
        machine.handle(MS(260), Input::Tick);
        let actions = machine.handle(MS(260), Input::DevicesEvaluated(DeviceDelta::default()));
        assert_eq!(actions, [Action::StartMonitor]);
    }

    #[test]
    fn a_new_default_output_restarts_only_the_monitor_path() {
        let mut machine = running_machine();
        let actions = machine.handle(MS(300), Input::DevicesEvaluated(stale_monitor()));
        assert_eq!(actions, [Action::StopMonitor, Action::StartMonitor]);
        assert!(!has_voice_action(&actions));
        assert_eq!(machine.engine_state(), EngineState::Running);
    }

    #[test]
    fn the_monitor_restarts_with_the_voice_session() {
        let mut machine = running_machine();
        machine.handle(MS(10), Input::VoiceFailed(lost()));
        assert_eq!(
            machine.monitor_availability(),
            MonitorAvailability::Unavailable
        );
        machine.handle(MS(510), Input::Tick);
        let actions = machine.handle(
            MS(510),
            Input::VoiceStarted {
                cable_fallback: false,
            },
        );
        assert!(actions.contains(&Action::StartMonitor));
    }

    #[test]
    fn monitor_results_after_the_voice_path_went_down_are_ignored() {
        let mut machine = running_machine();
        machine.handle(MS(10), Input::VoiceFailed(lost()));
        assert!(
            machine
                .handle(MS(11), Input::MonitorFailed(monitor_failure()))
                .is_empty()
        );
        assert!(machine.handle(MS(12), Input::MonitorStarted).is_empty());
    }

    // --- exclusive-mode retry ----------------------------------------------------------------

    #[test]
    fn the_shared_fallback_retries_exclusive_mode_periodically() {
        let mut machine = running_with_fallback(Duration::ZERO);
        assert_eq!(machine.next_deadline(), Some(EXCLUSIVE_RETRY_PERIOD));
        assert!(machine.handle(MS(9_999), Input::Tick).is_empty());
        assert_eq!(
            machine.handle(EXCLUSIVE_RETRY_PERIOD, Input::Tick),
            [Action::RetryExclusiveCable]
        );
        // Still taken by someone else: try again after a doubled period, voice untouched.
        let after = machine.handle(
            EXCLUSIVE_RETRY_PERIOD,
            Input::CableRetryDone {
                still_fallback: true,
            },
        );
        assert!(after.is_empty());
        assert_eq!(machine.next_deadline(), Some(EXCLUSIVE_RETRY_PERIOD * 3));
        assert_eq!(machine.engine_state(), EngineState::Running);
    }

    #[test]
    fn switching_back_to_exclusive_stops_the_retries_and_announces_it() {
        let mut machine = running_with_fallback(Duration::ZERO);
        machine.handle(EXCLUSIVE_RETRY_PERIOD, Input::Tick);
        let actions = machine.handle(
            EXCLUSIVE_RETRY_PERIOD,
            Input::CableRetryDone {
                still_fallback: false,
            },
        );
        assert_eq!(
            actions,
            [Action::Emit(MachineEvent::CableRestoredToExclusive)]
        );
        assert_eq!(machine.next_deadline(), None);
        assert!(machine.handle(SECOND * 100, Input::Tick).is_empty());
    }

    #[test]
    fn a_device_notification_triggers_an_immediate_exclusive_retry() {
        let mut machine = running_with_fallback(Duration::ZERO);
        machine.handle(MS(100), Input::DeviceNotification);
        machine.handle(MS(350), Input::Tick);
        let actions = machine.handle(MS(350), Input::DevicesEvaluated(DeviceDelta::default()));
        assert_eq!(actions, [Action::RetryExclusiveCable]);
    }

    #[test]
    fn an_exclusive_cable_never_schedules_retries() {
        let machine = running_machine();
        assert_eq!(machine.next_deadline(), None);
    }

    #[test]
    fn a_new_session_in_fallback_restarts_the_retry_period() {
        let mut machine = running_with_fallback(Duration::ZERO);
        machine.handle(SECOND * 3, Input::VoiceFailed(lost()));
        machine.handle(SECOND * 4, Input::Tick);
        machine.handle(
            SECOND * 4,
            Input::VoiceStarted {
                cable_fallback: true,
            },
        );
        assert_eq!(
            machine.next_deadline(),
            Some(SECOND * 4 + EXCLUSIVE_RETRY_PERIOD)
        );
    }

    // --- stop and failure --------------------------------------------------------------------

    #[test]
    fn stopping_while_reconnecting_shuts_down_and_never_retries() {
        let mut machine = Machine::new();
        machine.handle(Duration::ZERO, Input::Start);
        machine.handle(Duration::ZERO, Input::VoiceStartFailed(missing()));
        assert_eq!(machine.handle(MS(100), Input::Stop), [Action::Shutdown]);
        assert_eq!(machine.engine_state(), EngineState::Stopped);
        assert_eq!(machine.next_deadline(), None);
        assert!(machine.handle(SECOND * 10, Input::Tick).is_empty());
        assert!(
            machine
                .handle(SECOND * 10, Input::DevicesEvaluated(stale_voice()))
                .is_empty()
        );
        assert!(machine.handle(SECOND * 10, Input::Stop).is_empty());
    }

    #[test]
    fn stopping_a_running_engine_shuts_down() {
        let mut machine = running_machine();
        assert_eq!(machine.handle(MS(5), Input::Stop), [Action::Shutdown]);
        assert!(machine.is_terminal());
    }

    #[test]
    fn a_lost_processor_is_the_only_failure_and_it_is_final() {
        let mut machine = running_machine();
        assert!(machine.handle(MS(5), Input::ProcessorLost).is_empty());
        assert_eq!(machine.engine_state(), EngineState::Failed);
        assert!(machine.is_terminal());
        assert!(machine.handle(SECOND, Input::Tick).is_empty());
        assert_eq!(machine.next_deadline(), None);
        // The engine can still be stopped to release its resources.
        assert_eq!(machine.handle(SECOND, Input::Stop), [Action::Shutdown]);
        assert_eq!(machine.engine_state(), EngineState::Stopped);
    }

    #[test]
    fn late_results_do_not_resurrect_a_stopped_machine() {
        let mut machine = Machine::new();
        machine.handle(Duration::ZERO, Input::Start);
        machine.handle(MS(1), Input::Stop);
        assert!(
            machine
                .handle(
                    MS(2),
                    Input::VoiceStarted {
                        cable_fallback: false
                    }
                )
                .is_empty()
        );
        assert_eq!(machine.engine_state(), EngineState::Stopped);
    }
}
