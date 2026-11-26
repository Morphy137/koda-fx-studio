//! End-to-end tests of the supervisor against a fake backend: no hardware, a fake clock.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use super::Wake;
use super::backend::StreamFault;
use super::core::Supervisor;
use super::fake::{
    CountingProcessor, FAKE_CAPTURE_PERIOD_FRAMES, FAKE_EXCLUSIVE_FAILURE, FakeBackend, FakeWorld,
    ProcessorCounters,
};
use super::machine::Timestamp;
use crate::config::EngineConfig;
use crate::devices::test_support::{device, owner_machine, without};
use crate::devices::{DeviceFlow, DeviceInfo};
use crate::events::{DEVICE_INVALIDATED_HRESULT, EngineEvent};
use crate::published::Published;
use crate::shared::SharedState;
use crate::status::{
    EngineState, MonitorAvailability, MonitorUnavailableReason, ReconnectReason, StreamRole,
};

const STEP: Duration = Duration::from_millis(25);
const PROCESSOR_ID: u32 = 7;

struct Rig {
    supervisor: Supervisor<FakeBackend>,
    world: FakeWorld,
    events: Receiver<EngineEvent>,
    counters: Arc<ProcessorCounters>,
    shared: Arc<SharedState>,
    published: Arc<Published>,
    now: Timestamp,
}

impl Rig {
    fn new(config: EngineConfig, devices: Vec<DeviceInfo>) -> Self {
        let world = FakeWorld::new(devices);
        Self::with_world(config, world)
    }

    fn with_world(config: EngineConfig, world: FakeWorld) -> Self {
        let counters = Arc::new(ProcessorCounters::default());
        let shared = Arc::new(SharedState::new(false, 0.0));
        let published = Arc::new(Published::default());
        let (sender, events) = mpsc::channel();
        let mut supervisor = Supervisor::new(
            world.backend(),
            config,
            Box::new(CountingProcessor::new(PROCESSOR_ID, Arc::clone(&counters))),
            Arc::clone(&shared),
            Arc::clone(&published),
            sender,
        );
        supervisor.start(Duration::ZERO);
        Self {
            supervisor,
            world,
            events,
            counters,
            shared,
            published,
            now: Duration::ZERO,
        }
    }

    fn automatic(devices: Vec<DeviceInfo>) -> Self {
        Self::new(EngineConfig::default(), devices)
    }

    fn run_for(&mut self, duration: Duration) {
        let end = self.now + duration;
        while self.now < end {
            self.now += STEP;
            self.supervisor.step(self.now, []);
        }
    }

    fn wake(&mut self, wake: Wake) {
        self.supervisor.step(self.now, [wake]);
    }

    /// A device notification, then enough time for the debounce and the follow-up.
    fn notify_and_settle(&mut self) {
        self.wake(Wake::DeviceChange);
        self.run_for(Duration::from_millis(400));
    }

    fn inject_voice_fault(&mut self, role: StreamRole, hresult: u32) {
        self.world.state().voice_fault = Some(StreamFault { role, hresult });
    }

    fn state(&self) -> EngineState {
        self.shared.engine_state()
    }

    fn events(&self) -> Vec<EngineEvent> {
        self.events.try_iter().collect()
    }

    fn running_capture(&self) -> Option<String> {
        self.world
            .state()
            .voice
            .as_ref()
            .map(|voice| voice.capture.id.clone())
    }

    fn running_monitor(&self) -> Option<String> {
        self.world
            .state()
            .monitor
            .as_ref()
            .map(|device| device.id.clone())
    }
}

fn captures_removed(devices: Vec<DeviceInfo>) -> Vec<DeviceInfo> {
    devices
        .into_iter()
        .filter(|entry| entry.flow != DeviceFlow::Capture)
        .collect()
}

fn has_event(events: &[EngineEvent], wanted: impl Fn(&EngineEvent) -> bool) -> bool {
    events.iter().any(wanted)
}

// --- start and device re-resolution ----------------------------------------------------------

#[test]
fn a_start_with_every_device_present_runs_at_once() {
    let rig = Rig::automatic(owner_machine());
    assert_eq!(rig.state(), EngineState::Running);
    assert_eq!(rig.running_capture().as_deref(), Some("cap-mic"));
    assert_eq!(rig.running_monitor().as_deref(), Some("ren-head"));
    assert_eq!(rig.shared.reconnections(), 0);
    assert!(rig.events().is_empty());
}

