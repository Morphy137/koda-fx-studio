//! Read-only Windows render-session snapshots.
//!
//! Registrations and session controls live on the worker's MTA. Endpoint changes
//! and queued notifications are reconciled on each requested snapshot.

use crate::icon::IconCache;
use crate::inventory::Inventory;
use crate::version_info::VersionInfoCache;
use crate::{Backend, ListenReading, Observations, Session, SessionState};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, AudioSessionStateInactive,
    DEVICE_STATE_ACTIVE, ERole, IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDevice, IMMDeviceCollection,
    IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{Interface, PWSTR, Ref, implement};

/// Windows render-session snapshot provider. COM is initialized on the calling worker.
#[derive(Default)]
pub struct WindowsBackend;

// All these references are created in the process MTA. The callback only queues an
// AddRef'd pointer; the worker in that same MTA performs all interface calls.
struct MtaControl(IAudioSessionControl);
unsafe impl Send for MtaControl {}

#[implement(IAudioSessionNotification)]
struct SessionSink {
    pending: Arc<Mutex<Vec<MtaControl>>>,
}

impl IAudioSessionNotification_Impl for SessionSink_Impl {
    fn OnSessionCreated(&self, session: Ref<IAudioSessionControl>) -> windows::core::Result<()> {
        let control = session.ok()?.clone();
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MtaControl(control));
        Ok(())
    }
}

struct Endpoint {
    name: String,
    manager: IAudioSessionManager2,
    sink: IAudioSessionNotification,
    pending: Arc<Mutex<Vec<MtaControl>>>,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // SAFETY: registered on this MTA, and the sink remains alive until after this call.
        let _ = unsafe { self.manager.UnregisterSessionNotification(&self.sink) };
    }
}

struct State {
    endpoints: BTreeMap<String, Endpoint>,
    inventory: Inventory<IAudioSessionControl>,
    icons: IconCache,
    versions: VersionInfoCache,
    /// What the latest snapshot skipped; reset at the start of every snapshot.
    failures: Vec<String>,
    enumerator: IMMDeviceEnumerator,
    _com: ComGuard,
}

thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

impl Drop for WindowsBackend {
    fn drop(&mut self) {
        let _ = STATE.try_with(|s| {
            if let Ok(mut state) = s.try_borrow_mut() {
                state.take();
            }
        });
    }
}

struct ComGuard;
impl ComGuard {
    fn new() -> Result<Self, String> {
        // SAFETY: called on the worker, paired with CoUninitialize in Drop.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|e| format!("CoInitializeEx(MTA): {e}"))?;
        Ok(Self)
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: balances the successful initialization on this same thread.
        unsafe { CoUninitialize() }
    }
}

pub(crate) fn take_string(raw: PWSTR) -> Result<String, String> {
    if raw.is_null() {
        return Ok(String::new());
    }
    // SAFETY: API returned a NUL-terminated COM task-allocated string.
    let result = unsafe { raw.to_string() }.map_err(|e| format!("invalid UTF-16: {e}"));
    // SAFETY: ownership was transferred by the API and is freed exactly once.
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    result
}

struct ProcessHandle(HANDLE);
impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: owned process handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
fn executable(pid: u32) -> Option<PathBuf> {
    // SAFETY: query-only access to the requested process.
    let process =
        ProcessHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut buffer = vec![0u16; 32768];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer contains length writable UTF-16 code units.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    Some(PathBuf::from(std::ffi::OsString::from_wide(
        &buffer[..length as usize],
    )))
}

impl Backend for WindowsBackend {
    fn snapshot(&mut self) -> Result<Vec<Session>, String> {
        collect_snapshot(true)
    }

    fn snapshot_identity(&mut self) -> Result<Vec<Session>, String> {
        collect_snapshot(false)
    }

    fn observations(&mut self) -> Observations {
        match with_state(|state| {
            Ok(Observations {
                console: state.default_render(eConsole),
                communications: state.default_render(eCommunications),
                enumeration_failures: state.failures.clone(),
            })
        }) {
            Ok(observations) => observations,
            Err(error) => Observations::failed(error),
        }
    }

    fn listen_readings(&mut self) -> Result<Vec<ListenReading>, String> {
        with_state(|state| state.listen_readings())
    }
}

fn collect_snapshot(meters: bool) -> Result<Vec<Session>, String> {
    with_state(|state| state.snapshot(meters))
}

