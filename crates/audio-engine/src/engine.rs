//! The engine: starts the supervisor, exposes runtime controls and a status snapshot.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use fs_dsp::processor::Processor;

use crate::config::EngineConfig;
use crate::device_scan::list_devices;
use crate::devices::DeviceInfo;
use crate::error::{EngineError, Result};
use crate::events::EngineEvent;
use crate::feedback_watch::FeedbackWatcher;
use crate::plan::plan_devices;
use crate::post_chain::{PostChainConfig, PostChainSource};
use crate::published::{Published, status_snapshot};
use crate::shared::SharedState;
use crate::status::{EngineState, EngineStatus, MonitorUnavailableReason, StreamRole};
use crate::supervisor::{self, SupervisorArgs, Wake};

/// How long `Engine::start` waits for the first start attempt to be over.
const FIRST_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(15);

/// A running audio engine. Dropping it stops every stream cleanly.
pub struct Engine {
    shared: Arc<SharedState>,
    published: Arc<Published>,
    wake: Sender<Wake>,
    events: Receiver<EngineEvent>,
    supervisor: Option<JoinHandle<()>>,
    feedback_watcher: Option<FeedbackWatcher>,
}

impl Engine {
    /// Starts the supervisor, which opens the devices and keeps the audio running.
    ///
    /// Returns an error when the configuration is invalid (a non-finite gain, or an explicit
    /// monitor device that is the cable) or when the system cannot be queried. A configuration
    /// that is valid but whose device is merely absent right now (microphone unplugged, cable
    /// driver not present, a named device missing) is **not** an error: the engine starts in
    /// [`EngineState::Reconnecting`] and starts the audio by itself as soon as the devices are
    /// there. Likewise, once running, a lost or changed device never ends the engine: it
    /// reconnects, keeping `processor` (and its parameters) for every new session.
    pub fn start(config: EngineConfig, processor: Box<dyn Processor>) -> Result<Self> {
        Self::start_with_source(config, processor, None)
    }

    /// Like [`Engine::start`], with an extra stereo `source` mixed after the voice chain into
    /// the cable and the monitor (see [`PostChainSource`]). The source lives as long as the
    /// engine and survives reconnections.
    pub fn start_with_source(
        config: EngineConfig,
        processor: Box<dyn Processor>,
        source: Option<Box<dyn PostChainSource>>,
    ) -> Result<Self> {
        config.validate()?;
        reject_explicit_monitor_on_cable(&config, &list_devices()?)?;

        let shared = Arc::new(SharedState::new(
            config.monitor_enabled,
            config.monitor_gain_db,
        ));
        if let Some(source) = source {
            shared.post_source.put(source);
        }
        let published = Arc::new(Published::default());
        let (event_sender, events) = mpsc::channel();
        let (wake_sender, wake_receiver) = mpsc::channel();
        let (ready_sender, ready) = mpsc::channel();

        let supervisor = supervisor::spawn(SupervisorArgs {
            config,
            processor,
            shared: Arc::clone(&shared),
            published: Arc::clone(&published),
            events: event_sender,
            wake_sender: wake_sender.clone(),
            wake_receiver,
            ready: ready_sender,
        })?;
        let feedback_watcher = Some(FeedbackWatcher::spawn(Arc::clone(&shared)));
        let engine = Self {
            shared,
            published,
            wake: wake_sender,
            events,
            supervisor: Some(supervisor),
            feedback_watcher,
        };
        match ready.recv_timeout(FIRST_ATTEMPT_TIMEOUT) {
            Ok(Ok(())) => Ok(engine),
            Ok(Err(error)) => Err(error),
            Err(RecvTimeoutError::Timeout) => Err(EngineError::SetupTimeout {
                role: StreamRole::Capture,
            }),
            Err(RecvTimeoutError::Disconnected) => Err(EngineError::ThreadEnded {
                role: StreamRole::Capture,
            }),
        }
    }

    /// Turns monitoring on or off without clicks. The wish is remembered while there is no
    /// monitor device and applied when one appears.
    pub fn set_monitor_enabled(&self, enabled: bool) {
        self.shared.set_monitor_enabled(enabled);
        let _ = self.wake.send(Wake::MonitorToggled);
    }

    /// Sets the monitor gain, clamped to the accepted range.
    pub fn set_monitor_gain_db(&self, gain_db: f32) {
        self.shared.set_monitor_gain_db(gain_db);
    }

