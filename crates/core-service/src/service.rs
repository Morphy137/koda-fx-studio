//! The application-level audio API: owns the engine, the chain handles and the settings.

use fs_audio_engine::{Engine, list_devices};

use crate::chain::{ChainHandles, build_default_chain};
use crate::error::ServiceError;
use crate::settings::{AudioSettings, clamp_input_gain_db, clamp_monitor_gain_db};
use crate::snapshot::{AudioDevice, AudioEvent, AudioSnapshot};

/// A running engine together with the handles that control its chain.
struct Session {
    engine: Engine,
    handles: ChainHandles,
}

/// Audio control for the whole application. Not real-time: use it from control code only.
#[derive(Default)]
pub struct AudioService {
    settings: AudioSettings,
    session: Option<Session>,
}

impl AudioService {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lists the active audio endpoints.
    pub fn list_devices(&self) -> Result<Vec<AudioDevice>, ServiceError> {
        Ok(list_devices()?)
    }

    pub fn is_running(&self) -> bool {
        self.session.is_some()
    }

    pub fn settings(&self) -> AudioSettings {
        self.settings.clone()
    }

    /// Starts the engine with the current settings. Does nothing when already running.
    pub fn start(&mut self) -> Result<(), ServiceError> {
        if self.session.is_some() {
            return Ok(());
        }
        let (chain, handles) = build_default_chain(&self.settings)?;
        let engine = Engine::start(self.settings.to_engine_config(), Box::new(chain))?;
        self.session = Some(Session { engine, handles });
        Ok(())
    }

    /// Stops the engine. Does nothing when not running.
    pub fn stop(&mut self) {
        if let Some(session) = self.session.take() {
            session.engine.stop();
        }
    }

    /// Replaces the settings. Device changes restart a running engine; gain and monitor
    /// changes apply live. An invalid device combination is refused before anything changes;
    /// if the restart itself fails, the engine stays stopped and the new settings are kept.
    pub fn apply_settings(
        &mut self,
        requested: AudioSettings,
    ) -> Result<AudioSettings, ServiceError> {
        let next = requested.sanitized();
        let restart = self.session.is_some() && self.settings.requires_restart(&next);
        if restart {
            next.to_engine_config().validate()?;
        }
        self.settings = next;
        if restart {
            self.stop();
            self.start()?;
        } else {
            self.push_live_settings();
        }
        Ok(self.settings())
    }

    pub fn set_monitor_enabled(&mut self, enabled: bool) {
        self.settings.monitor_enabled = enabled;
        if let Some(session) = &self.session {
            session.engine.set_monitor_enabled(enabled);
        }
    }

    pub fn set_monitor_gain_db(&mut self, gain_db: f32) {
        self.settings.monitor_gain_db = clamp_monitor_gain_db(gain_db);
        if let Some(session) = &self.session {
            session
                .engine
                .set_monitor_gain_db(self.settings.monitor_gain_db);
        }
    }

    pub fn set_input_gain_db(&mut self, gain_db: f32) {
        self.settings.input_gain_db = clamp_input_gain_db(gain_db);
        if let Some(session) = &self.session {
            session.handles.input_gain.set(self.settings.input_gain_db);
        }
    }

    /// Current state for the UI. Engine levels cover the time since the previous snapshot.
    pub fn snapshot(&mut self) -> AudioSnapshot {
        if let Some(session) = &mut self.session {
            session.handles.controller.collect_garbage();
        }
        AudioSnapshot {
            running: self.session.is_some(),
            engine: self.session.as_ref().map(|session| session.engine.status()),
            settings: self.settings.clone(),
        }
    }

    /// Takes every pending engine event without blocking.
    pub fn drain_events(&mut self) -> Vec<AudioEvent> {
        match &self.session {
            Some(session) => session.engine.events().try_iter().collect(),
            None => Vec::new(),
        }
    }

    fn push_live_settings(&self) {
        let Some(session) = &self.session else {
            return;
        };
        session
            .engine
            .set_monitor_enabled(self.settings.monitor_enabled);
        session
            .engine
            .set_monitor_gain_db(self.settings.monitor_gain_db);
        session.handles.input_gain.set(self.settings.input_gain_db);
    }
}

impl Drop for AudioService {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>() {}

    #[test]
    fn service_is_send() {
        assert_send::<AudioService>();
    }

    #[test]
    fn stop_is_idempotent_when_not_running() {
        let mut service = AudioService::new();
        service.stop();
        service.stop();
        assert!(!service.is_running());
    }

    #[test]
    fn idle_snapshot_reports_stopped_with_settings() {
        let mut service = AudioService::new();
        let snapshot = service.snapshot();
        assert!(!snapshot.running);
        assert!(snapshot.engine.is_none());
        assert_eq!(snapshot.settings, AudioSettings::default());
        assert!(service.drain_events().is_empty());
    }

    #[test]
    fn setters_clamp_and_store_while_stopped() {
        let mut service = AudioService::new();
        service.set_input_gain_db(500.0);
        service.set_monitor_gain_db(-500.0);
        service.set_monitor_enabled(true);
        let settings = service.settings();
        assert_eq!(settings.input_gain_db, crate::settings::MAX_INPUT_GAIN_DB);
        assert_eq!(
            settings.monitor_gain_db,
            fs_audio_engine::MIN_MONITOR_GAIN_DB
        );
        assert!(settings.monitor_enabled);
    }

    #[test]
    fn applying_settings_while_stopped_stores_them_sanitized() {
        let mut service = AudioService::new();
        let applied = service
            .apply_settings(AudioSettings {
                capture_device_id: Some("mic".to_owned()),
                input_gain_db: 99.0,
                ..AudioSettings::default()
            })
            .unwrap();
        assert_eq!(applied.capture_device_id.as_deref(), Some("mic"));
        assert_eq!(applied.input_gain_db, crate::settings::MAX_INPUT_GAIN_DB);
        assert!(!service.is_running());
    }
}
