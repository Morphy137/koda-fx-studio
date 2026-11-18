//! The Windows capture level and mute of the active microphone (`IAudioEndpointVolume`).
//!
//! This is the level of the device itself, ahead of everything the app does: the software input
//! gain in the chain is a separate control. The service follows the capture endpoint the engine
//! uses, re-binds when it changes (hot-plug, a new choice in the settings) and reports
//! "unsupported" for endpoints that expose no volume control.

use std::sync::mpsc::Receiver;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::AudioDevice;
use fs_audio_engine::{DeviceFlow, default_capture_device};
use fs_mic_device::{
    Binding, MicLevel, MicVolumeError, VolumeBackend, VolumeEvent, VolumeRange, VolumeWorker,
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MicHardwareStatus {
    /// No capture endpoint is in use.
    NoDevice,
    /// The endpoint exposes no volume control.
    Unsupported,
    /// The endpoint has a volume control but it could not be read or changed.
    Error,
    Ready,
}

/// Level and range of the bound endpoint; present only while `Ready`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MicHardwareLevel {
    pub db: f32,
    /// Windows' own 0..1 scalar (the percentage in the Sound panel).
    pub scalar: f32,
    pub muted: bool,
    pub min_db: f32,
    pub max_db: f32,
    /// `0` when the device reports no step.
    pub step_db: f32,
}

/// What the UI draws. Published as it is on every change.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MicHardwareView {
    pub status: MicHardwareStatus,
    pub endpoint_id: Option<String>,
    /// Why the status is `Unsupported` or `Error`.
    pub detail: Option<String>,
    pub level: Option<MicHardwareLevel>,
}

impl MicHardwareView {
    fn empty(
        status: MicHardwareStatus,
        endpoint_id: Option<String>,
        detail: Option<String>,
    ) -> Self {
        Self {
            status,
            endpoint_id,
            detail,
            level: None,
        }
    }

    fn ready(endpoint_id: String, range: VolumeRange, level: MicLevel) -> Self {
        Self {
            status: MicHardwareStatus::Ready,
            endpoint_id: Some(endpoint_id),
            detail: None,
            level: Some(MicHardwareLevel {
                db: level.db,
                scalar: level.scalar,
                muted: level.muted,
                min_db: range.min_db,
                max_db: range.max_db,
                step_db: range.step_db,
            }),
        }
    }
}

struct State {
    /// The endpoint we last tried to bind (successfully or not).
    target: Option<String>,
    range: Option<VolumeRange>,
    view: MicHardwareView,
}

