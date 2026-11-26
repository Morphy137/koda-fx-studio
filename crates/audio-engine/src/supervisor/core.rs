//! The supervisor proper: feeds the state machine and executes its actions against a backend.
//!
//! Everything here runs on one non-real-time thread. It owns the processor between sessions,
//! resolves the devices again on every attempt, publishes the status and sends the events.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use fs_dsp::processor::Processor;

use super::backend::{SessionBackend, StartFailure, StreamFault, VoiceOpened};
use super::machine::{Action, Input, Machine, MachineEvent, Timestamp};
use super::{Wake, tracker::MuteTracker};
use crate::config::EngineConfig;
use crate::error::{EngineError, describe_hresult};
use crate::events::{DEVICE_INVALIDATED_HRESULT, EngineEvent, failure_event, fallback_event};
use crate::plan::plan_devices;
use crate::published::{Published, PublishedState, StreamInfos, processor_lost_failure};
use crate::shared::SharedState;
use crate::status::{
    MonitorUnavailableReason, ReconnectReason, StreamFailure, StreamMode, StreamRole,
};
use crate::threads::E_FAIL_BITS;

pub struct Supervisor<B: SessionBackend> {
    backend: B,
    config: EngineConfig,
    machine: Machine,
    /// The user's processor while no session runs. `None` while a session holds it.
    processor: Option<Box<dyn Processor>>,
    shared: Arc<SharedState>,
    published: Arc<Published>,
    events: Sender<EngineEvent>,
    mute: MuteTracker,
    failure: Option<StreamFailure>,
    finished: bool,
    /// Exclusive-mode retries postponed in a row because the voice was not quiet.
    cable_deferrals: u32,
}

/// Retries postponed while the voice is audible before one runs anyway (about 30 s, see
/// [`super::machine::CABLE_QUIET_RECHECK`]).
pub const MAX_CABLE_RETRY_DEFERRALS: u32 = 120;