#[test]
fn a_start_without_devices_waits_and_connects_when_they_appear() {
    let mut rig = Rig::automatic(captures_removed(owner_machine()));
    assert_eq!(rig.state(), EngineState::Reconnecting);
    assert!(matches!(
        rig.published.snapshot().reconnect_reason,
        Some(ReconnectReason::DeviceMissing { .. })
    ));
    assert!(has_event(&rig.events(), |event| matches!(
        event,
        EngineEvent::Reconnecting {
            reason: ReconnectReason::DeviceMissing { .. }
        }
    )));

    rig.world.state().devices = owner_machine();
    rig.notify_and_settle();
    assert_eq!(rig.state(), EngineState::Running);
    assert_eq!(rig.shared.reconnections(), 1);
    let events = rig.events();
    assert!(has_event(&events, |event| *event == EngineEvent::DevicesChanged));
    assert!(has_event(&events, |event| *event == EngineEvent::Reconnected));
    assert!(rig.published.snapshot().reconnect_reason.is_none());
}

#[test]
fn without_a_notification_the_backoff_still_finds_the_device() {
    let mut rig = Rig::automatic(captures_removed(owner_machine()));
    rig.run_for(Duration::from_secs(8));
    assert_eq!(rig.state(), EngineState::Reconnecting);
    rig.world.state().devices = owner_machine();
    // The longest backoff is 5 s.
    rig.run_for(Duration::from_secs(6));
    assert_eq!(rig.state(), EngineState::Running);
}

#[test]
fn the_automatic_choice_moves_back_to_the_default_microphone_when_it_reappears() {
    let mut rig = Rig::automatic(without(owner_machine(), "cap-mic"));
    assert_eq!(rig.running_capture().as_deref(), Some("cap-web"));
    rig.events();

    rig.world.state().devices = owner_machine();
    rig.notify_and_settle();
    assert_eq!(rig.running_capture().as_deref(), Some("cap-mic"));
    assert_eq!(rig.world.state().voice_starts, 2);
    assert_eq!(rig.state(), EngineState::Running);
    assert!(has_event(&rig.events(), |event| matches!(
        event,
        EngineEvent::Reconnecting {
            reason: ReconnectReason::DevicesChanged
        }
    )));
}

#[test]
fn unplugging_the_default_microphone_falls_back_to_the_next_one_and_back() {
    let mut rig = Rig::automatic(owner_machine());
    rig.world.state().devices = without(owner_machine(), "cap-mic");
    rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_millis(100));
    assert_eq!(rig.state(), EngineState::Reconnecting);
    assert!(has_event(&rig.events(), |event| matches!(
        event,
        EngineEvent::DeviceLost {
            stream: StreamRole::Capture,
            ..
        }
    )));
    rig.notify_and_settle();
    assert_eq!(rig.running_capture().as_deref(), Some("cap-web"));

    rig.world.state().devices = owner_machine();
    rig.notify_and_settle();
    assert_eq!(rig.running_capture().as_deref(), Some("cap-mic"));
    assert_eq!(rig.state(), EngineState::Running);
}

#[test]
fn an_explicit_device_is_waited_for_and_never_replaced() {
    let config = EngineConfig {
        capture_device_id: Some("cap-mic".to_owned()),
        ..EngineConfig::default()
    };
    let mut rig = Rig::new(config, without(owner_machine(), "cap-mic"));
    rig.run_for(Duration::from_secs(12));
    // The default microphone is there, but it is not the one that was asked for.
    assert_eq!(rig.state(), EngineState::Reconnecting);
    assert_eq!(rig.world.state().voice_starts, 0);

    rig.world.state().devices = owner_machine();
    rig.notify_and_settle();
    assert_eq!(rig.state(), EngineState::Running);
    assert_eq!(rig.running_capture().as_deref(), Some("cap-mic"));
}

#[test]
fn a_failed_open_is_retried_and_counted_as_a_reconnection() {
    let world = FakeWorld::new(owner_machine());
    world.state().start_failures = 2;
    let mut rig = Rig::with_world(EngineConfig::default(), world);
    assert_eq!(rig.state(), EngineState::Reconnecting);
    rig.run_for(Duration::from_secs(4));
    assert_eq!(rig.state(), EngineState::Running);
    assert_eq!(rig.shared.reconnections(), 1);
    // The processor survived both failed opens and was prepared once, for the live session.
    assert_eq!(rig.counters.drops(), 0);
    assert_eq!(rig.counters.prepares(), 1);
    assert!(has_event(&rig.events(), |event| matches!(
        event,
        EngineEvent::Reconnecting {
            reason: ReconnectReason::OpenFailed { .. }
        }
    )));
}

