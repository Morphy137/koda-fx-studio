//! Read-only routing observations and Stream Safe policy adaptation.
use crate::{
    AudioDevice, AudioService,
    stream_safe::{self, Action, CableMode, Inputs, Severity},
};
use fs_audio_engine::{DeviceFlow, DeviceKind, EngineState, StreamMode as EngineStreamMode};
use fs_routing::{Backend, Observations, Session, SessionState, Worker};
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
    pub system_sounds: bool,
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
            system_sounds: s.system_sounds,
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
    /// Why a check could not complete (the failing call and its error code).
    pub detail: Option<String>,
}
#[derive(Debug, Clone, Serialize)]
pub struct StreamSafeSnapshot {
    pub stream_mode_active: bool,
    pub cable_mode: &'static str,
    pub default_output_id: Option<String>,
    pub default_output_error: Option<String>,
    pub communications_output_id: Option<String>,
    pub communications_output_error: Option<String>,
    pub default_output_virtual: Option<bool>,
    pub communications_output_virtual: Option<bool>,
    /// A communication app plays to a virtual cable; `None` when sessions cannot tell.
    pub communications_app_virtual: Option<bool>,
    pub communications_executables: Vec<String>,
    pub listen: Option<bool>,
    pub devices: Vec<AudioDevice>,
    pub device_error: Option<String>,
    pub sessions: Vec<SessionView>,
    pub session_error: Option<String>,
    /// Every active render endpoint and session was read (not an atomic inventory).
    pub sessions_complete: bool,
    /// What the latest enumeration skipped, each entry naming the endpoint or session.
    pub enumeration_failures: Vec<String>,
    pub findings: Vec<FindingView>,
}
/// Friendly names are heuristics, not driver identity: a renamed cable is classified
/// as physical. Exact matches avoid broad vendor/name guesses; Windows names can also
/// be spoofed, so a match is not proof of device identity. The existing engine kind is
/// also name-based and may use broader matching.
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

/// Classifies one render endpoint by ID. `Err` says why it could not be classified;
/// an endpoint present in the active render list and not a known cable is physical.
fn classify_render(
    devices: &[AudioDevice],
    device_error: Option<&str>,
    id: &str,
) -> Result<bool, String> {
    if let Some(error) = device_error {
        return Err(format!("device list: {error}"));
    }
    devices
        .iter()
        .find(|d| d.flow == DeviceFlow::Render && d.id == id)
        .map(is_known_virtual_render)
        .ok_or_else(|| format!("endpoint {id} is not in the active render device list"))
}

fn classify_role(
    role: Result<String, String>,
    devices: &[AudioDevice],
    device_error: Option<&str>,
) -> (Option<String>, Result<bool, String>) {
    match role {
        Ok(id) => {
            let class = classify_render(devices, device_error, &id);
            (Some(id), class)
        }
        Err(error) => (None, Err(error)),
    }
}

fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Problem => "problem",
    }
}

fn action_name(action: Action) -> &'static str {
    match action {
        Action::RetryExclusive => "retry_exclusive",
        Action::UsePhysicalOutput => "use_physical_output",
        Action::DisableVoiceMonitor => "disable_voice_monitor",
        Action::DisableSoundboardMonitor => "disable_soundboard_monitor",
        Action::DisableListen => "disable_listen",
        Action::InspectListen => "inspect_listen",
        Action::InspectCable => "inspect_cable",
        Action::InspectOutput => "inspect_output",
        Action::None => "none",
    }
}

