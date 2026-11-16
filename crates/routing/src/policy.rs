//! Per-application output routing: which render endpoint Windows uses for one process.
//!
//! Windows has no documented API for this. The Windows implementation
//! (`windows_policy.rs`) uses the undocumented `IAudioPolicyConfig` WinRT factory, so
//! everything here treats it as optional: any failure turns the feature into
//! [`RouteSupport::Unsupported`] for the rest of the session and callers fall back to
//! the manual Windows settings page. Routes are persisted by Windows itself; nothing
//! here stores a copy.
//!
//! All policy calls run on a dedicated [`RouteWorker`] thread with timeouts, so a hung
//! or misbehaving system component cannot block session enumeration, the UI or the
//! audio thread.

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// First Windows build whose factory uses the "21H2" interface ID (EarTrumpet's
/// `OSVersions.Version21H2`, a pre-release Windows 11 build).
pub const FIRST_21H2_BUILD: u32 = 21_390;
/// Oldest build this app supports (Windows 10 2004). Older builds are "unknown".
pub const MIN_SUPPORTED_BUILD: u32 = 19_041;
/// How long one policy call may take before the feature is declared unsupported.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(3);

/// `IAudioPolicyConfig` expects and returns full device-interface paths, not MMDevice IDs.
const MMDEVAPI_PREFIX: &str = r"\\?\SWD#MMDEVAPI#";
/// `DEVINTERFACE_AUDIO_RENDER`.
const RENDER_INTERFACE_SUFFIX: &str = "#{e6327cad-dcec-4949-ae8a-991e976a79d2}";

/// The Windows audio role a route applies to (`ERole`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RouteRole {
    Console,
    Multimedia,
    Communications,
}

/// Roles set and cleared together, as the Windows "App volume and device preferences"
/// page and EarTrumpet do. Communications follows the Windows communications default.
pub const ROUTED_ROLES: [RouteRole; 2] = [RouteRole::Console, RouteRole::Multimedia];
/// The role read back to show where an application plays.
pub const READ_ROLE: RouteRole = RouteRole::Multimedia;

/// Which interface declaration matches this Windows build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyVariant {
    /// Builds 19041 to 21389 (Windows 10 2004 through 22H2).
    Downlevel,
    /// Builds 21390 and later (Windows 11).
    Win21H2,
}

impl PolicyVariant {
    pub fn name(self) -> &'static str {
        match self {
            Self::Downlevel => "downlevel",
            Self::Win21H2 => "21h2",
        }
    }
}

/// Picks the interface for a Windows build; `Err` explains why the build is unknown.
pub fn select_variant(build: u32) -> Result<PolicyVariant, String> {
    if build < MIN_SUPPORTED_BUILD {
        return Err(format!(
            "Windows build {build} is older than {MIN_SUPPORTED_BUILD}; its audio policy interface is unknown"
        ));
    }
    Ok(if build < FIRST_21H2_BUILD {
        PolicyVariant::Downlevel
    } else {
        PolicyVariant::Win21H2
    })
}

/// MMDevice endpoint ID → the device-interface path `SetPersistedDefaultAudioEndpoint` takes.
pub fn pack_render_id(endpoint_id: &str) -> String {
    format!("{MMDEVAPI_PREFIX}{endpoint_id}{RENDER_INTERFACE_SUFFIX}")
}

/// Device-interface path from `GetPersistedDefaultAudioEndpoint` → MMDevice endpoint ID.
/// An empty value means "no override" (the application follows the Windows default).
pub fn unpack_render_id(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let id = raw.strip_prefix(MMDEVAPI_PREFIX).unwrap_or(raw);
    let id = id.strip_suffix(RENDER_INTERFACE_SUFFIX).unwrap_or(id);
    Some(id.to_owned())
}

/// What the probe found on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SupportInfo {
    pub build: u32,
    pub variant: PolicyVariant,
}

/// Whether per-application routing can be used here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteSupport {
    /// Not probed yet.
    Pending,
    Supported(SupportInfo),
    /// The reason, naming the failed step and its error code.
    Unsupported(String),
}