// --- processor hand-back ---------------------------------------------------------------------

#[test]
fn the_same_processor_is_reset_and_prepared_again_for_every_session() {
    let mut rig = Rig::automatic(owner_machine());
    assert_eq!(rig.counters.prepares(), 1);
    assert_eq!(rig.counters.resets(), 0);

    for round in 1..=3u32 {
        rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
        rig.run_for(Duration::from_secs(2));
        assert_eq!(rig.state(), EngineState::Running);
        assert_eq!(rig.counters.prepares(), 1 + round);
        assert_eq!(rig.counters.resets(), round);
        assert_eq!(
            rig.counters.drops(),
            0,
            "the processor must never be dropped"
        );
    }
    assert_eq!(rig.shared.reconnections(), 3);
    assert_eq!(rig.world.state().voice_starts, 4);

    // Every session got a fresh spec for the capture period.
    let spec = rig.counters.last_spec.lock().unwrap().unwrap();
    assert_eq!(spec.channels, 1);
    assert_eq!(
        spec.max_block_frames,
        FAKE_CAPTURE_PERIOD_FRAMES as usize * 2
    );

    // All four sessions prepared the one instance the caller handed over.
    assert_eq!(
        *rig.counters.prepared_ids.lock().unwrap(),
        [PROCESSOR_ID; 4]
    );

    // Only the final stop releases the one instance.
    rig.wake(Wake::Stop);
    assert!(rig.supervisor.is_finished());
    assert_eq!(rig.counters.drops(), 1);
}

#[test]
fn the_processor_is_kept_while_no_session_can_start() {
    let mut rig = Rig::automatic(captures_removed(owner_machine()));
    rig.run_for(Duration::from_secs(20));
    assert_eq!(rig.counters.drops(), 0);
    assert_eq!(rig.counters.prepares(), 0);
}

#[test]
fn losing_the_processor_is_the_only_unrecoverable_failure() {
    let mut rig = Rig::automatic(owner_machine());
    rig.events();
    rig.world.state().lose_processor = true;
    rig.inject_voice_fault(StreamRole::Capture, 0x8000_4005);
    rig.run_for(Duration::from_millis(100));

    assert_eq!(rig.state(), EngineState::Failed);
    assert!(rig.published.snapshot().failure.is_some());
    assert!(has_event(&rig.events(), |event| matches!(
        event,
        EngineEvent::StreamError {
            stream: StreamRole::Capture,
            ..
        }
    )));
    // Nothing is retried, and the engine can still be stopped.
    rig.run_for(Duration::from_secs(10));
    assert_eq!(rig.world.state().voice_starts, 1);
    rig.wake(Wake::Stop);
    assert!(rig.supervisor.is_finished());
}

// --- failures of the voice path --------------------------------------------------------------

#[test]
fn a_cable_failure_restarts_the_whole_session() {
    let mut rig = Rig::automatic(owner_machine());
    rig.inject_voice_fault(StreamRole::Cable, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_secs(2));
    assert_eq!(rig.state(), EngineState::Running);
    assert_eq!(rig.world.state().voice_stops, 1);
    assert_eq!(rig.world.state().voice_starts, 2);
    assert_eq!(rig.shared.reconnections(), 1);
}

#[test]
fn a_stop_while_reconnecting_ends_cleanly_without_another_attempt() {
    let mut rig = Rig::automatic(owner_machine());
    rig.world.state().devices = captures_removed(owner_machine());
    rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_millis(100));
    assert_eq!(rig.state(), EngineState::Reconnecting);

    rig.wake(Wake::Stop);
    assert!(rig.supervisor.is_finished());
    assert_eq!(rig.state(), EngineState::Stopped);
    assert_eq!(rig.counters.drops(), 1);
    assert!(rig.supervisor.next_deadline().is_none());
    rig.world.state().devices = owner_machine();
    rig.run_for(Duration::from_secs(10));
    assert_eq!(rig.world.state().voice_starts, 1);
}

// --- monitor path ----------------------------------------------------------------------------