fn with_state<T>(f: impl FnOnce(&mut State) -> Result<T, String>) -> Result<T, String> {
    STATE
        .try_with(|state| {
            let mut state = state
                .try_borrow_mut()
                .map_err(|_| "session state is already borrowed")?;
            if state.is_none() {
                let com = ComGuard::new()?;
                // SAFETY: the worker is initialized in the MTA.
                let enumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                    .map_err(|e| format!("create device enumerator: {e}"))?;
                *state = Some(State {
                    endpoints: BTreeMap::new(),
                    inventory: Inventory::default(),
                    icons: IconCache::default(),
                    versions: VersionInfoCache::new(256),
                    failures: Vec::new(),
                    enumerator,
                    _com: com,
                });
            }
            f(state
                .as_mut()
                .ok_or("session state initialization failed")?)
        })
        .map_err(|_| "session state is unavailable")?
}

fn instance_id(control: &IAudioSessionControl) -> Result<String, String> {
    let info: IAudioSessionControl2 = control
        .cast()
        .map_err(|e| format!("session control2: {e}"))?;
    // SAFETY: live session, returned string is owned and freed by take_string.
    take_string(
        unsafe { info.GetSessionInstanceIdentifier() }
            .map_err(|e| format!("session instance ID: {e}"))?,
    )
}

impl State {
    fn default_render(&self, role: ERole) -> Result<String, String> {
        // SAFETY: documented read-only endpoint lookup on this worker's MTA.
        let device = unsafe { self.enumerator.GetDefaultAudioEndpoint(eRender, role) }
            .map_err(|e| format!("GetDefaultAudioEndpoint {}", hresult(&e)))?;
        let id = unsafe { device.GetId() }.map_err(|e| format!("GetId {}", hresult(&e)))?;
        take_string(id)
    }

    /// Every active capture endpoint with its Listen setting. One endpoint that cannot be
    /// read is reported in its own entry; only a failed enumeration fails the whole call.
    fn listen_readings(&self) -> Result<Vec<ListenReading>, String> {
        // SAFETY: live enumerator and valid constants.
        let devices = unsafe {
            self.enumerator
                .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
        }
        .map_err(|e| format!("enumerate active capture endpoints: {}", hresult(&e)))?;
        let count = unsafe { devices.GetCount() }
            .map_err(|e| format!("capture endpoint count: {}", hresult(&e)))?;
        let mut readings = Vec::new();
        for index in 0..count {
            let Ok(device) = (unsafe { devices.Item(index) }) else {
                continue;
            };
            let Ok(id) = unsafe { device.GetId() }
                .map_err(|e| e.to_string())
                .and_then(take_string)
            else {
                continue;
            };
            let name = unsafe { device.OpenPropertyStore(STGM_READ) }
                .and_then(|store| unsafe { store.GetValue(&PKEY_Device_FriendlyName) })
                .map(|value| value.to_string())
                .unwrap_or_else(|_| id.clone());
            readings.push(ListenReading {
                setting: crate::listen::read_listen_setting(&device),
                endpoint_id: id,
                name,
            });
        }
        Ok(readings)
    }

