//! Read-only routing observations and Stream Safe policy adaptation.
use crate::{
    AudioDevice, AudioService,
    stream_safe::{self, Action, CableMode, Inputs, Severity},
};
use fs_audio_engine::{DeviceFlow, DeviceKind, EngineState, StreamMode as EngineStreamMode};
use fs_routing::{Backend, Session, SessionState, Worker};
use serde::Serialize;
use std::sync::{Mutex, PoisonError};

#[derive(Debug, Clone, Serialize)]
pub struct SessionView {
    pub endpoint_id: String,
    pub endpoint_name: String,
    pub instance_id: String,
    pub pid: u32,
    pub executable: Option<String>,
    pub display_name: String,
    pub icon_png: Option<Vec<u8>>,
    pub state: &'static str,
    pub level: f32,
}
impl From<Session> for SessionView {
    fn from(s: Session) -> Self {
        Self {
            endpoint_id: s.endpoint_id,
            endpoint_name: s.endpoint_name,
            instance_id: s.instance_id,
            pid: s.pid,
            executable: s.executable,
            display_name: s.display_name,
            icon_png: s.icon_png,
            state: match s.state {
                SessionState::Active => "active",
                SessionState::Inactive => "inactive",
                SessionState::Expired => "expired",
            },
            level: s.level,
        }
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct FindingView {
    pub code: &'static str,
    pub severity: &'static str,
    pub action: &'static str,
}
#[derive(Debug, Clone, Serialize)]
pub struct StreamSafeSnapshot {
    pub stream_mode_active: bool,
    pub cable_mode: &'static str,
    pub default_output_virtual: Option<bool>,
    pub communications_virtual: Option<bool>,
    pub communications_executables: Vec<String>,
    pub listen: Option<bool>,
    pub devices: Vec<AudioDevice>,
    pub device_error: Option<String>,
    pub sessions: Vec<SessionView>,
    pub session_error: Option<String>,
    /// The Windows backend does not register session notifications; sessions can be missing.
    pub sessions_complete: bool,
    pub findings: Vec<FindingView>,
}
/// Friendly names are heuristics, not driver identity: renamed cables and other
/// virtual devices remain unknown. Exact matches avoid broad vendor/name guesses;
/// Windows names can also be spoofed, so a match is not proof of device identity.
/// The existing engine kind is also name-based and may use broader matching.
fn is_known_virtual_render(device: &AudioDevice) -> bool {
    device.flow == DeviceFlow::Render
        && (device.kind == DeviceKind::VirtualCable
            || [
                "CABLE-A Input (VB-Audio Cable A)",
                "CABLE-B Input (VB-Audio Cable B)",
                "CABLE-C Input (VB-Audio Cable C)",
                "CABLE-D Input (VB-Audio Cable D)",
                "Hi-Fi Cable Input (VB-Audio Hi-Fi Cable)",
            ]
            .iter()
            .any(|name| device.name.eq_ignore_ascii_case(name)))
}

fn make_snapshot(
    audio: &mut AudioService,
    sessions: Vec<SessionView>,
    session_error: Option<String>,
    devices: Vec<AudioDevice>,
    device_error: Option<String>,
) -> StreamSafeSnapshot {
    let state = audio.observe_snapshot();
    let cable_mode = state
        .engine
        .as_ref()
        .filter(|e| e.state == EngineState::Running)
        .and_then(|e| e.cable.as_ref())
        .map(|c| match c.mode {
            EngineStreamMode::Exclusive => CableMode::Exclusive,
            EngineStreamMode::Shared | EngineStreamMode::SharedFallback => CableMode::Shared,
        })
        .unwrap_or(CableMode::Unknown);
    let default_output_virtual = devices
        .iter()
        .find(|d| d.flow == DeviceFlow::Render && d.is_default)
        .filter(|_| device_error.is_none())
        .and_then(|d| is_known_virtual_render(d).then_some(true));
    let marked = audio.communications_executables();
    let descriptors: Vec<_> = sessions
        .iter()
        .map(|s| {
            let endpoint = devices
                .iter()
                .find(|d| d.flow == DeviceFlow::Render && d.id == s.endpoint_id)
                .filter(|_| device_error.is_none())
                .map_or(crate::communications::EndpointClass::Unknown, |d| {
                    if is_known_virtual_render(d) {
                        crate::communications::EndpointClass::Virtual
                    } else {
                        crate::communications::EndpointClass::Unknown
                    }
                });
            crate::communications::SessionDescriptor {
                executable: s.executable.as_deref(),
                active: s.state == "active",
                endpoint,
            }
        })
        .collect();
    let communications_virtual =
        crate::communications::communications_virtual(&descriptors, &marked, false);
    let listen = None;
    let findings = stream_safe::evaluate(Inputs {
        cable_mode,
        communications_virtual: communications_virtual.unwrap_or(false),
        default_output_virtual: default_output_virtual.unwrap_or(false),
        voice_monitor: state.settings.monitor_enabled && !state.stream_mode_active,
        soundboard_monitor: audio.soundboard_mix_settings().monitor_enabled
            && !state.stream_mode_active,
        listen,
    });
    let mut findings: Vec<FindingView> = findings
        .into_iter()
        .map(|f| FindingView {
            code: f.code,
            severity: match f.severity {
                Severity::Info => "info",
                Severity::Warning => "warning",
            },
            action: match f.action {
                Action::RetryExclusive => "retry_exclusive",
                Action::UsePhysicalOutput => "use_physical_output",
                Action::DisableVoiceMonitor => "disable_voice_monitor",
                Action::DisableSoundboardMonitor => "disable_soundboard_monitor",
                Action::DisableListen => "disable_listen",
                Action::InspectListen => "inspect_listen",
                Action::InspectCable => "inspect_cable",
            },
        })
        .collect();
    if communications_virtual.is_none() {
        findings.push(FindingView {
            code: "stream_safe.communications_unknown",
            severity: "warning",
            action: "inspect_output",
        });
    }
    if default_output_virtual.is_none() {
        findings.push(FindingView {
            code: "stream_safe.default_output_unknown",
            severity: "warning",
            action: "inspect_output",
        });
    }
    StreamSafeSnapshot {
        stream_mode_active: state.stream_mode_active,
        cable_mode: match cable_mode {
            CableMode::Exclusive => "exclusive",
            CableMode::Shared => "shared",
            CableMode::Unknown => "unknown",
        },
        default_output_virtual,
        communications_virtual,
        communications_executables: marked,
        listen,
        devices,
        device_error,
        sessions,
        session_error,
        sessions_complete: false,
        findings,
    }
}
/// Owns the COM snapshot worker; callers decide polling frequency and cache results.
pub struct RoutingService {
    worker: Worker,
    visible: Mutex<bool>,
    cache: Mutex<Cache>,
}
#[derive(Default)]
struct Cache {
    sessions: Vec<SessionView>,
    session_error: Option<String>,
    devices: Vec<AudioDevice>,
    device_error: Option<String>,
}
impl RoutingService {
    #[cfg(windows)]
    pub fn platform() -> Self {
        Self::new(fs_routing::WindowsBackend)
    }
    #[cfg(not(windows))]
    pub fn platform() -> Self {
        struct Unsupported;
        impl Backend for Unsupported {
            fn snapshot(&mut self) -> Result<Vec<Session>, String> {
                Err("Session enumeration is only available on Windows".into())
            }
        }
        Self::new(Unsupported)
    }
    pub fn new(backend: impl Backend) -> Self {
        Self {
            worker: Worker::spawn(backend),
            visible: Mutex::new(false),
            cache: Mutex::new(Cache {
                session_error: Some("Session snapshot not yet collected".into()),
                device_error: Some("Device snapshot not yet collected".into()),
                ..Cache::default()
            }),
        }
    }
    pub fn set_visible(&self, visible: bool) {
        let mut current = self.visible.lock().unwrap_or_else(PoisonError::into_inner);
        *current = visible;
        // Serialize this transition with refreshes, including any in-flight meter read.
        // A worker failure will be surfaced by the next refresh.
        let _ = self.worker.set_active(visible);
    }
    pub fn refresh_sessions(&self) {
        let visible = self.visible.lock().unwrap_or_else(PoisonError::into_inner);
        let result = if *visible {
            self.worker.refresh()
        } else {
            self.worker.refresh_identity().map(Some)
        };
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        match result {
            Ok(Some(sessions)) => {
                cache.sessions = sessions.into_iter().map(Into::into).collect();
                cache.session_error = None;
            }
            Ok(None) => {
                cache.sessions.clear();
                cache.session_error = Some("Session worker inactive".into());
            }
            Err(error) => {
                cache.sessions.clear();
                cache.session_error = Some(error);
            }
        }
    }
    pub fn refresh_devices(&self, audio: &AudioService) {
        let result = audio.list_devices();
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        match result {
            Ok(devices) => {
                cache.devices = devices;
                cache.device_error = None;
            }
            Err(error) => {
                cache.devices.clear();
                cache.device_error = Some(error.to_string());
            }
        }
    }
    pub fn snapshot(&self, audio: &mut AudioService) -> StreamSafeSnapshot {
        let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        make_snapshot(
            audio,
            cache.sessions.clone(),
            cache.session_error.clone(),
            cache.devices.clone(),
            cache.device_error.clone(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct CountingBackend {
        metered: Arc<AtomicUsize>,
        identity: Arc<AtomicUsize>,
    }
    impl Backend for CountingBackend {
        fn snapshot(&mut self) -> Result<Vec<Session>, String> {
            self.metered.fetch_add(1, Ordering::SeqCst);
            Ok(Vec::new())
        }
        fn snapshot_identity(&mut self) -> Result<Vec<Session>, String> {
            self.identity.fetch_add(1, Ordering::SeqCst);
            Ok(Vec::new())
        }
    }
    #[test]
    fn hidden_refresh_reads_identity_without_metering() {
        let metered = Arc::new(AtomicUsize::new(0));
        let identity = Arc::new(AtomicUsize::new(0));
        let routing = RoutingService::new(CountingBackend {
            metered: metered.clone(),
            identity: identity.clone(),
        });
        routing.refresh_sessions();
        assert_eq!(metered.load(Ordering::SeqCst), 0);
        assert_eq!(identity.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn visibility_switches_refresh_mode() {
        let metered = Arc::new(AtomicUsize::new(0));
        let identity = Arc::new(AtomicUsize::new(0));
        let routing = RoutingService::new(CountingBackend {
            metered: metered.clone(),
            identity: identity.clone(),
        });
        routing.set_visible(true);
        routing.refresh_sessions();
        assert_eq!(metered.load(Ordering::SeqCst), 1);
        routing.set_visible(false);
        routing.refresh_sessions();
        assert_eq!(metered.load(Ordering::SeqCst), 1);
        assert_eq!(identity.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn marked_active_session_on_virtual_endpoint_is_reported() {
        let mut audio = AudioService::new();
        audio
            .set_ui_prefs(serde_json::json!({"communications_executables": ["teams.exe"]}))
            .unwrap();
        let session = SessionView {
            endpoint_id: "cable".into(),
            endpoint_name: "Cable".into(),
            instance_id: "1".into(),
            pid: 1,
            executable: Some("Teams.EXE".into()),
            display_name: "Teams".into(),
            icon_png: None,
            state: "active",
            level: 0.0,
        };
        let device = AudioDevice {
            id: "cable".into(),
            name: "Cable".into(),
            flow: DeviceFlow::Render,
            is_default: false,
            kind: DeviceKind::VirtualCable,
        };
        let snapshot = make_snapshot(&mut audio, vec![session], None, vec![device], None);
        assert_eq!(snapshot.communications_virtual, Some(true));
        assert!(
            snapshot
                .findings
                .iter()
                .any(|finding| finding.code == "stream_safe.communications_virtual")
        );
        assert!(
            !snapshot
                .findings
                .iter()
                .any(|finding| finding.code == "stream_safe.communications_unknown")
        );
    }
    #[test]
    fn vb_cable_variant_outputs_are_reported_for_default_and_communications() {
        for name in [
            "CABLE-A Input (VB-Audio Cable A)",
            "CABLE-B Input (VB-Audio Cable B)",
            "CABLE-C Input (VB-Audio Cable C)",
            "CABLE-D Input (VB-Audio Cable D)",
            "Hi-Fi Cable Input (VB-Audio Hi-Fi Cable)",
        ] {
            let mut audio = AudioService::new();
            let device = AudioDevice {
                id: "cable".into(),
                name: name.into(),
                flow: DeviceFlow::Render,
                is_default: true,
                kind: DeviceKind::Other,
            };
            let session = SessionView {
                endpoint_id: "cable".into(),
                endpoint_name: name.into(),
                instance_id: "1".into(),
                pid: 1,
                executable: Some("discord.exe".into()),
                display_name: "Discord".into(),
                icon_png: None,
                state: "active",
                level: 0.0,
            };
            let snapshot = make_snapshot(&mut audio, vec![session], None, vec![device], None);
            assert_eq!(snapshot.default_output_virtual, Some(true), "{name}");
            assert_eq!(snapshot.communications_virtual, Some(true), "{name}");
            assert!(
                snapshot
                    .findings
                    .iter()
                    .any(|f| f.code == "stream_safe.default_output_virtual"),
                "{name}"
            );
            assert!(
                snapshot
                    .findings
                    .iter()
                    .any(|f| f.code == "stream_safe.communications_virtual"),
                "{name}"
            );
        }
    }
    #[test]
    fn unclassified_and_renamed_outputs_remain_unknown() {
        for name in [
            "My renamed cable",
            "Speakers (Realtek)",
            "CABLE-A Input (Other vendor)",
        ] {
            let device = AudioDevice {
                id: "output".into(),
                name: name.into(),
                flow: DeviceFlow::Render,
                is_default: true,
                kind: DeviceKind::Other,
            };
            let session = SessionView {
                endpoint_id: "output".into(),
                endpoint_name: name.into(),
                instance_id: "1".into(),
                pid: 1,
                executable: Some("discord.exe".into()),
                display_name: "Discord".into(),
                icon_png: None,
                state: "active",
                level: 0.0,
            };
            let snapshot = make_snapshot(
                &mut AudioService::new(),
                vec![session],
                None,
                vec![device],
                None,
            );
            assert_eq!(snapshot.default_output_virtual, None, "{name}");
            assert_eq!(snapshot.communications_virtual, None, "{name}");
            assert!(
                snapshot
                    .findings
                    .iter()
                    .any(|f| f.code == "stream_safe.default_output_unknown")
            );
            assert!(
                snapshot
                    .findings
                    .iter()
                    .any(|f| f.code == "stream_safe.communications_unknown")
            );
        }
    }
    #[test]
    fn device_error_invalidates_even_a_known_default_output() {
        let device = AudioDevice {
            id: "output".into(),
            name: "CABLE-A Input (VB-Audio Cable A)".into(),
            flow: DeviceFlow::Render,
            is_default: true,
            kind: DeviceKind::Other,
        };
        let snapshot = make_snapshot(
            &mut AudioService::new(),
            vec![],
            None,
            vec![device],
            Some("failed".into()),
        );
        assert_eq!(snapshot.default_output_virtual, None);
    }
    struct FailedBackend;
    impl Backend for FailedBackend {
        fn snapshot(&mut self) -> Result<Vec<Session>, String> {
            Err("session failure".into())
        }
        fn snapshot_identity(&mut self) -> Result<Vec<Session>, String> {
            Err("session failure".into())
        }
    }
    #[test]
    fn worker_failure_reaches_snapshot_without_stale_sessions() {
        let routing = RoutingService::new(FailedBackend);
        routing.refresh_sessions();
        let snapshot = routing.snapshot(&mut AudioService::new());
        assert!(snapshot.sessions.is_empty());
        assert_eq!(snapshot.session_error.as_deref(), Some("session failure"));
        assert!(!snapshot.sessions_complete);
    }
    #[test]
    fn missing_observations_are_explicitly_unknown() {
        let mut audio = crate::AudioService::new();
        let snapshot = make_snapshot(
            &mut audio,
            Vec::new(),
            Some("unavailable".into()),
            Vec::new(),
            Some("devices unavailable".into()),
        );
        assert_eq!(snapshot.cable_mode, "unknown");
        assert_eq!(snapshot.default_output_virtual, None);
        assert_eq!(snapshot.communications_virtual, None);
        assert!(
            snapshot
                .findings
                .iter()
                .any(|f| f.code == "stream_safe.communications_unknown")
        );
        assert!(
            snapshot
                .findings
                .iter()
                .any(|f| f.code == "stream_safe.default_output_unknown")
        );
        assert!(
            snapshot
                .findings
                .iter()
                .any(|f| f.code == "stream_safe.cable_unknown")
        );
        assert!(
            snapshot
                .findings
                .iter()
                .any(|f| f.code == "stream_safe.listen_unknown")
        );
        assert_eq!(snapshot.session_error.as_deref(), Some("unavailable"));
    }
}