fn build_snapshot(
    audio: &mut AudioService,
    observations: Observations,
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
    let device_error_ref = device_error.as_deref();
    let (default_output_id, default_output) =
        classify_role(observations.console, &devices, device_error_ref);
    let (communications_output_id, communications_output) =
        classify_role(observations.communications, &devices, device_error_ref);
    let sessions_complete = session_error.is_none() && observations.enumeration_failures.is_empty();
    let marked = audio.communications_executables();
    let descriptors: Vec<_> = sessions
        .iter()
        .map(|s| {
            use crate::communications::EndpointClass;
            let endpoint = match classify_render(&devices, device_error_ref, &s.endpoint_id) {
                Ok(true) => EndpointClass::Virtual,
                Ok(false) => EndpointClass::Physical,
                Err(_) => EndpointClass::Unknown,
            };
            crate::communications::SessionDescriptor {
                executable: s.executable.as_deref(),
                active: s.state == "active",
                endpoint,
            }
        })
        .collect();
    let communications_app_virtual =
        crate::communications::communications_virtual(&descriptors, &marked, sessions_complete);
    let listen = None;
    let findings = stream_safe::evaluate(Inputs {
        cable_mode,
        default_output_virtual: default_output.as_ref().ok().copied(),
        communications_output_virtual: communications_output.as_ref().ok().copied(),
        communications_app_virtual: communications_app_virtual == Some(true),
        sessions_complete,
        voice_monitor: state.settings.monitor_enabled && !state.stream_mode_active,
        soundboard_monitor: audio.soundboard_mix_settings().monitor_enabled
            && !state.stream_mode_active,
        listen,
    });
    let enumeration_detail = session_error
        .clone()
        .or_else(|| (!sessions_complete).then(|| observations.enumeration_failures.join("; ")));
    let findings = findings
        .into_iter()
        .map(|f| FindingView {
            code: f.code,
            severity: severity_name(f.severity),
            action: action_name(f.action),
            detail: match f.code {
                "stream_safe.default_output_unknown" => default_output.clone().err(),
                "stream_safe.communications_unknown" => communications_output.clone().err(),
                "stream_safe.sessions_incomplete" => enumeration_detail.clone(),
                _ => None,
            },
        })
        .collect();
    StreamSafeSnapshot {
        stream_mode_active: state.stream_mode_active,
        cable_mode: match cable_mode {
            CableMode::Exclusive => "exclusive",
            CableMode::Shared => "shared",
            CableMode::Unknown => "unknown",
        },
        default_output_virtual: default_output.as_ref().ok().copied(),
        default_output_error: default_output.err(),
        default_output_id,
        communications_output_virtual: communications_output.as_ref().ok().copied(),
        communications_output_error: communications_output.err(),
        communications_output_id,
        communications_app_virtual,
        communications_executables: marked,
        listen,
        devices,
        device_error,
        sessions,
        session_error,
        sessions_complete,
        enumeration_failures: observations.enumeration_failures,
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
    observations: Option<Observations>,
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
        // Read right after the snapshot so its enumeration failures describe it.
        let observations = self
            .worker
            .observations()
            .unwrap_or_else(Observations::failed);
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.observations = Some(observations);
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
        build_snapshot(
            audio,
            cache
                .observations
                .clone()
                .unwrap_or_else(|| Observations::failed("Default render roles not yet collected")),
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

    fn render(id: &str, name: &str, kind: DeviceKind) -> AudioDevice {
        AudioDevice {
            id: id.into(),
            name: name.into(),
            flow: DeviceFlow::Render,
            is_default: false,
            kind,
        }
    }
    fn session(endpoint: &str, executable: &str) -> SessionView {
        SessionView {
            endpoint_id: endpoint.into(),
            endpoint_name: endpoint.into(),
            instance_id: "1".into(),
            pid: 1,
            executable: Some(executable.into()),
            display_name: executable.into(),
            system_sounds: false,
            icon_png: None,
            state: "active",
            level: 0.0,
        }
    }
    fn roles(console: &str, communications: &str) -> Observations {
        Observations {
            console: Ok(console.into()),
            communications: Ok(communications.into()),
            enumeration_failures: Vec::new(),
        }
    }
    fn codes(snapshot: &StreamSafeSnapshot) -> Vec<&'static str> {
        snapshot.findings.iter().map(|f| f.code).collect()
    }
    fn finding<'a>(snapshot: &'a StreamSafeSnapshot, code: &str) -> Option<&'a FindingView> {
        snapshot.findings.iter().find(|f| f.code == code)
    }

    #[test]
    fn physical_role_outputs_are_known_not_unknown() {
        // Regression: a resolved physical output used to map to "unknown".
        let snapshot = build_snapshot(
            &mut AudioService::new(),
            roles("headphones", "headphones"),
            vec![],
            None,
            vec![render("headphones", "Headphones (USB)", DeviceKind::Other)],
            None,
        );
        assert_eq!(snapshot.default_output_virtual, Some(false));
        assert_eq!(snapshot.communications_output_virtual, Some(false));
        assert_eq!(snapshot.communications_app_virtual, Some(false));
        assert!(snapshot.sessions_complete);
        let found = codes(&snapshot);
        for unexpected in [
            "stream_safe.default_output_unknown",
            "stream_safe.communications_unknown",
            "stream_safe.sessions_incomplete",
        ] {
            assert!(!found.contains(&unexpected), "{found:?}");
        }
    }

    #[test]
    fn role_ids_select_classification_independently() {
        let devices = vec![
            render("headphones", "Headphones", DeviceKind::Other),
            render("cable", "CABLE Input", DeviceKind::VirtualCable),
        ];
        let snapshot = build_snapshot(
            &mut AudioService::new(),
            roles("headphones", "cable"),
            vec![],
            None,
            devices,
            None,
        );
        assert_eq!(snapshot.default_output_virtual, Some(false));
        assert_eq!(snapshot.communications_output_virtual, Some(true));
        assert_eq!(snapshot.communications_output_id.as_deref(), Some("cable"));
        let problem = finding(&snapshot, "stream_safe.communications_virtual").unwrap();
        assert_eq!(problem.severity, "problem");
        assert_eq!(problem.action, "use_physical_output");
        assert!(finding(&snapshot, "stream_safe.default_output_virtual").is_none());
    }

    #[test]
    fn failed_role_lookup_reports_the_error_code() {
        let snapshot = build_snapshot(
            &mut AudioService::new(),
            Observations {
                console: Ok("headphones".into()),
                communications: Err("GetDefaultAudioEndpoint 0x80070490: Element not found.".into()),
                enumeration_failures: Vec::new(),
            },
            vec![],
            None,
            vec![render("headphones", "Headphones", DeviceKind::Other)],
            None,
        );
        assert_eq!(snapshot.default_output_virtual, Some(false));
        assert_eq!(snapshot.communications_output_virtual, None);
        let unknown = finding(&snapshot, "stream_safe.communications_unknown").unwrap();
        assert_eq!(unknown.severity, "warning");
        assert!(unknown.detail.as_deref().unwrap().contains("0x80070490"));
        assert!(finding(&snapshot, "stream_safe.default_output_unknown").is_none());
    }

    #[test]
    fn device_list_failure_makes_roles_unknown_with_reason() {
        let snapshot = build_snapshot(
            &mut AudioService::new(),
            roles("cable", "cable"),
            vec![],
            None,
            vec![render("cable", "CABLE Input", DeviceKind::VirtualCable)],
            Some("enumerate failed".into()),
        );
        assert_eq!(snapshot.default_output_virtual, None);
        let unknown = finding(&snapshot, "stream_safe.default_output_unknown").unwrap();
        assert_eq!(
            unknown.detail.as_deref(),
            Some("device list: enumerate failed")
        );
    }

    #[test]
    fn enumeration_failures_name_what_failed() {
        let snapshot = build_snapshot(
            &mut AudioService::new(),
            Observations {
                enumeration_failures: vec!["Speakers: session manager: 0x88890004".into()],
                ..roles("headphones", "headphones")
            },
            vec![],
            None,
            vec![render("headphones", "Headphones", DeviceKind::Other)],
            None,
        );
        assert!(!snapshot.sessions_complete);
        let notice = finding(&snapshot, "stream_safe.sessions_incomplete").unwrap();
        assert_eq!(notice.action, "none");
        assert_eq!(
            notice.detail.as_deref(),
            Some("Speakers: session manager: 0x88890004")
        );
    }

    #[test]
    fn marked_active_session_on_virtual_endpoint_is_reported() {
        let mut audio = AudioService::new();
        audio
            .set_ui_prefs(serde_json::json!({"communications_executables": ["teams.exe"]}))
            .unwrap();
        let snapshot = build_snapshot(
            &mut audio,
            roles("headphones", "headphones"),
            vec![session("cable", "Teams.EXE")],
            None,
            vec![
                render("headphones", "Headphones", DeviceKind::Other),
                render("cable", "CABLE Input", DeviceKind::VirtualCable),
            ],
            None,
        );
        assert_eq!(snapshot.communications_app_virtual, Some(true));
        assert!(finding(&snapshot, "stream_safe.communications_app_virtual").is_some());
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
            let snapshot = build_snapshot(
                &mut AudioService::new(),
                roles("cable", "cable"),
                vec![session("cable", "discord.exe")],
                None,
                vec![render("cable", name, DeviceKind::Other)],
                None,
            );
            assert_eq!(snapshot.default_output_virtual, Some(true), "{name}");
            assert_eq!(snapshot.communications_output_virtual, Some(true), "{name}");
            assert_eq!(snapshot.communications_app_virtual, Some(true), "{name}");
        }
    }

    #[test]
    fn missing_observations_are_explicitly_unknown() {
        let snapshot = build_snapshot(
            &mut AudioService::new(),
            Observations::failed("worker gone"),
            Vec::new(),
            Some("unavailable".into()),
            Vec::new(),
            Some("devices unavailable".into()),
        );
        assert_eq!(snapshot.cable_mode, "unknown");
        assert_eq!(snapshot.default_output_virtual, None);
        assert_eq!(snapshot.communications_output_virtual, None);
        assert_eq!(snapshot.communications_app_virtual, None);
        assert_eq!(
            finding(&snapshot, "stream_safe.default_output_unknown")
                .and_then(|f| f.detail.as_deref()),
            Some("worker gone")
        );
        assert_eq!(
            finding(&snapshot, "stream_safe.sessions_incomplete").and_then(|f| f.detail.as_deref()),
            Some("unavailable")
        );
        for code in ["stream_safe.cable_unknown", "stream_safe.listen_unknown"] {
            assert!(finding(&snapshot, code).is_some(), "{code}");
        }
    }

    struct RolesBackend;
    impl Backend for RolesBackend {
        fn snapshot(&mut self) -> Result<Vec<Session>, String> {
            Ok(vec![])
        }
        fn snapshot_identity(&mut self) -> Result<Vec<Session>, String> {
            Ok(vec![])
        }
        fn observations(&mut self) -> Observations {
            Observations {
                console: Ok("headphones".into()),
                communications: Err("GetDefaultAudioEndpoint 0x80070490".into()),
                enumeration_failures: Vec::new(),
            }
        }
    }
    #[test]
    fn worker_observations_reach_the_snapshot() {
        let routing = RoutingService::new(RolesBackend);
        routing.refresh_sessions();
        let snapshot = routing.snapshot(&mut AudioService::new());
        assert!(snapshot.sessions_complete);
        assert_eq!(snapshot.default_output_id.as_deref(), Some("headphones"));
        assert_eq!(snapshot.communications_output_id, None);
        assert_eq!(
            snapshot.communications_output_error.as_deref(),
            Some("GetDefaultAudioEndpoint 0x80070490")
        );
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "read-only inspection of the current Windows audio endpoints"]
    fn live_role_observations_map_to_render_inventory() {
        let routing = RoutingService::platform();
        let mut audio = AudioService::new();
        routing.refresh_sessions();
        routing.refresh_devices(&audio);
        let snapshot = routing.snapshot(&mut audio);
        println!(
            "console={:?} virtual={:?} error={:?}; communications={:?} virtual={:?} error={:?}",
            snapshot.default_output_id,
            snapshot.default_output_virtual,
            snapshot.default_output_error,
            snapshot.communications_output_id,
            snapshot.communications_output_virtual,
            snapshot.communications_output_error,
        );
        println!(
            "sessions={} complete={} failures={:?} session_error={:?} device_error={:?}",
            snapshot.sessions.len(),
            snapshot.sessions_complete,
            snapshot.enumeration_failures,
            snapshot.session_error,
            snapshot.device_error
        );
        for s in &snapshot.sessions {
            println!(
                "  {:?} exe={:?} system={} on {}",
                s.display_name, s.executable, s.system_sounds, s.endpoint_name
            );
        }
        for f in &snapshot.findings {
            println!("  finding {} {} {:?}", f.severity, f.code, f.detail);
        }
        assert!(snapshot.default_output_virtual.is_some());
        assert!(snapshot.communications_output_virtual.is_some());
    }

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
}