    fn add_endpoint(&mut self, id: &str, name: String, device: &IMMDevice) -> Result<(), String> {
        // SAFETY: the device is live and the interface type is supplied by Rust.
        let manager: IAudioSessionManager2 = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|e| format!("endpoint {id} session manager: {e}"))?;
        let pending = Arc::new(Mutex::new(Vec::new()));
        let sink: IAudioSessionNotification = SessionSink {
            pending: pending.clone(),
        }
        .into();
        // Register before enumeration; Endpoint's Drop unregisters even on later failure.
        unsafe { manager.RegisterSessionNotification(&sink) }
            .map_err(|e| format!("endpoint {id} register session notifications: {e}"))?;
        let endpoint = Endpoint {
            name,
            manager,
            sink,
            pending,
        };
        // SAFETY: manager remains live, GetCount activates notifications.
        let sessions = unsafe { endpoint.manager.GetSessionEnumerator() }
            .map_err(|e| format!("endpoint {id} session enumerator: {e}"))?;
        let count = unsafe { sessions.GetCount() }
            .map_err(|e| format!("endpoint {id} session count: {e}"))?;
        let mut initial = Vec::new();
        for n in 0..count {
            let control = unsafe { sessions.GetSession(n) }
                .map_err(|e| format!("endpoint {id} session {n}: {e}"))?;
            let session_id = instance_id(&control)?;
            initial.push((session_id, control));
        }
        self.endpoints.insert(id.to_owned(), endpoint);
        for (session_id, control) in initial {
            self.inventory.insert(id, &session_id, control);
        }
        Ok(())
    }

    /// One unreadable endpoint or session is recorded in `failures` and skipped, so it
    /// cannot hide every other application; only a failed endpoint enumeration is fatal.
    fn snapshot(&mut self, meters: bool) -> Result<Vec<Session>, String> {
        self.failures.clear();
        // SAFETY: live enumerator and valid constants.
        let devices = unsafe {
            self.enumerator
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
        }
        .map_err(|e| format!("enumerate active render endpoints: {}", hresult(&e)))?;
        let count = unsafe { devices.GetCount() }
            .map_err(|e| format!("endpoint count: {}", hresult(&e)))?;
        let mut current = Vec::new();
        for index in 0..count {
            match self.refresh_endpoint(&devices, index) {
                Ok(id) => current.push(id),
                Err((Some(id), error)) => {
                    // Keep a known endpoint's sessions; its name is simply not refreshed.
                    current.push(id);
                    self.failures.push(error);
                }
                Err((None, error)) => self.failures.push(error),
            }
        }
        self.endpoints.retain(|id, _| current.contains(id));
        self.inventory
            .retain_endpoints(&current.iter().map(String::as_str).collect::<Vec<_>>());
        for (id, endpoint) in &self.endpoints {
            let pending =
                std::mem::take(&mut *endpoint.pending.lock().unwrap_or_else(|e| e.into_inner()));
            for control in pending {
                match instance_id(&control.0) {
                    Ok(session_id) => self.inventory.insert(id, &session_id, control.0),
                    Err(error) => self
                        .failures
                        .push(format!("{}: new session: {error}", endpoint.name)),
                }
            }
        }
        let mut output = Vec::new();
        for (id, sessions) in self.inventory.entries_mut() {
            let Some(endpoint) = self.endpoints.get(id) else {
                continue;
            };
            let mut expired = Vec::new();
            for (session_id, control) in sessions.iter() {
                match describe(
                    id,
                    &endpoint.name,
                    control,
                    meters,
                    &mut self.icons,
                    &mut self.versions,
                ) {
                    Ok(session) if session.state == SessionState::Expired => {
                        expired.push(session_id.clone());
                    }
                    Ok(session) => output.push(session),
                    Err(error) => self.failures.push(format!("{}: {error}", endpoint.name)),
                }
            }
            for id in expired {
                sessions.remove(&id);
            }
        }
        Ok(output)
    }

    /// Reads one endpoint and registers it on first sight. The error carries the endpoint
    /// ID when it is already known, so the caller can keep that endpoint's sessions.
    fn refresh_endpoint(
        &mut self,
        devices: &IMMDeviceCollection,
        index: u32,
    ) -> Result<String, (Option<String>, String)> {
        let device = unsafe { devices.Item(index) }
            .map_err(|e| (None, format!("endpoint {index}: {}", hresult(&e))))?;
        let id = unsafe { device.GetId() }
            .map_err(|e| (None, format!("endpoint {index} ID: {}", hresult(&e))))
            .and_then(|id| take_string(id).map_err(|e| (None, e)))?;
        let known = self.endpoints.contains_key(&id).then(|| id.clone());
        let name = unsafe { device.OpenPropertyStore(STGM_READ) }
            .and_then(|store| unsafe { store.GetValue(&PKEY_Device_FriendlyName) })
            .map(|value| value.to_string())
            .map_err(|e| {
                (
                    known.clone(),
                    format!("endpoint {id} name: {}", hresult(&e)),
                )
            })?;
        if let Some(endpoint) = self.endpoints.get_mut(&id) {
            endpoint.name = name;
        } else {
            self.add_endpoint(&id, name.clone(), &device)
                .map_err(|e| (None, format!("{name}: {e}")))?;
        }
        Ok(id)
    }
}

/// `0x8007xxxx: message`, the form the UI shows when a Windows call fails.
fn hresult(error: &windows::core::Error) -> String {
    format!("{:#010X}: {}", error.code().0 as u32, error.message())
}