/// Why a get or set failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteError {
    /// This process cannot be routed: it has no audio context in Windows (it never
    /// opened an audio stream, or it exited). Windows answers `E_INVALIDARG`. Other
    /// processes are unaffected.
    Process(String),
    /// The policy itself failed; the feature is turned off.
    Policy(String),
}

impl RouteError {
    pub fn message(&self) -> &str {
        match self {
            Self::Process(message) | Self::Policy(message) => message,
        }
    }
}

impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

/// Get, set and clear the output device of another process. Implementations are
/// created and used on a single [`RouteWorker`] thread, never on the audio thread.
/// Endpoint IDs are MMDevice IDs (`{0.0.0.00000000}.{guid}`).
pub trait AppRoutePolicy: 'static {
    /// Initializes the implementation and checks it works here. `Err` says why not.
    fn probe(&mut self) -> Result<SupportInfo, String>;
    /// The persisted endpoint for a process and role; `None` means the Windows default.
    fn get(&mut self, pid: u32, role: RouteRole) -> Result<Option<String>, RouteError>;
    /// Sets (`Some`) or clears (`None`) the persisted endpoint for a process and role.
    fn set(
        &mut self,
        pid: u32,
        role: RouteRole,
        endpoint_id: Option<&str>,
    ) -> Result<(), RouteError>;
    /// Clears every persisted application route on this machine, including those set
    /// elsewhere (the Windows settings page "Reset" does the same).
    fn clear_all(&mut self) -> Result<(), String>;
}

/// A policy that is never available (non-Windows builds).
pub struct UnsupportedPolicy(pub String);

impl AppRoutePolicy for UnsupportedPolicy {
    fn probe(&mut self) -> Result<SupportInfo, String> {
        Err(self.0.clone())
    }
    fn get(&mut self, _: u32, _: RouteRole) -> Result<Option<String>, RouteError> {
        Err(RouteError::Policy(self.0.clone()))
    }
    fn set(&mut self, _: u32, _: RouteRole, _: Option<&str>) -> Result<(), RouteError> {
        Err(RouteError::Policy(self.0.clone()))
    }
    fn clear_all(&mut self) -> Result<(), String> {
        Err(self.0.clone())
    }
}

/// In-memory policy for tests and the non-Windows mock. Clones share state, so a test
/// can inspect routes and inject failures while a worker owns another clone.
#[derive(Clone, Default)]
pub struct FakePolicy {
    inner: Arc<Mutex<FakeState>>,
}

#[derive(Default)]
struct FakeState {
    routes: HashMap<(u32, RouteRole), String>,
    probe_error: Option<String>,
    call_error: Option<String>,
    /// Processes that answer like a process without an audio context.
    silent: Vec<u32>,
    delay: Option<Duration>,
    calls: Vec<String>,
}

impl FakePolicy {
    fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn fail_probe(&self, reason: &str) {
        self.state().probe_error = Some(reason.into());
    }
    /// Every later get/set/clear call fails with `reason`.
    pub fn fail_calls(&self, reason: &str) {
        self.state().call_error = Some(reason.into());
    }
    /// `pid` behaves like a process that never opened an audio stream.
    pub fn without_audio(&self, pid: u32) {
        self.state().silent.push(pid);
    }
    /// Every later call sleeps first, to exercise the worker timeout.
    pub fn delay_calls(&self, delay: Duration) {
        self.state().delay = Some(delay);
    }
    pub fn route(&self, pid: u32, role: RouteRole) -> Option<String> {
        self.state().routes.get(&(pid, role)).cloned()
    }
    pub fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }
    fn begin(&self, call: String, pid: Option<u32>) -> Result<(), RouteError> {
        let delay = {
            let mut state = self.state();
            state.calls.push(call);
            state.delay
        };
        if let Some(delay) = delay {
            std::thread::sleep(delay);
        }
        let state = self.state();
        if let Some(error) = state.call_error.clone() {
            return Err(RouteError::Policy(error));
        }
        match pid {
            Some(pid) if state.silent.contains(&pid) => Err(RouteError::Process(format!(
                "process {pid}: 0x80070057: The parameter is incorrect."
            ))),
            _ => Ok(()),
        }
    }
}

