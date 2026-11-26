//! Read-only routing observations and Stream Safe policy adaptation.
use crate::app_routing::{self, RouteState, RoutingView, SessionRoute};
use crate::{
    AudioDevice, AudioService, ServiceError,
    stream_safe::{self, Action, CableMode, Inputs, Severity},
};
use fs_audio_engine::{DeviceFlow, DeviceKind, EngineState, StreamMode as EngineStreamMode};
use fs_routing::policy::{AppRoutePolicy, RouteError, RouteSupport, RouteWorker};
use fs_routing::{Backend, ListenReading, Observations, Session, SessionState, Worker};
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
    /// Where the process plays as Windows persists it; filled in by the snapshot.
    pub route: SessionRoute,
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
            route: SessionRoute::default(),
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
    /// Per-application output routing and the Stream mix option.
    pub routing: RoutingView,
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
                // 16-channel inputs of the same cables: the engine never opens them, but
                // what plays there reaches the cable output (the microphone) all the same.
                "CABLE In 16ch (VB-Audio Virtual Cable)",
                "CABLE-A In 16ch (VB-Audio Cable A)",
                "CABLE-B In 16ch (VB-Audio Cable B)",
                "CABLE-C In 16ch (VB-Audio Cable C)",
                "CABLE-D In 16ch (VB-Audio Cable D)",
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