#[test]
fn a_monitor_failure_leaves_the_voice_path_alone_and_the_monitor_recovers() {
    let mut rig = Rig::automatic(owner_machine());
    rig.events();
    rig.world.state().monitor_fault = Some(StreamFault {
        role: StreamRole::Monitor,
        hresult: DEVICE_INVALIDATED_HRESULT,
    });
    rig.run_for(Duration::from_millis(100));

    assert_eq!(rig.state(), EngineState::Running);
    assert_eq!(rig.world.state().voice_stops, 0);
    assert_eq!(rig.world.state().voice_starts, 1);
    assert_eq!(rig.counters.resets(), 0);
    assert_eq!(rig.counters.prepares(), 1);
    assert_eq!(rig.running_monitor(), None);
    assert_eq!(
        rig.published.snapshot().monitor_availability,
        MonitorAvailability::Recovering
    );
    let events = rig.events();
    assert!(has_event(&events, |event| matches!(
        event,
        EngineEvent::MonitorUnavailable { .. }
    )));
    assert!(!has_event(&events, |event| matches!(
        event,
        EngineEvent::Reconnecting { .. }
    )));

    rig.run_for(Duration::from_secs(1));
    assert_eq!(rig.running_monitor().as_deref(), Some("ren-head"));
    assert!(has_event(&rig.events(), |event| *event
        == EngineEvent::MonitorRestored));
    assert_eq!(rig.world.state().voice_starts, 1);
}

#[test]
fn without_headphones_the_monitor_is_unavailable_and_resumes_when_they_appear() {
    let mut rig = Rig::automatic(without(owner_machine(), "ren-head"));
    assert_eq!(rig.state(), EngineState::Running);
    assert_eq!(rig.running_monitor(), None);
    assert_eq!(
        rig.published.snapshot().monitor_availability,
        MonitorAvailability::Unavailable
    );
    assert!(has_event(&rig.events(), |event| matches!(
        event,
        EngineEvent::MonitorUnavailable {
            reason: MonitorUnavailableReason::NoDevice
        }
    )));

    rig.world.state().devices = owner_machine();
    rig.notify_and_settle();
    assert_eq!(rig.running_monitor().as_deref(), Some("ren-head"));
    assert!(has_event(&rig.events(), |event| *event
        == EngineEvent::MonitorRestored));
    assert_eq!(rig.world.state().voice_starts, 1);
}

#[test]
fn the_monitor_follows_the_default_output_without_touching_the_voice_path() {
    let mut rig = Rig::automatic(owner_machine());
    let mut devices = owner_machine();
    devices.push(device("ren-usb", "USB Headset", DeviceFlow::Render, false));
    for entry in &mut devices {
        if entry.flow == DeviceFlow::Render {
            entry.is_default = entry.id == "ren-usb";
        }
    }
    rig.world.state().devices = devices;
    rig.notify_and_settle();

    assert_eq!(rig.running_monitor().as_deref(), Some("ren-usb"));
    assert_eq!(rig.world.state().monitor_stops, 1);
    assert_eq!(rig.world.state().voice_stops, 0);
    assert_eq!(rig.state(), EngineState::Running);
    assert_eq!(rig.counters.resets(), 0);
}

#[test]
fn the_monitor_comes_back_with_every_new_voice_session() {
    let mut rig = Rig::automatic(owner_machine());
    rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_millis(100));
    assert_eq!(rig.running_monitor(), None);
    rig.run_for(Duration::from_secs(1));
    assert_eq!(rig.running_monitor().as_deref(), Some("ren-head"));
}

// --- exclusive-mode retry --------------------------------------------------------------------

#[test]
fn the_shared_fallback_retries_exclusive_mode_and_switches_back_restarting_only_the_cable() {
    let mut rig = Rig::automatic(owner_machine());
    // Rebuild the session while exclusive mode is taken by someone else.
    rig.world.state().exclusive_available = false;
    rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_secs(2));
    assert!(rig.world.state().cable_in_fallback);
    assert!(has_event(&rig.events(), |event| matches!(
        event,
        EngineEvent::CableFellBackToShared {
            hresult: FAKE_EXCLUSIVE_FAILURE,
            ..
        }
    )));
    let starts = rig.world.state().voice_starts;

    // Still held by someone else: a retry restarts only the cable, which falls back again.
    rig.run_for(Duration::from_secs(25));
    let restarts = rig.world.state().cable_restarts;
    assert_eq!(restarts, 1);
    assert!(rig.world.state().cable_in_fallback);
    assert_eq!(rig.world.state().voice_starts, starts);

    // Released: the next retry switches back, only the cable path restarts.
    rig.world.state().exclusive_available = true;
    rig.run_for(Duration::from_secs(10));
    assert_eq!(rig.world.state().cable_restarts, restarts + 1);
    assert_eq!(rig.world.state().voice_starts, starts);
    assert!(!rig.world.state().cable_in_fallback);
    assert!(has_event(&rig.events(), |event| *event
        == EngineEvent::CableRestoredToExclusive));

    // And it stays that way.
    rig.run_for(Duration::from_secs(30));
    assert_eq!(rig.world.state().cable_restarts, restarts + 1);
    assert_eq!(rig.counters.resets(), 1);
}