impl AppRoutePolicy for FakePolicy {
    fn probe(&mut self) -> Result<SupportInfo, String> {
        if let Some(error) = self.state().probe_error.clone() {
            return Err(error);
        }
        Ok(SupportInfo {
            build: 26_100,
            variant: PolicyVariant::Win21H2,
        })
    }
    fn get(&mut self, pid: u32, role: RouteRole) -> Result<Option<String>, RouteError> {
        self.begin(format!("get {pid} {role:?}"), Some(pid))?;
        Ok(self.route(pid, role))
    }
    fn set(
        &mut self,
        pid: u32,
        role: RouteRole,
        endpoint_id: Option<&str>,
    ) -> Result<(), RouteError> {
        self.begin(format!("set {pid} {role:?} {endpoint_id:?}"), Some(pid))?;
        let mut state = self.state();
        match endpoint_id {
            Some(id) => state.routes.insert((pid, role), id.to_owned()),
            None => state.routes.remove(&(pid, role)),
        };
        Ok(())
    }
    fn clear_all(&mut self) -> Result<(), String> {
        self.begin("clear_all".into(), None)
            .map_err(|e| e.message().to_owned())?;
        self.state().routes.clear();
        Ok(())
    }
}

/// The persisted route of one process, as read back from Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessRoute {
    pub pid: u32,
    /// `Ok(None)`: follows the Windows default. `Err`: this process has no audio
    /// context (it exited or never played), so it cannot be routed.
    pub endpoint_id: Result<Option<String>, String>,
}

type Job = Box<dyn FnOnce(&mut dyn AppRoutePolicy) + Send>;

/// Owns one policy on its own thread. The first failed call, probe or timeout makes the
/// feature unsupported for the rest of the session; later calls fail immediately
/// without reaching the policy.
pub struct RouteWorker {
    sender: Mutex<mpsc::Sender<Job>>,
    support: Arc<Mutex<RouteSupport>>,
    timeout: Duration,
}

impl RouteWorker {
    /// `create` runs on the worker thread, so a COM implementation initializes there.
    pub fn spawn<P: AppRoutePolicy>(create: impl FnOnce() -> P + Send + 'static) -> Self {
        Self::spawn_with_timeout(create, CALL_TIMEOUT)
    }

    pub fn spawn_with_timeout<P: AppRoutePolicy>(
        create: impl FnOnce() -> P + Send + 'static,
        timeout: Duration,
    ) -> Self {
        let (sender, receiver) = mpsc::channel::<Job>();
        let support = Arc::new(Mutex::new(RouteSupport::Pending));
        let spawned = std::thread::Builder::new()
            .name("app-route-policy".into())
            .spawn(move || {
                let mut policy = create();
                while let Ok(job) = receiver.recv() {
                    job(&mut policy);
                }
            });
        if let Err(error) = spawned {
            *support.lock().unwrap_or_else(PoisonError::into_inner) =
                RouteSupport::Unsupported(format!("start routing worker: {error}"));
        }
        Self {
            sender: Mutex::new(sender),
            support,
            timeout,
        }
    }

    /// Probes once on first use; later calls return the cached result.
    pub fn support(&self) -> RouteSupport {
        let current = self.current_support();
        if current != RouteSupport::Pending {
            return current;
        }
        match self.run(|policy| policy.probe()) {
            Ok(Ok(info)) => self.set_support(RouteSupport::Supported(info)),
            Ok(Err(error)) | Err(error) => self.set_support(RouteSupport::Unsupported(error)),
        }
        self.current_support()
    }

    /// The persisted route of each process for [`READ_ROLE`]. A process without an
    /// audio context gets its own `Err`; a policy failure fails the whole call.
    pub fn get_many(&self, pids: &[u32]) -> Result<Vec<ProcessRoute>, String> {
        let pids = pids.to_vec();
        self.call(move |policy| {
            let mut routes = Vec::with_capacity(pids.len());
            for pid in pids {
                let endpoint_id = match policy.get(pid, READ_ROLE) {
                    Ok(id) => Ok(id),
                    Err(RouteError::Process(error)) => Err(error),
                    Err(RouteError::Policy(error)) => return Err(error),
                };
                routes.push(ProcessRoute { pid, endpoint_id });
            }
            Ok(routes)
        })
    }