fn describe(
    endpoint_id: &str,
    endpoint_name: &str,
    control: &IAudioSessionControl,
    meters: bool,
    icons: &mut IconCache,
    versions: &mut VersionInfoCache,
) -> Result<Session, String> {
    let info: IAudioSessionControl2 = control
        .cast()
        .map_err(|e| format!("session control2: {e}"))?;
    // SAFETY: getters operate on live interfaces; strings are freed by take_string.
    let instance_id = take_string(
        unsafe { info.GetSessionInstanceIdentifier() }
            .map_err(|e| format!("session instance ID: {e}"))?,
    )?;
    let pid =
        unsafe { info.GetProcessId() }.map_err(|e| format!("session {instance_id} PID: {e}"))?;
    let state =
        unsafe { control.GetState() }.map_err(|e| format!("session {instance_id} state: {e}"))?;
    let state = if state == AudioSessionStateActive {
        SessionState::Active
    } else if state == AudioSessionStateInactive {
        SessionState::Inactive
    } else if state == AudioSessionStateExpired {
        SessionState::Expired
    } else {
        return Err(format!("session {instance_id}: unknown state {state:?}"));
    };
    let display_name = take_string(
        unsafe { control.GetDisplayName() }
            .map_err(|e| format!("session {instance_id} name: {e}"))?,
    )?;

    let level = if meters {
        let meter: IAudioMeterInformation = control
            .cast()
            .map_err(|e| format!("session {instance_id} meter: {e}"))?;
        unsafe { meter.GetPeakValue() }.map_err(|e| format!("session {instance_id} peak: {e}"))?
    } else {
        0.0
    };
    let path = executable(pid);
    let icon_png = path.as_deref().and_then(|path| icons.get(path));
    let executable = path
        .as_deref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned());
    let description = path.as_deref().and_then(|path| versions.lookup(path));
    // S_OK means system sounds; S_FALSE means an ordinary session.
    let system_sounds = unsafe { info.IsSystemSoundsSession() } == S_OK;
    let display_name = session_display_name(
        &display_name,
        description.as_deref(),
        executable.as_deref(),
        system_sounds,
    );
    Ok(Session {
        endpoint_id: endpoint_id.to_owned(),
        endpoint_name: endpoint_name.to_owned(),
        instance_id,
        pid,
        executable,
        display_name,
        system_sounds,
        icon_png,
        state,
        level,
    })
}

fn session_display_name(
    name: &str,
    description: Option<&str>,
    executable: Option<&str>,
    system_sounds: bool,
) -> String {
    // Its name is a resource reference such as `@%SystemRoot%\System32\AudioSrv.Dll,-202`;
    // the UI shows a translated label instead.
    if system_sounds {
        return String::new();
    }
    let name = name.trim();
    let usable_name = !name.is_empty() && !name.starts_with('@');
    let generic = executable.is_some_and(|exe| name.eq_ignore_ascii_case(exe));
    if usable_name && !generic {
        return name.to_owned();
    }
    description
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('@'))
        .or(usable_name.then_some(name))
        .or(executable)
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod display_name_tests {
    use super::session_display_name;

    #[test]
    fn uses_file_description_instead_of_executable_session_name() {
        assert_eq!(
            session_display_name(
                "chrome.exe",
                Some("Google Chrome"),
                Some("chrome.exe"),
                false
            ),
            "Google Chrome"
        );
    }

    #[test]
    fn resource_names_use_description_or_basename() {
        assert_eq!(
            session_display_name(
                "@app.dll,-1",
                Some("Google Chrome"),
                Some("chrome.exe"),
                false
            ),
            "Google Chrome"
        );
        assert_eq!(
            session_display_name("@app.dll,-1", None, Some("chrome.exe"), false),
            "chrome.exe"
        );
        assert_eq!(session_display_name("@app.dll,-1", None, None, false), "");
    }

    #[test]
    fn preserves_explicit_names_and_blanks_system_sounds() {
        assert_eq!(
            session_display_name("Music", Some("Player"), Some("player.exe"), false),
            "Music"
        );
        assert_eq!(
            session_display_name("@system.dll,-1", Some("Host"), Some("host.exe"), true),
            ""
        );
        assert_eq!(
            session_display_name("", Some("  "), Some("player.exe"), false),
            "player.exe"
        );
    }
}