impl<B: SessionBackend> Supervisor<B> {
    pub fn new(
        backend: B,
        config: EngineConfig,
        processor: Box<dyn Processor>,
        shared: Arc<SharedState>,
        published: Arc<Published>,
        events: Sender<EngineEvent>,
    ) -> Self {
        Self {
            backend,
            config,
            machine: Machine::new(),
            processor: Some(processor),
            shared,
            published,
            events,
            mute: MuteTracker::default(),
            failure: None,
            finished: false,
            cable_deferrals: 0,
        }
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn next_deadline(&self) -> Option<Timestamp> {
        self.machine.next_deadline()
    }

    /// Makes the first start attempt.
    pub fn start(&mut self, now: Timestamp) {
        self.feed(now, Input::Start);
    }

    /// One pass of the supervisor loop: wake-ups, stream faults, due timers, events.
    pub fn step(&mut self, now: Timestamp, wakes: impl IntoIterator<Item = Wake>) {
        for wake in wakes {
            match wake {
                Wake::DeviceChange => self.feed(now, Input::DeviceNotification),
                Wake::MonitorToggled => self.backend.wake_monitor(),
                Wake::Stop => self.feed(now, Input::Stop),
            }
        }
        if self.finished {
            return;
        }
        self.poll_fault(now);
        self.feed(now, Input::Tick);
        self.send_mute_changes();
        self.publish();
    }

    // --- input/action pump -------------------------------------------------------------------

    fn feed(&mut self, now: Timestamp, input: Input) {
        let mut pending = VecDeque::from([input]);
        while let Some(input) = pending.pop_front() {
            for action in self.machine.handle(now, input) {
                pending.extend(self.execute(action));
            }
        }
        self.publish();
    }

    fn execute(&mut self, action: Action) -> Vec<Input> {
        match action {
            Action::StartVoice => vec![self.attempt_voice()],
            Action::RestartVoice => self.restart_voice(),
            Action::RetryExclusiveCable => self.retry_exclusive_cable(),
            Action::StartMonitor => vec![self.attempt_monitor()],
            Action::StopMonitor => self.stop_monitor(),
            Action::EvaluateDevices => self.evaluate_devices(),
            Action::Emit(event) => {
                self.emit(engine_event(event));
                Vec::new()
            }
            Action::Shutdown => {
                self.shut_down();
                Vec::new()
            }
        }
    }

    // --- voice path --------------------------------------------------------------------------

    fn attempt_voice(&mut self) -> Input {
        let Some(processor) = self.processor.take() else {
            return self.processor_lost();
        };
        let devices = match self.backend.list_devices() {
            Ok(devices) => devices,
            Err(error) => return self.voice_start_failed(error, Some(processor)),
        };
        let targets = match plan_devices(&self.config, &devices).voice_targets() {
            Ok(targets) => targets,
            Err(error) => return self.voice_start_failed(error, Some(processor)),
        };
        match self.backend.start_voice(&targets, processor) {
            Ok(opened) => self.voice_started(opened),
            Err(StartFailure { error, processor }) => self.voice_start_failed(error, processor),
        }
    }

    fn voice_started(&mut self, opened: VoiceOpened) -> Input {
        if let Some(hresult) = opened.cable_fallback_hresult {
            self.emit(fallback_event(hresult));
        }
        Input::VoiceStarted {
            cable_fallback: opened.cable_mode == StreamMode::SharedFallback,
        }
    }

    fn voice_start_failed(
        &mut self,
        error: EngineError,
        processor: Option<Box<dyn Processor>>,
    ) -> Input {
        if !self.keep_processor(processor) {
            return self.processor_lost();
        }
        Input::VoiceStartFailed(reason_from_error(&error))
    }

    /// Stores a processor that came back from a session, reset for the next one. False when it
    /// was lost.
    fn keep_processor(&mut self, processor: Option<Box<dyn Processor>>) -> bool {
        let Some(mut processor) = processor else {
            self.processor = None;
            return false;
        };
        processor.reset();
        self.processor = Some(processor);
        true
    }

    /// Tears the session down (monitor included) and keeps the processor.
    fn tear_down_voice(&mut self) -> bool {
        let processor = self.backend.stop_voice();
        self.shared.set_hardware_muted(false);
        self.shared.set_monitor_feed(false);
        self.keep_processor(processor)
    }

    fn restart_voice(&mut self) -> Vec<Input> {
        if !self.tear_down_voice() {
            return vec![self.processor_lost()];
        }
        vec![self.attempt_voice()]
    }

    /// The unrecoverable case: the capture thread panicked with the processor.
    fn processor_lost(&mut self) -> Input {
        self.failure = Some(processor_lost_failure(E_FAIL_BITS));
        self.emit(EngineEvent::StreamError {
            stream: StreamRole::Capture,
            hresult: E_FAIL_BITS,
            description: "the audio processor was lost; the engine cannot recover".to_owned(),
        });
        Input::ProcessorLost
    }

    fn poll_fault(&mut self, now: Timestamp) {
        if !self.machine.voice_running() {
            return;
        }
        let Some(fault) = self.backend.poll_fault() else {
            return;
        };
        self.emit(failure_event(fault.role, fault.hresult));
        let input = if fault.is_monitor() {
            self.handle_monitor_fault(&fault)
        } else {
            self.handle_voice_fault(&fault)
        };
        self.feed(now, input);
    }

    fn handle_voice_fault(&mut self, fault: &StreamFault) -> Input {
        if !self.tear_down_voice() {
            return self.processor_lost();
        }
        Input::VoiceFailed(reason_from_fault(fault))
    }

    // --- cable -------------------------------------------------------------------------------

    /// Restarts the cable so it can try exclusive mode again. The restart leaves a short gap on
    /// the cable, so it waits for the voice to be quiet, but not forever: past
    /// [`MAX_CABLE_RETRY_DEFERRALS`] it runs anyway, since exclusive mode is what keeps the voice
    /// out of a screen share.
    fn retry_exclusive_cable(&mut self) -> Vec<Input> {
        if self.cable_deferrals < MAX_CABLE_RETRY_DEFERRALS && !self.backend.cable_quiet() {
            self.cable_deferrals += 1;
            return vec![Input::CableRetryDeferred];
        }
        self.cable_deferrals = 0;
        match self.backend.restart_cable() {
            Ok(opened) => vec![Input::CableRetryDone {
                still_fallback: opened.cable_mode == StreamMode::SharedFallback,
            }],
            Err(error) => {
                let hresult = error.hresult().unwrap_or(E_FAIL_BITS);
                self.emit(failure_event(StreamRole::Cable, hresult));
                if !self.tear_down_voice() {
                    return vec![self.processor_lost()];
                }
                vec![Input::VoiceFailed(reason_from_fault(&StreamFault {
                    role: StreamRole::Cable,
                    hresult,
                }))]
            }
        }
    }

    // --- monitor path ------------------------------------------------------------------------

    fn attempt_monitor(&mut self) -> Input {
        let devices = match self.backend.list_devices() {
            Ok(devices) => devices,
            Err(error) => return Input::MonitorFailed(monitor_reason_from_error(&error)),
        };
        match plan_devices(&self.config, &devices).monitor {
            Ok(device) => match self.backend.start_monitor(&device) {
                Ok(()) => Input::MonitorStarted,
                Err(error) => Input::MonitorFailed(monitor_reason_from_error(&error)),
            },
            Err(reason) => Input::MonitorUnavailable(reason),
        }
    }

    fn stop_monitor(&mut self) -> Vec<Input> {
        if self.backend.stop_monitor() {
            return Vec::new();
        }
        // The monitor's ring is gone: only a new session can recreate it.
        let fault = StreamFault {
            role: StreamRole::Monitor,
            hresult: E_FAIL_BITS,
        };
        if !self.tear_down_voice() {
            return vec![self.processor_lost()];
        }
        vec![Input::VoiceFailed(reason_from_fault(&fault))]
    }

    fn handle_monitor_fault(&mut self, fault: &StreamFault) -> Input {
        if !self.backend.stop_monitor() {
            return self.handle_voice_fault(fault);
        }
        Input::MonitorFailed(MonitorUnavailableReason::DeviceFailed {
            hresult: Some(fault.hresult),
            description: describe_hresult(fault.hresult),
        })
    }

    // --- devices -----------------------------------------------------------------------------

    fn evaluate_devices(&mut self) -> Vec<Input> {
        let Ok(devices) = self.backend.list_devices() else {
            return Vec::new();
        };
        let plan = plan_devices(&self.config, &devices);
        let delta = plan.delta(&self.backend.running_devices());
        vec![Input::DevicesEvaluated(delta)]
    }

    // --- shutdown, events, publishing --------------------------------------------------------

    fn shut_down(&mut self) {
        let _ = self.backend.stop_voice();
        self.processor = None;
        self.shared.set_hardware_muted(false);
        self.shared.set_monitor_feed(false);
        self.finished = true;
    }

    fn emit(&self, event: EngineEvent) {
        // The receiver may be gone (the caller ignores events); that is fine.
        let _ = self.events.send(event);
    }

    fn send_mute_changes(&mut self) {
        if let Some(event) = self.mute.poll(&self.shared) {
            self.emit(event);
        }
    }

    fn publish(&mut self) {
        self.shared.set_state(self.machine.engine_state());
        self.shared.set_reconnections(self.machine.reconnections());
        let infos = if self.machine.voice_running() {
            self.backend.infos()
        } else {
            StreamInfos::default()
        };
        self.published.replace(PublishedState {
            infos,
            monitor_availability: self.machine.monitor_availability(),
            reconnect_reason: self.machine.reconnect_reason().cloned(),
            failure: self.failure.clone(),
        });
    }
}

fn engine_event(event: MachineEvent) -> EngineEvent {
    match event {
        MachineEvent::Reconnecting(reason) => EngineEvent::Reconnecting { reason },
        MachineEvent::Reconnected => EngineEvent::Reconnected,
        MachineEvent::MonitorUnavailable(reason) => EngineEvent::MonitorUnavailable { reason },
        MachineEvent::MonitorRestored => EngineEvent::MonitorRestored,
        MachineEvent::DevicesChanged => EngineEvent::DevicesChanged,
        MachineEvent::CableRestoredToExclusive => EngineEvent::CableRestoredToExclusive,
    }
}

/// A device that is absent is "missing"; anything else that went wrong while opening is not.
fn reason_from_error(error: &EngineError) -> ReconnectReason {
    match error {
        EngineError::NoCaptureDevice
        | EngineError::NoCableDevice
        | EngineError::NoMonitorDevice
        | EngineError::DeviceNotFound(_) => ReconnectReason::DeviceMissing {
            detail: error.to_string(),
        },
        other => ReconnectReason::OpenFailed {
            hresult: other.hresult(),
            description: other.to_string(),
        },
    }
}

fn reason_from_fault(fault: &StreamFault) -> ReconnectReason {
    if fault.hresult == DEVICE_INVALIDATED_HRESULT {
        return ReconnectReason::DeviceLost {
            stream: fault.role,
            hresult: fault.hresult,
        };
    }
    ReconnectReason::StreamFailed {
        stream: fault.role,
        hresult: fault.hresult,
        description: describe_hresult(fault.hresult),
    }
}

fn monitor_reason_from_error(error: &EngineError) -> MonitorUnavailableReason {
    MonitorUnavailableReason::DeviceFailed {
        hresult: error.hresult(),
        description: error.to_string(),
    }
}