    /// Routes a process to an endpoint (`Some`) or back to the Windows default (`None`)
    /// for every role in [`ROUTED_ROLES`]. A failure clears the roles already set, so a
    /// process is never left half-routed. Only [`RouteError::Policy`] disables the feature.
    pub fn set(&self, pid: u32, endpoint_id: Option<String>) -> Result<(), RouteError> {
        let result = self.call(move |policy| {
            for (index, role) in ROUTED_ROLES.iter().enumerate() {
                if let Err(error) = policy.set(pid, *role, endpoint_id.as_deref()) {
                    for done in &ROUTED_ROLES[..index] {
                        let _ = policy.set(pid, *done, None);
                    }
                    return Ok(Err(error));
                }
            }
            Ok(Ok(()))
        });
        match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(RouteError::Process(error))) => Err(RouteError::Process(error)),
            Ok(Err(RouteError::Policy(error))) => {
                self.disable(&error);
                Err(RouteError::Policy(error))
            }
            Err(error) => Err(RouteError::Policy(error)),
        }
    }

    pub fn clear_all(&self) -> Result<(), String> {
        self.call(|policy| policy.clear_all())
    }

    fn current_support(&self) -> RouteSupport {
        self.support
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_support(&self, value: RouteSupport) {
        *self.support.lock().unwrap_or_else(PoisonError::into_inner) = value;
    }

    fn disable(&self, reason: &str) {
        self.set_support(RouteSupport::Unsupported(reason.to_owned()));
    }

    /// Runs a policy call only while supported; any error disables the feature.
    fn call<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut dyn AppRoutePolicy) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        match self.support() {
            RouteSupport::Supported(_) => {}
            RouteSupport::Unsupported(reason) => return Err(reason),
            RouteSupport::Pending => return Err("routing support not probed".into()),
        }
        let result = self.run(job).and_then(|result| result);
        if let Err(error) = &result {
            self.disable(error);
        }
        result
    }

    fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut dyn AppRoutePolicy) -> T + Send + 'static,
    ) -> Result<T, String> {
        let (reply, response) = mpsc::channel();
        let job: Job = Box::new(move |policy| {
            let _ = reply.send(job(policy));
        });
        self.sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(job)
            .map_err(|_| "routing worker stopped".to_owned())?;
        match response.recv_timeout(self.timeout) {
            Ok(value) => Ok(value),
            Err(RecvTimeoutError::Timeout) => {
                let reason = format!(
                    "audio policy call timed out after {} ms",
                    self.timeout.as_millis()
                );
                self.disable(&reason);
                Err(reason)
            }
            Err(RecvTimeoutError::Disconnected) => Err("routing worker stopped".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_select_the_matching_interface() {
        assert!(select_variant(0).is_err());
        assert!(select_variant(18_363).is_err());
        assert_eq!(select_variant(19_041), Ok(PolicyVariant::Downlevel));
        assert_eq!(select_variant(19_045), Ok(PolicyVariant::Downlevel));
        assert_eq!(select_variant(21_389), Ok(PolicyVariant::Downlevel));
        assert_eq!(select_variant(21_390), Ok(PolicyVariant::Win21H2));
        assert_eq!(select_variant(22_631), Ok(PolicyVariant::Win21H2));
        assert_eq!(select_variant(26_100), Ok(PolicyVariant::Win21H2));
    }

    #[test]
    fn device_ids_round_trip_through_interface_paths() {
        let id = "{0.0.0.00000000}.{3c5e2f8a-1111-2222-3333-444455556666}";
        let packed = pack_render_id(id);
        assert_eq!(
            packed,
            r"\\?\SWD#MMDEVAPI#{0.0.0.00000000}.{3c5e2f8a-1111-2222-3333-444455556666}#{e6327cad-dcec-4949-ae8a-991e976a79d2}"
        );
        assert_eq!(unpack_render_id(&packed).as_deref(), Some(id));
        assert_eq!(unpack_render_id(id).as_deref(), Some(id));
        assert_eq!(unpack_render_id(""), None);
        assert_eq!(unpack_render_id("  "), None);
    }
}
