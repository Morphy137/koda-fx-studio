//! Read-only enumeration of the audio sessions of render endpoints.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AudioSessionState, AudioSessionStateActive, AudioSessionStateExpired,
    AudioSessionStateInactive, DEVICE_STATE_ACTIVE, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, STGM_READ};
use windows::core::Interface;

use crate::com::take_co_task_string;
use crate::error::{Context, Result};
use crate::matching::SessionProcess;
use crate::process::executable_name;

/// PID reported by the "System Sounds" session.
const SYSTEM_SOUNDS_PID: u32 = 0;

#[derive(Debug, Clone)]
pub struct RenderEndpoint {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone)]
pub struct AudioSession {
    pub pid: u32,
    pub executable: Option<String>,
    pub display_name: String,
    pub state: AudioSessionState,
    pub peak: Option<f32>,
}

impl AudioSession {
    pub fn state_label(&self) -> &'static str {
        const LABELS: [(AudioSessionState, &str); 3] = [
            (AudioSessionStateActive, "active"),
            (AudioSessionStateInactive, "inactive"),
            (AudioSessionStateExpired, "expired"),
        ];
        LABELS
            .iter()
            .find(|(state, _)| *state == self.state)
            .map_or("unknown", |(_, label)| label)
    }

    pub fn process_label(&self) -> String {
        if self.pid == SYSTEM_SOUNDS_PID {
            return "(system sounds)".to_owned();
        }
        self.executable
            .clone()
            .unwrap_or_else(|| "(access denied)".to_owned())
    }
}

#[derive(Debug, Clone)]
pub struct EndpointSessions {
    pub endpoint: RenderEndpoint,
    pub sessions: Vec<AudioSession>,
}

fn create_enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: COM is initialised on this thread by the caller's `ComGuard`; the CLSID is constant.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .context("create IMMDeviceEnumerator")
}

/// Sessions of the default render endpoint, or of every active render endpoint.
pub fn list_render_sessions(all_endpoints: bool) -> Result<Vec<EndpointSessions>> {
    let enumerator = create_enumerator()?;
    let endpoints = if all_endpoints {
        all_render_endpoints(&enumerator)?
    } else {
        vec![default_render_endpoint(&enumerator)?]
    };
    endpoints
        .into_iter()
        .map(|(endpoint, device)| {
            Ok(EndpointSessions {
                sessions: sessions_of(&device)?,
                endpoint,
            })
        })
        .collect()
}

/// Flattened (PID, executable) list across every active render endpoint, for `--name`.
pub fn session_processes() -> Result<Vec<SessionProcess>> {
    let processes = list_render_sessions(true)?
        .into_iter()
        .flat_map(|group| group.sessions)
        .map(|session| SessionProcess {
            pid: session.pid,
            executable: session.executable,
        })
        .collect();
    Ok(processes)
}

fn default_render_endpoint(
    enumerator: &IMMDeviceEnumerator,
) -> Result<(RenderEndpoint, IMMDevice)> {
    // SAFETY: plain COM call on a live enumerator.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
        .context("GetDefaultAudioEndpoint(eRender)")?;
    let endpoint = describe_endpoint(&device, true)?;
    Ok((endpoint, device))
}

fn all_render_endpoints(
    enumerator: &IMMDeviceEnumerator,
) -> Result<Vec<(RenderEndpoint, IMMDevice)>> {
    let default_id = default_render_endpoint(enumerator)
        .map(|(endpoint, _)| endpoint.id)
        .unwrap_or_default();
    // SAFETY: plain COM call on a live enumerator.
    let collection = unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }
        .context("EnumAudioEndpoints(eRender)")?;
    // SAFETY: plain COM call on a live collection.
    let count = unsafe { collection.GetCount() }.context("IMMDeviceCollection::GetCount")?;
    let mut endpoints = Vec::new();
    for index in 0..count {
        // SAFETY: `index` is below the count just reported by the collection.
        let device = unsafe { collection.Item(index) }.context("IMMDeviceCollection::Item")?;
        let mut endpoint = describe_endpoint(&device, false)?;
        endpoint.is_default = endpoint.id == default_id;
        endpoints.push((endpoint, device));
    }
    endpoints.sort_by_key(|(endpoint, _)| !endpoint.is_default);
    Ok(endpoints)
}

fn describe_endpoint(device: &IMMDevice, is_default: bool) -> Result<RenderEndpoint> {
    // SAFETY: plain COM call; ownership of the returned string passes to `take_co_task_string`.
    let raw_id = unsafe { device.GetId() }.context("IMMDevice::GetId")?;
    Ok(RenderEndpoint {
        id: take_co_task_string(raw_id)?,
        name: friendly_name(device).unwrap_or_else(|error| format!("<unknown name: {error}>")),
        is_default,
    })
}

fn friendly_name(device: &IMMDevice) -> Result<String> {
    // SAFETY: plain COM call on a live device (read-only property store).
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.context("OpenPropertyStore")?;
    // SAFETY: the key is a valid constant and the store is alive.
    let value = unsafe { store.GetValue(&PKEY_Device_FriendlyName) }
        .context("IPropertyStore::GetValue(FriendlyName)")?;
    Ok(value.to_string())
}

fn sessions_of(device: &IMMDevice) -> Result<Vec<AudioSession>> {
    // SAFETY: no activation parameters; the interface type is fixed by the generic argument.
    let manager: IAudioSessionManager2 =
        unsafe { device.Activate(CLSCTX_ALL, None) }.context("Activate(IAudioSessionManager2)")?;
    // SAFETY: plain COM call on a live session manager.
    let enumerator = unsafe { manager.GetSessionEnumerator() }.context("GetSessionEnumerator")?;
    // SAFETY: plain COM call on a live session enumerator.
    let count = unsafe { enumerator.GetCount() }.context("IAudioSessionEnumerator::GetCount")?;
    let mut sessions = Vec::new();
    for index in 0..count {
        // SAFETY: `index` is below the count just reported by the enumerator.
        let control = unsafe { enumerator.GetSession(index) }.context("GetSession")?;
        sessions.push(describe_session(&control)?);
    }
    sessions.sort_by_key(|session| (session.state != AudioSessionStateActive, session.pid));
    Ok(sessions)
}

fn describe_session(control: &IAudioSessionControl) -> Result<AudioSession> {
    let control2: IAudioSessionControl2 = control
        .cast()
        .context("QueryInterface(IAudioSessionControl2)")?;
    // SAFETY: plain COM getter on a live session control.
    let pid = unsafe { control2.GetProcessId() }.unwrap_or(SYSTEM_SOUNDS_PID);
    // SAFETY: plain COM getter on a live session control.
    let state = unsafe { control.GetState() }.context("IAudioSessionControl::GetState")?;
    // SAFETY: plain COM getter; ownership of the returned string passes to `take_co_task_string`.
    let display_name = unsafe { control.GetDisplayName() }
        .ok()
        .and_then(|raw| take_co_task_string(raw).ok())
        .unwrap_or_default();
    Ok(AudioSession {
        pid,
        executable: (pid != SYSTEM_SOUNDS_PID)
            .then(|| executable_name(pid))
            .flatten(),
        display_name,
        state,
        peak: session_peak(control),
    })
}

/// Current peak meter of the session (read-only), if the session exposes a meter.
fn session_peak(control: &IAudioSessionControl) -> Option<f32> {
    let meter: IAudioMeterInformation = control.cast().ok()?;
    // SAFETY: plain COM getter on a live meter interface.
    unsafe { meter.GetPeakValue() }.ok()
}