pub struct MicHardwareService {
    worker: VolumeWorker,
    events: Mutex<Receiver<VolumeEvent>>,
    state: Mutex<State>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MicHardwareService {
    #[cfg(windows)]
    pub fn platform() -> Self {
        Self::new(fs_mic_device::WindowsBackend::new())
    }

    #[cfg(not(windows))]
    pub fn platform() -> Self {
        let (backend, handle) = fs_mic_device::fake::FakeBackend::new();
        handle.set_supported(false);
        Self::new(backend)
    }

    pub fn new(backend: impl VolumeBackend) -> Self {
        let (worker, events) = VolumeWorker::spawn(backend);
        Self {
            worker,
            events: Mutex::new(events),
            state: Mutex::new(State {
                target: None,
                range: None,
                view: MicHardwareView::empty(MicHardwareStatus::NoDevice, None, None),
            }),
        }
    }

    pub fn view(&self) -> MicHardwareView {
        lock(&self.state).view.clone()
    }

    /// Points the service at the capture endpoint in use (`None`: no microphone). Cheap when the
    /// endpoint did not change; a failed bind (a transient error) is retried on the next call.
    /// Returns the new view when it changed.
    pub fn follow(&self, active: Option<&str>) -> Option<MicHardwareView> {
        let mut state = lock(&self.state);
        let retry = state.view.status == MicHardwareStatus::Error;
        if state.target.as_deref() == active && !retry {
            return None;
        }
        let previous = state.view.clone();
        state.target = active.map(str::to_owned);
        state.range = None;
        state.view = match active {
            None => {
                let _ = self.worker.unbind();
                MicHardwareView::empty(MicHardwareStatus::NoDevice, None, None)
            }
            Some(id) => match self.worker.bind(id) {
                Ok(Binding { range, level }) => {
                    state.range = Some(range);
                    MicHardwareView::ready(id.to_owned(), range, level)
                }
                Err(error) => failed_view(id, &error),
            },
        };
        (state.view != previous).then(|| state.view.clone())
    }

    /// Applies the changes made by Windows or another app since the last call; returns the new
    /// view when one affected the bound endpoint.
    pub fn poll(&self) -> Option<MicHardwareView> {
        let events = lock(&self.events);
        let mut state = lock(&self.state);
        let mut changed = false;
        while let Ok(event) = events.try_recv() {
            let (Some(range), true) = (
                state.range,
                state.target.as_deref() == Some(&event.endpoint_id),
            ) else {
                continue;
            };
            let view = MicHardwareView::ready(event.endpoint_id, range, event.level);
            if view != state.view {
                state.view = view;
                changed = true;
            }
        }
        changed.then(|| state.view.clone())
    }

    /// Sets the level in dB (clamped and snapped to the device's step); returns the view after.
    pub fn set_level_db(&self, db: f32) -> MicHardwareView {
        self.apply(|worker| worker.set_db(db))
    }

    pub fn set_muted(&self, muted: bool) -> MicHardwareView {
        self.apply(|worker| worker.set_muted(muted))
    }

    fn apply(
        &self,
        change: impl FnOnce(&VolumeWorker) -> Result<MicLevel, MicVolumeError>,
    ) -> MicHardwareView {
        let mut state = lock(&self.state);
        let (Some(id), Some(range)) = (state.target.clone(), state.range) else {
            return state.view.clone();
        };
        state.view = match change(&self.worker) {
            Ok(level) => MicHardwareView::ready(id, range, level),
            Err(error) => failed_view(&id, &error),
        };
        state.view.clone()
    }
}

/// The capture endpoint the engine uses: the saved choice if it is connected, otherwise the
/// Windows default capture endpoint (never a virtual cable). A saved but absent device yields
/// `None`: the engine waits for exactly that device.
pub fn active_capture_id(saved: Option<&str>, devices: &[AudioDevice]) -> Option<String> {
    match saved {
        Some(id) => devices
            .iter()
            .find(|d| d.flow == DeviceFlow::Capture && d.id == id)
            .map(|d| d.id.clone()),
        None => default_capture_device(devices).map(|d| d.id.clone()),
    }
}

fn failed_view(id: &str, error: &MicVolumeError) -> MicHardwareView {
    let status = match error {
        MicVolumeError::Unsupported(_) => MicHardwareStatus::Unsupported,
        _ => MicHardwareStatus::Error,
    };
    MicHardwareView::empty(status, Some(id.to_owned()), Some(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_mic_device::fake::{FakeBackend, FakeHandle};
    use std::time::{Duration, Instant};

    fn service() -> (MicHardwareService, FakeHandle) {
        let (backend, handle) = FakeBackend::new();
        (MicHardwareService::new(backend), handle)
    }

    fn poll_until_changed(service: &MicHardwareService) -> MicHardwareView {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(view) = service.poll() {
                return view;
            }
            assert!(Instant::now() < deadline, "no change was published");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn capture(id: &str, is_default: bool) -> AudioDevice {
        AudioDevice {
            id: id.into(),
            name: id.into(),
            flow: DeviceFlow::Capture,
            is_default,
            kind: fs_audio_engine::DeviceKind::Microphone,
            profile: None,
            output_risk: None,
            usb_key: None,
        }
    }

    #[test]
    fn the_active_endpoint_is_the_saved_one_or_the_default() {
        let devices = [capture("a", true), capture("b", false)];
        assert_eq!(active_capture_id(None, &devices).as_deref(), Some("a"));
        assert_eq!(active_capture_id(Some("b"), &devices).as_deref(), Some("b"));
        assert_eq!(active_capture_id(Some("gone"), &devices), None);
        assert_eq!(active_capture_id(None, &[]), None);
    }

    #[test]
    fn starts_without_a_device() {
        let (service, _handle) = service();
        assert_eq!(service.view().status, MicHardwareStatus::NoDevice);
        assert_eq!(service.follow(None), None);
    }

    #[test]
    fn following_an_endpoint_reads_its_level_and_range() {
        let (service, _handle) = service();
        let view = service.follow(Some("mic")).expect("changed");
        assert_eq!(view.status, MicHardwareStatus::Ready);
        let level = view.level.unwrap();
        assert_eq!((level.min_db, level.max_db), (-20.0, 20.0));
        assert!(!level.muted);
    }

    #[test]
    fn following_the_same_endpoint_again_does_not_rebind() {
        let (service, handle) = service();
        service.follow(Some("mic"));
        assert_eq!(service.follow(Some("mic")), None);
        assert_eq!(handle.binds(), vec!["mic"]);
    }

    #[test]
    fn a_new_endpoint_is_rebound_and_none_unbinds() {
        let (service, handle) = service();
        service.follow(Some("mic"));
        assert!(service.follow(Some("usb")).is_some());
        assert_eq!(handle.binds(), vec!["mic", "usb"]);
        let view = service.follow(None).expect("changed");
        assert_eq!(view.status, MicHardwareStatus::NoDevice);
        assert!(handle.notifier().is_none());
    }

    #[test]
    fn an_endpoint_without_volume_is_unsupported() {
        let (service, handle) = service();
        handle.set_supported(false);
        let view = service.follow(Some("mic")).expect("changed");
        assert_eq!(view.status, MicHardwareStatus::Unsupported);
        assert!(view.level.is_none());
        assert_eq!(service.follow(Some("mic")), None);
    }

    #[test]
    fn setting_the_level_and_mute_returns_the_device_state() {
        let (service, _handle) = service();
        service.follow(Some("mic"));
        let level = service.set_level_db(3.2).level.unwrap();
        assert_eq!(level.db, 3.0);
        assert!(service.set_muted(true).level.unwrap().muted);
        assert_eq!(service.view().level.unwrap().db, 3.0);
    }

    #[test]
    fn our_own_changes_are_not_published_again() {
        let (service, _handle) = service();
        service.follow(Some("mic"));
        service.set_level_db(1.0);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(service.poll(), None);
    }

    #[test]
    fn changes_from_outside_are_published() {
        let (service, handle) = service();
        service.follow(Some("mic"));
        handle.change_externally(-8.0, true);
        let view = poll_until_changed(&service);
        let level = view.level.unwrap();
        assert_eq!(level.db, -8.0);
        assert!(level.muted);
    }

    #[test]
    fn setting_without_a_device_changes_nothing() {
        let (service, _handle) = service();
        let view = service.set_level_db(5.0);
        assert_eq!(view.status, MicHardwareStatus::NoDevice);
    }
}
