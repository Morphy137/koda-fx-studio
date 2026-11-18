//! `IAudioEndpointVolume` of a capture endpoint, plus its change callback.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, eCapture,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::core::{GUID, HSTRING, implement};

use crate::level::{MicLevel, OWN_EVENT_CONTEXT, VolumeRange, is_own_echo};
use crate::worker::{Binding, ChangeNotifier, MicVolumeError, VolumeBackend};

/// `RPC_E_CHANGED_MODE`: COM is already initialised on the thread in another apartment mode.
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;

fn device_error(step: &str, error: &windows::core::Error) -> MicVolumeError {
    MicVolumeError::Device(format!("{step}: {error}"))
}

fn own_context() -> GUID {
    GUID::from_u128(OWN_EVENT_CONTEXT)
}

struct ComScope {
    owns: bool,
}

impl ComScope {
    fn init() -> Result<Self, MicVolumeError> {
        // SAFETY: plain FFI call; balanced by `CoUninitialize` in `Drop` when it succeeded.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result.0 == RPC_E_CHANGED_MODE {
            return Ok(Self { owns: false });
        }
        result
            .ok()
            .map_err(|e| device_error("CoInitializeEx", &e))?;
        Ok(Self { owns: true })
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.owns {
            // SAFETY: balances the successful `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    notify: ChangeNotifier,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        // SAFETY: Windows passes a valid pointer for the duration of the call; null is guarded.
        let Some(data) = (unsafe { data.as_ref() }) else {
            return Ok(());
        };
        if !is_own_echo(data.guidEventContext.to_u128()) {
            // Trivial on purpose: the worker re-reads the level on its own thread.
            (self.notify)();
        }
        Ok(())
    }
}

struct Bound {
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Drop for Bound {
    fn drop(&mut self) {
        // SAFETY: unregisters the callback registered in `bind`; nothing to clean up on failure.
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) };
    }
}

/// Capture volume through WASAPI. Created anywhere, used only on the worker thread: COM is
/// initialised lazily on the first bind. The fields drop in order, so the COM objects go before
/// the scope that keeps COM alive.
#[derive(Default)]
pub struct WindowsBackend {
    bound: Option<Bound>,
    com: Option<ComScope>,
}

// SAFETY: a backend holds COM objects only after `bind`, which runs on the worker thread that
// uses it from then on; it is moved there while still empty.
unsafe impl Send for WindowsBackend {}

impl WindowsBackend {
    pub fn new() -> Self {
        Self::default()
    }
}

fn read_level(volume: &IAudioEndpointVolume) -> Result<MicLevel, MicVolumeError> {
    // SAFETY: plain COM calls on a live interface.
    unsafe {
        let db = volume
            .GetMasterVolumeLevel()
            .map_err(|e| device_error("GetMasterVolumeLevel", &e))?;
        let scalar = volume
            .GetMasterVolumeLevelScalar()
            .map_err(|e| device_error("GetMasterVolumeLevelScalar", &e))?;
        let muted = volume
            .GetMute()
            .map_err(|e| device_error("GetMute", &e))?
            .as_bool();
        Ok(MicLevel { db, scalar, muted })
    }
}

fn open_device(enumerator: &IMMDeviceEnumerator, id: &str) -> Result<IMMDevice, MicVolumeError> {
    let wide = HSTRING::from(id);
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call.
    unsafe { enumerator.GetDevice(&wide) }.map_err(|e| device_error("GetDevice", &e))
}

impl VolumeBackend for WindowsBackend {
    fn bind(
        &mut self,
        endpoint_id: &str,
        notify: ChangeNotifier,
    ) -> Result<Binding, MicVolumeError> {
        self.bound = None;
        if self.com.is_none() {
            self.com = Some(ComScope::init()?);
        }
        // SAFETY: COM is initialised on this thread; the CLSID is constant.
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|e| device_error("create IMMDeviceEnumerator", &e))?;
        let device = open_device(&enumerator, endpoint_id)?;
        // SAFETY: plain COM call; a device without a volume control fails to activate it.
        let volume: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|e| MicVolumeError::Unsupported(format!("Activate: {e}")))?;

        let (mut min_db, mut max_db, mut step_db) = (0.0_f32, 0.0_f32, 0.0_f32);
        // SAFETY: the out-pointers are valid for the call.
        unsafe { volume.GetVolumeRange(&mut min_db, &mut max_db, &mut step_db) }
            .map_err(|e| MicVolumeError::Unsupported(format!("GetVolumeRange: {e}")))?;
        let level = read_level(&volume)
            .map_err(|e| MicVolumeError::Unsupported(format!("no readable level: {e}")))?;

        let callback: IAudioEndpointVolumeCallback = VolumeCallback { notify }.into();
        // SAFETY: `callback` is a live COM object; the registration is undone in `Bound::drop`.
        unsafe { volume.RegisterControlChangeNotify(&callback) }
            .map_err(|e| device_error("RegisterControlChangeNotify", &e))?;
        self.bound = Some(Bound { volume, callback });
        Ok(Binding {
            range: VolumeRange {
                min_db,
                max_db,
                step_db,
            },
            level,
        })
    }

    fn unbind(&mut self) {
        self.bound = None;
    }

    fn read(&mut self) -> Result<MicLevel, MicVolumeError> {
        let bound = self.bound.as_ref().ok_or(MicVolumeError::NotBound)?;
        read_level(&bound.volume)
    }

    fn set_db(&mut self, db: f32) -> Result<(), MicVolumeError> {
        let bound = self.bound.as_ref().ok_or(MicVolumeError::NotBound)?;
        let context = own_context();
        // SAFETY: `context` outlives the call.
        unsafe { bound.volume.SetMasterVolumeLevel(db, &context) }
            .map_err(|e| device_error("SetMasterVolumeLevel", &e))
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), MicVolumeError> {
        let bound = self.bound.as_ref().ok_or(MicVolumeError::NotBound)?;
        let context = own_context();
        // SAFETY: `context` outlives the call.
        unsafe { bound.volume.SetMute(muted, &context) }.map_err(|e| device_error("SetMute", &e))
    }
}

/// Every active capture endpoint as `(id, friendly name)`; read-only, for diagnostics.
pub fn capture_endpoints() -> Result<Vec<(String, String)>, MicVolumeError> {
    let _com = ComScope::init()?;
    // SAFETY: COM is initialised on this thread; the CLSID is constant.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| device_error("create IMMDeviceEnumerator", &e))?;
    // SAFETY: plain COM calls on live objects.
    let collection = unsafe { enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) }
        .map_err(|e| device_error("EnumAudioEndpoints", &e))?;
    let count = unsafe { collection.GetCount() }.map_err(|e| device_error("GetCount", &e))?;
    let mut endpoints = Vec::new();
    for index in 0..count {
        // SAFETY: `index` is below the reported count.
        let device = unsafe { collection.Item(index) }.map_err(|e| device_error("Item", &e))?;
        // SAFETY: the returned string is owned by us and released once.
        let id = unsafe {
            let raw = device.GetId().map_err(|e| device_error("GetId", &e))?;
            let id = raw.to_string().unwrap_or_default();
            CoTaskMemFree(Some(raw.0.cast_const().cast()));
            id
        };
        // SAFETY: plain COM calls on live objects.
        let name = unsafe {
            device
                .OpenPropertyStore(STGM_READ)
                .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName))
                .map(|value| value.to_string())
                .unwrap_or_default()
        };
        endpoints.push((id, name));
    }
    Ok(endpoints)
}