#[allow(clippy::too_many_arguments)] // one cached input per argument, grouped only by this call
fn build_snapshot(
    audio: &mut AudioService,
    observations: Observations,
    mut sessions: Vec<SessionView>,
    session_error: Option<String>,
    devices: Vec<AudioDevice>,
    device_error: Option<String>,
    routes: &RouteState,
    listen_readings: &Result<Vec<ListenReading>, String>,
) -> StreamSafeSnapshot {
    let targets = app_routing::targets(&devices, is_known_virtual_render);
    for session in &mut sessions {
        session.route =
            app_routing::session_route(routes, &targets, session.pid, session.system_sounds);
    }
    let routed_virtual = app_routing::routed_to_virtual(
        sessions.iter().map(|s| (s.display_name.as_str(), &s.route)),
        &targets,
    );
    let routing = app_routing::routing_view(routes, targets, &devices);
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
    let active_capture_id = state
        .settings
        .capture_device_id
        .as_deref()
        .or_else(|| fs_audio_engine::default_capture_device(&devices).map(|d| d.id.as_str()));
    let listen_verdict = crate::listen::evaluate(
        listen_readings,
        &devices,
        active_capture_id,
        device_error_ref,
    );
    let listen = listen_verdict.listen;
    let findings = stream_safe::evaluate(Inputs {
        cable_mode,
        default_output_virtual: default_output.as_ref().ok().copied(),
        communications_output_virtual: communications_output.as_ref().ok().copied(),
        communications_app_virtual: communications_app_virtual == Some(true),
        sessions_complete,
        app_routed_virtual: !routed_virtual.is_empty(),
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
                "stream_safe.app_routed_virtual" => Some(routed_virtual.join(", ")),
                "stream_safe.listen_enabled" => listen_verdict.detail.clone(),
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
        routing,
        findings,
    }
}
/// Routing facts compared between refreshes to detect a route or output change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingSignature {
    pub support: RouteSupport,
    /// Persisted override per process (`None`: Windows default).
    pub routes: Vec<(u32, Option<String>)>,
    /// Active output IDs.
    pub outputs: Vec<String>,
}
/// Owns the COM snapshot worker; callers decide polling frequency and cache results.
pub struct RoutingService {
    worker: Worker,
    /// Per-application output policy on its own thread (never the audio thread).
    routes: RouteWorker,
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
    routes: RouteState,
    /// `None` until the first read.
    listen: Option<Result<Vec<ListenReading>, String>>,
}
impl RoutingService {
    #[cfg(windows)]
    pub fn platform() -> Self {
        Self::with_policy(
            fs_routing::WindowsBackend,
            fs_routing::WindowsPolicy::default,
        )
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
    /// Sessions only; per-application routing reports unsupported.
    pub fn new(backend: impl Backend) -> Self {
        Self::with_policy(backend, || {
            fs_routing::policy::UnsupportedPolicy(
                "per-app routing is only available on Windows".into(),
            )
        })
    }
    /// `policy` is created on the routing worker thread.
    pub fn with_policy<P: AppRoutePolicy>(
        backend: impl Backend,
        policy: impl FnOnce() -> P + Send + 'static,
    ) -> Self {
        Self {
            worker: Worker::spawn(backend),
            routes: RouteWorker::spawn(policy),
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
    /// Re-reads "Listen to this device" of the capture endpoints (read-only).
    pub fn refresh_listen(&self) {
        let readings = self.worker.listen_readings();
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.listen = Some(readings);
    }
    /// Re-reads the endpoints. Needs no service, so it never holds the service lock.
    pub fn refresh_devices(&self) {
        let result = AudioService::list_devices();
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
            &cache.routes,
            &cache
                .listen
                .clone()
                .unwrap_or_else(|| Err("Listen state not yet collected".into())),
        )
    }

    /// Probes support (once) and reads back the persisted route of every application
    /// session's process. Windows keeps the routes; this is a read, not a copy to keep.
    pub fn refresh_routes(&self) {
        let support = self.routes.support();
        let pids = {
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            cache.routes.support = support.clone();
            let own = cache.routes.own_pid;
            let mut pids: Vec<u32> = cache
                .sessions
                .iter()
                .filter(|s| !s.system_sounds && s.pid != 0 && s.pid != own)
                .map(|s| s.pid)
                .collect();
            pids.sort_unstable();
            pids.dedup();
            pids
        };
        if !matches!(support, RouteSupport::Supported(_)) {
            return;
        }
        let result = self.routes.get_many(&pids);
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.routes.support = self.routes.support();
        cache.routes.routes = match result {
            Ok(routes) => routes.into_iter().map(|r| (r.pid, r.endpoint_id)).collect(),
            Err(_) => Default::default(),
        };
    }

    /// Sends one application to `endpoint_id`, or back to the Windows default (`None`).
    /// Only from an explicit user action; the process must be a listed application
    /// session (never system sounds or this app) and the endpoint an active output.
    pub fn set_app_route(&self, pid: u32, endpoint_id: Option<String>) -> Result<(), ServiceError> {
        {
            let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            let listed = cache
                .sessions
                .iter()
                .any(|s| s.pid == pid && !s.system_sounds);
            if !listed || pid == 0 || pid == cache.routes.own_pid {
                return Err(ServiceError::RouteNotRoutable);
            }
            if let Some(id) = &endpoint_id {
                let active = cache
                    .devices
                    .iter()
                    .any(|d| d.flow == fs_audio_engine::DeviceFlow::Render && &d.id == id);
                if !active {
                    return Err(ServiceError::RouteUnknownDevice(id.clone()));
                }
            }
        }
        if let RouteSupport::Unsupported(reason) = self.routes.support() {
            return Err(ServiceError::RouteUnsupported(reason));
        }
        let result = self.routes.set(pid, endpoint_id);
        self.after_route_change();
        result.map_err(|error| match error {
            RouteError::Process(reason) => ServiceError::RouteProcessUnavailable(reason),
            RouteError::Policy(reason) => ServiceError::RouteUnsupported(reason),
        })
    }

    /// Resets every application on this machine to the Windows default output, the same
    /// as "Reset" on the Windows volume mixer page.
    pub fn clear_all_routes(&self) -> Result<(), ServiceError> {
        if let RouteSupport::Unsupported(reason) = self.routes.support() {
            return Err(ServiceError::RouteUnsupported(reason));
        }
        let result = self.routes.clear_all();
        self.after_route_change();
        result.map_err(ServiceError::RouteUnsupported)
    }

    /// Windows moves the application's streams itself; re-read sessions and routes so
    /// the snapshot (and the Stream Safe findings built from it) match at once.
    fn after_route_change(&self) {
        self.refresh_sessions();
        self.refresh_routes();
    }

    /// What the publisher compares to decide whether routing changed.
    pub fn routing_signature(&self) -> RoutingSignature {
        let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let mut routes: Vec<_> = cache
            .routes
            .routes
            .iter()
            .map(|(pid, r)| (*pid, r.clone().ok().flatten()))
            .collect();
        routes.sort();
        let devices = cache
            .devices
            .iter()
            .filter(|d| d.flow == fs_audio_engine::DeviceFlow::Render)
            .map(|d| d.id.clone())
            .collect();
        RoutingSignature {
            support: cache.routes.support.clone(),
            routes,
            outputs: devices,
        }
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
            profile: None,
            output_risk: None,
            usb_key: None,
        }
    }
    fn unread_listen() -> Result<Vec<ListenReading>, String> {
        Err("not read".into())
    }
    fn capture(id: &str, name: &str, kind: DeviceKind) -> AudioDevice {
        AudioDevice {
            flow: DeviceFlow::Capture,
            is_default: true,
            ..render(id, name, kind)
        }
    }
    fn listen_on(id: &str) -> ListenReading {
        ListenReading {
            endpoint_id: id.into(),
            name: id.into(),
            setting: Ok(fs_routing::ListenSetting {
                enabled: true,
                target_id: Some("headphones".into()),
            }),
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
            route: SessionRoute::default(),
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
            &RouteState::default(),
            &unread_listen(),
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
            &RouteState::default(),
            &unread_listen(),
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
            &RouteState::default(),
            &unread_listen(),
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
            &RouteState::default(),
            &unread_listen(),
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
            &RouteState::default(),
            &unread_listen(),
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
            &RouteState::default(),
            &unread_listen(),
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
            "CABLE In 16ch (VB-Audio Virtual Cable)",
            "CABLE-A In 16ch (VB-Audio Cable A)",
        ] {
            let snapshot = build_snapshot(
                &mut AudioService::new(),
                roles("cable", "cable"),
                vec![session("cable", "discord.exe")],
                None,
                vec![render("cable", name, DeviceKind::Other)],
                None,
                &RouteState::default(),
                &unread_listen(),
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
            &RouteState::default(),
            &unread_listen(),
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

    #[test]
    fn listen_on_the_microphone_is_a_problem_naming_the_device() {
        let snapshot = build_snapshot(
            &mut AudioService::new(),
            roles("headphones", "headphones"),
            vec![],
            None,
            vec![
                render("headphones", "Headphones", DeviceKind::Other),
                capture("mic", "USB Microphone", DeviceKind::Microphone),
            ],
            None,
            &RouteState::default(),
            &Ok(vec![listen_on("mic")]),
        );
        assert_eq!(snapshot.listen, Some(true));
        let problem = finding(&snapshot, "stream_safe.listen_enabled").unwrap();
        assert_eq!(problem.severity, "problem");
        assert_eq!(problem.action, "disable_listen");
        assert_eq!(
            problem.detail.as_deref(),
            Some("USB Microphone \u{2192} Headphones")
        );
        assert!(finding(&snapshot, "stream_safe.listen_unknown").is_none());
    }

    #[test]
    fn listen_off_everywhere_has_no_listen_finding() {
        let snapshot = build_snapshot(
            &mut AudioService::new(),
            roles("headphones", "headphones"),
            vec![],
            None,
            vec![
                render("headphones", "Headphones", DeviceKind::Other),
                capture("mic", "USB Microphone", DeviceKind::Microphone),
            ],
            None,
            &RouteState::default(),
            &Ok(vec![ListenReading {
                endpoint_id: "mic".into(),
                name: "mic".into(),
                setting: Ok(fs_routing::ListenSetting {
                    enabled: false,
                    target_id: None,
                }),
            }]),
        );
        assert_eq!(snapshot.listen, Some(false));
        assert!(finding(&snapshot, "stream_safe.listen_enabled").is_none());
        assert!(finding(&snapshot, "stream_safe.listen_unknown").is_none());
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
        routing.refresh_devices();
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

    // Per-app routing over the fake policy. The backend plays each process where the
    // fake says it is routed, the way Windows moves an application's streams.
    const SPOTIFY: u32 = 7;
    const SYSTEM: u32 = 9;
    struct RoutedBackend(fs_routing::policy::FakePolicy);
    impl RoutedBackend {
        fn sessions(&self) -> Vec<Session> {
            let session = |pid: u32, executable: &str, system_sounds: bool| {
                let endpoint = self
                    .0
                    .route(pid, fs_routing::policy::RouteRole::Multimedia)
                    .unwrap_or_else(|| "hp".into());
                Session {
                    endpoint_name: endpoint.clone(),
                    endpoint_id: endpoint,
                    instance_id: format!("{pid}"),
                    pid,
                    executable: Some(executable.into()),
                    display_name: executable.into(),
                    system_sounds,
                    icon_png: None,
                    state: SessionState::Active,
                    level: 0.0,
                }
            };
            vec![
                session(SPOTIFY, "Spotify.exe", false),
                session(SYSTEM, "svchost.exe", true),
            ]
        }
    }
    impl Backend for RoutedBackend {
        fn snapshot(&mut self) -> Result<Vec<Session>, String> {
            Ok(self.sessions())
        }
        fn snapshot_identity(&mut self) -> Result<Vec<Session>, String> {
            Ok(self.sessions())
        }
        fn observations(&mut self) -> Observations {
            roles("hp", "hp")
        }
    }
    fn routed_service(fake: &fs_routing::policy::FakePolicy) -> RoutingService {
        let policy = fake.clone();
        let routing = RoutingService::with_policy(RoutedBackend(fake.clone()), move || policy);
        {
            let mut cache = routing.cache.lock().unwrap_or_else(PoisonError::into_inner);
            cache.devices = vec![
                render("hp", "Headphones", DeviceKind::Other),
                render(
                    "cable",
                    "CABLE Input (VB-Audio Virtual Cable)",
                    DeviceKind::VirtualCable,
                ),
            ];
            cache.device_error = None;
        }
        routing.refresh_sessions();
        routing.refresh_routes();
        routing
    }
    fn spotify(snapshot: &StreamSafeSnapshot) -> &SessionView {
        snapshot
            .sessions
            .iter()
            .find(|s| s.pid == SPOTIFY)
            .expect("spotify session")
    }

    #[test]
    fn routing_an_app_to_a_cable_updates_route_and_findings_at_once() {
        let fake = fs_routing::policy::FakePolicy::default();
        let routing = routed_service(&fake);
        let mut audio = AudioService::new();
        let before = routing.snapshot(&mut audio);
        assert_eq!(before.routing.status, "supported");
        assert_eq!(before.routing.targets.len(), 2);
        assert!(spotify(&before).route.routable);
        assert_eq!(spotify(&before).route.override_id, None);
        assert!(finding(&before, "stream_safe.app_routed_virtual").is_none());

        routing
            .set_app_route(SPOTIFY, Some("cable".into()))
            .expect("route");
        let after = routing.snapshot(&mut audio);
        assert_eq!(spotify(&after).endpoint_id, "cable");
        assert_eq!(spotify(&after).route.override_id.as_deref(), Some("cable"));
        let warning = finding(&after, "stream_safe.app_routed_virtual").expect("finding");
        assert_eq!(warning.severity, "warning");
        assert_eq!(warning.detail.as_deref(), Some("Spotify.exe"));

        routing.set_app_route(SPOTIFY, None).expect("reset");
        let reset = routing.snapshot(&mut audio);
        assert_eq!(spotify(&reset).endpoint_id, "hp");
        assert_eq!(spotify(&reset).route.override_id, None);
        assert!(finding(&reset, "stream_safe.app_routed_virtual").is_none());
    }

    #[test]
    fn a_communication_app_routed_to_a_cable_is_a_problem() {
        let fake = fs_routing::policy::FakePolicy::default();
        let routing = routed_service(&fake);
        let mut audio = AudioService::new();
        audio
            .set_communications_executables(vec!["Spotify.exe".into()])
            .expect("mark");
        routing
            .set_app_route(SPOTIFY, Some("cable".into()))
            .expect("route");
        let snapshot = routing.snapshot(&mut audio);
        let problem = finding(&snapshot, "stream_safe.communications_app_virtual");
        assert_eq!(problem.map(|f| f.severity), Some("problem"));
    }

    #[test]
    fn system_sounds_this_app_and_unknown_outputs_are_refused() {
        let fake = fs_routing::policy::FakePolicy::default();
        let routing = routed_service(&fake);
        let own = std::process::id();
        for pid in [SYSTEM, own, 0, 4242] {
            assert!(matches!(
                routing.set_app_route(pid, Some("hp".into())),
                Err(ServiceError::RouteNotRoutable)
            ));
        }
        assert!(matches!(
            routing.set_app_route(SPOTIFY, Some("gone".into())),
            Err(ServiceError::RouteUnknownDevice(_))
        ));
        assert!(fake.calls().iter().all(|c| !c.starts_with("set")));
        let snapshot = routing.snapshot(&mut AudioService::new());
        let system = snapshot
            .sessions
            .iter()
            .find(|s| s.pid == SYSTEM)
            .expect("system");
        assert!(!system.route.routable);
    }

    #[test]
    fn reset_all_clears_every_route() {
        let fake = fs_routing::policy::FakePolicy::default();
        let routing = routed_service(&fake);
        routing
            .set_app_route(SPOTIFY, Some("cable".into()))
            .expect("route");
        routing.clear_all_routes().expect("reset all");
        assert!(fake.calls().contains(&"clear_all".to_owned()));
        let snapshot = routing.snapshot(&mut AudioService::new());
        assert_eq!(spotify(&snapshot).route.override_id, None);
        assert_eq!(spotify(&snapshot).endpoint_id, "hp");
    }

    #[test]
    fn unavailable_api_falls_back_to_unsupported_with_reason() {
        let fake = fs_routing::policy::FakePolicy::default();
        fake.fail_probe("activate Windows.Media.Internal.AudioPolicyConfig: 0x80004002");
        let routing = routed_service(&fake);
        let snapshot = routing.snapshot(&mut AudioService::new());
        assert_eq!(snapshot.routing.status, "unsupported");
        assert!(
            snapshot
                .routing
                .reason
                .as_deref()
                .unwrap_or("")
                .contains("0x80004002")
        );
        assert!(!spotify(&snapshot).route.routable);
        assert!(matches!(
            routing.set_app_route(SPOTIFY, Some("hp".into())),
            Err(ServiceError::RouteUnsupported(_))
        ));
        assert!(matches!(
            routing.clear_all_routes(),
            Err(ServiceError::RouteUnsupported(_))
        ));
    }

    #[test]
    fn a_policy_failure_mid_session_turns_routing_off() {
        let fake = fs_routing::policy::FakePolicy::default();
        let routing = routed_service(&fake);
        fake.fail_calls("0x80004005: Unspecified error");
        assert!(matches!(
            routing.set_app_route(SPOTIFY, Some("hp".into())),
            Err(ServiceError::RouteUnsupported(_))
        ));
        let snapshot = routing.snapshot(&mut AudioService::new());
        assert_eq!(snapshot.routing.status, "unsupported");
        assert!(!spotify(&snapshot).route.routable);
    }

    #[test]
    fn routing_signature_changes_with_routes() {
        let fake = fs_routing::policy::FakePolicy::default();
        let routing = routed_service(&fake);
        let before = routing.routing_signature();
        routing
            .set_app_route(SPOTIFY, Some("hp".into()))
            .expect("route");
        assert_ne!(routing.routing_signature(), before);
    }

    /// Real machine, end to end through this service: moves an open browser's output to
    /// another active output and back. Run with a browser open (playing or not):
    /// `cargo test -p fs-core-service --lib live_browser_route -- --ignored --nocapture`.
    /// Changes: only that browser's per-app output, for about a second; the original is
    /// restored on drop, even when an assertion fails. Skips when no browser is open.
    #[cfg(windows)]
    #[test]
    #[ignore = "real machine: briefly reroutes an open browser and restores it"]
    fn live_browser_route_round_trip() {
        const BROWSERS: [&str; 4] = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe"];
        struct Restore<'a> {
            routing: &'a RoutingService,
            pid: u32,
            original: Option<String>,
        }
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                let _ = self.routing.set_app_route(self.pid, self.original.clone());
            }
        }
        let routing = RoutingService::platform();
        let mut audio = AudioService::new();
        routing.refresh_devices();
        routing.refresh_sessions();
        routing.refresh_routes();
        let snapshot = routing.snapshot(&mut audio);
        println!(
            "routing status={} build={:?} variant={:?} reason={:?}",
            snapshot.routing.status,
            snapshot.routing.build,
            snapshot.routing.variant,
            snapshot.routing.reason
        );
        assert_eq!(snapshot.routing.status, "supported");
        let Some(browser) = snapshot.sessions.iter().find(|s| {
            s.route.routable
                && s.executable
                    .as_deref()
                    .is_some_and(|e| BROWSERS.iter().any(|b| e.eq_ignore_ascii_case(b)))
        }) else {
            println!("skipped: no routable browser session");
            return;
        };
        let original = browser.route.override_id.clone();
        let target = snapshot
            .routing
            .targets
            .iter()
            .find(|t| {
                !t.is_virtual && Some(&t.id) != original.as_ref() && t.id != browser.endpoint_id
            })
            .expect("another physical output")
            .clone();
        println!(
            "{} (pid {}) plays on {}; override {:?}; routing to {}",
            browser.display_name, browser.pid, browser.endpoint_name, original, target.name
        );
        let guard = Restore {
            routing: &routing,
            pid: browser.pid,
            original,
        };
        routing
            .set_app_route(guard.pid, Some(target.id.clone()))
            .expect("route");
        let routed = routing.snapshot(&mut audio);
        let sessions: Vec<_> = routed
            .sessions
            .iter()
            .filter(|s| s.pid == guard.pid)
            .collect();
        for s in &sessions {
            println!(
                "  after: session on {} override {:?}",
                s.endpoint_name, s.route.override_id
            );
        }
        assert!(
            sessions
                .iter()
                .all(|s| s.route.override_id.as_deref() == Some(target.id.as_str()))
        );
        routing
            .set_app_route(guard.pid, guard.original.clone())
            .expect("restore");
        let restored = routing.snapshot(&mut audio);
        assert!(
            restored
                .sessions
                .iter()
                .filter(|s| s.pid == guard.pid)
                .all(|s| s.route.override_id == guard.original)
        );
        drop(guard);
    }
}