#[test]
fn an_exclusive_retry_waits_for_a_quiet_voice_but_not_forever() {
    let mut rig = Rig::automatic(owner_machine());
    rig.world.state().exclusive_available = false;
    rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_secs(2));
    assert!(rig.world.state().cable_in_fallback);
    rig.world.state().exclusive_available = true;

    // The user is talking: the due retry is postponed, the cable is not touched.
    rig.world.state().quiet = false;
    rig.run_for(Duration::from_secs(12));
    assert_eq!(rig.world.state().cable_restarts, 0);

    // A pause: the postponed retry runs within one recheck period.
    rig.world.state().quiet = true;
    rig.run_for(Duration::from_millis(300));
    assert_eq!(rig.world.state().cable_restarts, 1);
    assert!(!rig.world.state().cable_in_fallback);
}

#[test]
fn failed_exclusive_retries_back_off_up_to_five_minutes_and_a_success_resets_them() {
    let mut rig = Rig::automatic(owner_machine());
    rig.world.state().exclusive_available = false;
    rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_secs(1));

    // Retries 10 s, then 20, 40, 80, 160, 300, 300 s apart: 7 within the first ~910 s.
    rig.run_for(Duration::from_secs(915));
    assert_eq!(rig.world.state().cable_restarts, 7);
    rig.run_for(Duration::from_secs(300));
    assert_eq!(
        rig.world.state().cable_restarts,
        8,
        "capped at five minutes"
    );

    // Released: the next retry succeeds and the period starts over.
    rig.world.state().exclusive_available = true;
    rig.run_for(Duration::from_secs(300));
    assert_eq!(rig.world.state().cable_restarts, 9);
    assert!(!rig.world.state().cable_in_fallback);

    // Taken again by a new session: back to 10 s.
    rig.world.state().exclusive_available = false;
    rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_secs(12));
    assert_eq!(rig.world.state().cable_restarts, 10);
}

#[test]
fn an_exclusive_retry_runs_anyway_after_a_long_unbroken_voice() {
    let mut rig = Rig::automatic(owner_machine());
    rig.world.state().exclusive_available = false;
    rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_secs(2));
    rig.world.state().exclusive_available = true;
    rig.world.state().quiet = false;
    rig.run_for(Duration::from_secs(50));
    assert_eq!(rig.world.state().cable_restarts, 1);
    assert!(!rig.world.state().cable_in_fallback);
}

#[test]
fn a_device_notification_retries_exclusive_mode_immediately() {
    let mut rig = Rig::automatic(owner_machine());
    rig.world.state().exclusive_available = false;
    rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_secs(2));
    rig.world.state().exclusive_available = true;
    rig.notify_and_settle();
    assert_eq!(rig.world.state().cable_restarts, 1);
    assert!(!rig.world.state().cable_in_fallback);
}

// --- publishing ------------------------------------------------------------------------------

#[test]
fn the_state_and_counter_are_published_for_status() {
    let mut rig = Rig::automatic(owner_machine());
    assert_eq!(rig.shared.engine_state(), EngineState::Running);
    rig.inject_voice_fault(StreamRole::Capture, DEVICE_INVALIDATED_HRESULT);
    rig.run_for(Duration::from_millis(100));
    assert_eq!(rig.shared.engine_state(), EngineState::Reconnecting);
    assert!(matches!(
        rig.published.snapshot().reconnect_reason,
        Some(ReconnectReason::DeviceLost { .. })
    ));
    rig.run_for(Duration::from_secs(1));
    assert_eq!(rig.shared.engine_state(), EngineState::Running);
    assert_eq!(rig.shared.reconnections(), 1);
}