    /// Whether a detected feedback build-up cuts the monitored voice by itself (on by default).
    pub fn set_feedback_auto_duck(&self, enabled: bool) {
        self.shared.set_feedback_auto_duck(enabled);
    }

    /// Clears the feedback warning and brings the monitored voice back.
    pub fn acknowledge_feedback(&self) {
        self.shared.acknowledge_feedback();
    }

    /// Sets the gains, monitoring and ducking of the post-chain source. Values are clamped to
    /// their ranges. Turning source monitoring on opens the monitor stream even while voice
    /// monitoring is off (the voice is then not heard in it).
    pub fn set_post_chain_config(&self, config: PostChainConfig) {
        self.shared.set_post_chain_config(config);
        let _ = self.wake.send(Wake::MonitorToggled);
    }

    /// Tells the engine about the application's software mute, so the source (soundboard) can
    /// follow the same policy as the hardware mute. The voice itself is muted by the chain.
    pub fn set_software_muted(&self, muted: bool) {
        self.shared.set_software_muted(muted);
    }

    /// Whether the source is silenced on the cable while the microphone is muted (software or
    /// hardware). Off by default: the source keeps playing.
    pub fn set_silence_source_when_muted(&self, silence: bool) {
        self.shared.set_silence_source_when_muted(silence);
    }

    /// The post-chain settings in force (after clamping).
    pub fn post_chain_config(&self) -> PostChainConfig {
        self.shared.post_chain_config()
    }

    /// Events from the supervisor; poll with `try_recv` or `recv_timeout`.
    pub fn events(&self) -> &Receiver<EngineEvent> {
        &self.events
    }

    /// The lifecycle state alone (an atomic read; unlike `status`, it resets nothing).
    pub fn state(&self) -> EngineState {
        self.shared.engine_state()
    }

    /// False once the supervisor thread has ended on its own (it only ends early if it
    /// panicked): the engine can then no longer recover and must be rebuilt.
    pub fn is_alive(&self) -> bool {
        self.supervisor
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
    }

    /// Snapshot of the engine. Levels cover the time since the previous call.
    pub fn status(&self) -> EngineStatus {
        crate::published::take_status_snapshot(&self.shared, &self.published.snapshot())
    }

    /// Observes status without consuming the accumulated meter window.
    pub fn observe_status(&self) -> EngineStatus {
        status_snapshot(&self.shared, &self.published.snapshot())
    }

    /// Stops every stream and waits for the threads to finish.
    pub fn stop(self) {
        drop(self);
    }

    fn shutdown(&mut self) {
        self.feedback_watcher = None;
        let _ = self.wake.send(Wake::Stop);
        if let Some(handle) = self.supervisor.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// An explicitly chosen monitor device that is the cable can never work: refuse it up front.
/// (When the choice is automatic, or the device is absent, the monitor is merely unavailable.)
fn reject_explicit_monitor_on_cable(config: &EngineConfig, devices: &[DeviceInfo]) -> Result<()> {
    let explicit = config.monitor_device_id.is_some();
    let on_cable = matches!(
        plan_devices(config, devices).monitor,
        Err(MonitorUnavailableReason::IsCable)
    );
    if explicit && on_cable {
        return Err(EngineError::MonitorIsCable);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::DeviceFlow;
    use crate::devices::test_support::owner_machine;

    #[test]
    fn an_explicit_monitor_that_is_the_cable_is_refused_at_start() {
        let config = EngineConfig {
            monitor_device_id: Some("ren-cable".to_owned()),
            ..EngineConfig::default()
        };
        assert!(matches!(
            reject_explicit_monitor_on_cable(&config, &owner_machine()),
            Err(EngineError::MonitorIsCable)
        ));
    }

    #[test]
    fn an_automatic_monitor_on_the_cable_is_not_a_start_error() {
        let mut devices = owner_machine();
        for entry in &mut devices {
            if entry.flow == DeviceFlow::Render {
                entry.is_default = entry.id == "ren-cable";
            }
        }
        assert!(reject_explicit_monitor_on_cable(&EngineConfig::default(), &devices).is_ok());
    }

    #[test]
    fn an_absent_explicit_monitor_is_not_a_start_error() {
        let config = EngineConfig {
            monitor_device_id: Some("ren-gone".to_owned()),
            ..EngineConfig::default()
        };
        assert!(reject_explicit_monitor_on_cable(&config, &owner_machine()).is_ok());
    }
}
