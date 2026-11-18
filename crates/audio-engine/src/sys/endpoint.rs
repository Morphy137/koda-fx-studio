//! Endpoint enumeration through `IMMDeviceEnumerator`.

use std::ffi::c_void;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, EDataFlow, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
    eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, HSTRING, PWSTR};

use crate::devices::DeviceFlow;
use crate::error::{EngineError, Result, Step};

/// An endpoint as reported by Windows.
#[derive(Debug, Clone)]
pub struct RawEndpoint {
    pub id: String,
    pub name: String,
    /// Hardware id of the device behind the endpoint (for USB audio it holds the VID/PID),
    /// when Windows exposes one.
    pub hardware_id: Option<String>,
    /// `EndpointFormFactor` code of the endpoint (speakers, headphones, ...), when exposed.
    pub form_factor: Option<u32>,
}

/// The endpoint property that holds the instance id of the audio adapter behind the endpoint,
/// e.g. `{1}.USB\VID_3142&PID_0068&MI_00\...` (undocumented but long-stable).
const PKEY_ENDPOINT_ADAPTER_INSTANCE_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
    pid: 2,
};

/// `PKEY_AudioEndpoint_FormFactor`: the physical kind of the endpoint as a `u32`.
const PKEY_ENDPOINT_FORM_FACTOR: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
    pid: 0,
};

fn data_flow(flow: DeviceFlow) -> EDataFlow {
    match flow {
        DeviceFlow::Capture => eCapture,
        DeviceFlow::Render => eRender,
    }
}

pub fn create_enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: COM is initialised on this thread by the caller's `ComGuard`; the CLSID is constant.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .step("create IMMDeviceEnumerator")
}

/// Lists the active endpoints of one direction, in the order Windows reports them.
pub fn list_endpoints(
    enumerator: &IMMDeviceEnumerator,
    flow: DeviceFlow,
) -> Result<Vec<RawEndpoint>> {
    // SAFETY: plain COM call on a live enumerator.
    let collection = unsafe { enumerator.EnumAudioEndpoints(data_flow(flow), DEVICE_STATE_ACTIVE) }
        .step("IMMDeviceEnumerator::EnumAudioEndpoints")?;
    // SAFETY: plain COM call on a live collection.
    let count = unsafe { collection.GetCount() }.step("IMMDeviceCollection::GetCount")?;

    let mut endpoints = Vec::new();
    for index in 0..count {
        // SAFETY: `index` is below the count just reported by the collection.
        let device = unsafe { collection.Item(index) }.step("IMMDeviceCollection::Item")?;
        endpoints.push(RawEndpoint {
            id: endpoint_id(&device)?,
            name: friendly_name(&device).unwrap_or_else(|error| format!("<unknown name: {error}>")),
            hardware_id: hardware_id(&device),
            form_factor: form_factor(&device),
        });
    }
    Ok(endpoints)
}

/// Id of the default (console role) endpoint of one direction, if there is one.
pub fn default_endpoint_id(enumerator: &IMMDeviceEnumerator, flow: DeviceFlow) -> Option<String> {
    // SAFETY: plain COM call on a live enumerator; it fails when no default endpoint exists.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(data_flow(flow), eConsole) }.ok()?;
    endpoint_id(&device).ok()
}

pub fn open_endpoint(enumerator: &IMMDeviceEnumerator, id: &str) -> Result<IMMDevice> {
    let wide_id = HSTRING::from(id);
    // SAFETY: `wide_id` is a NUL-terminated UTF-16 string that outlives the call.
    unsafe { enumerator.GetDevice(&wide_id) }.step("IMMDeviceEnumerator::GetDevice")
}

fn endpoint_id(device: &IMMDevice) -> Result<String> {
    // SAFETY: plain COM call; on success the returned string is owned by the caller.
    let raw: PWSTR = unsafe { device.GetId() }.step("IMMDevice::GetId")?;
    // SAFETY: `raw` is a valid NUL-terminated UTF-16 string allocated by COM.
    let id = unsafe { raw.to_string() };
    // SAFETY: GetId documents that the caller releases the string with CoTaskMemFree, once.
    unsafe { CoTaskMemFree(Some(raw.0.cast::<c_void>().cast_const())) };
    id.map_err(|error| EngineError::Windows {
        step: "decode the endpoint id".to_owned(),
        hresult: 0x8000_4005,
        message: error.to_string(),
    })
}

fn friendly_name(device: &IMMDevice) -> Result<String> {
    // SAFETY: plain COM call on a live device.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.step("OpenPropertyStore")?;
    // SAFETY: the key is a valid constant and the store is alive.
    let value = unsafe { store.GetValue(&PKEY_Device_FriendlyName) }
        .step("IPropertyStore::GetValue(FriendlyName)")?;
    Ok(value.to_string())
}

/// Best effort: a missing or unreadable property just means the model is not known by id.
fn hardware_id(device: &IMMDevice) -> Option<String> {
    // SAFETY: plain COM call on a live device.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    // SAFETY: the key is a valid constant and the store is alive.
    let value = unsafe { store.GetValue(&PKEY_ENDPOINT_ADAPTER_INSTANCE_ID) }.ok()?;
    Some(value.to_string()).filter(|id| !id.is_empty())
}

/// Best effort: a missing property is reported as unknown by the caller.
fn form_factor(device: &IMMDevice) -> Option<u32> {
    // SAFETY: plain COM call on a live device.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    // SAFETY: the key is a valid constant and the store is alive.
    let value = unsafe { store.GetValue(&PKEY_ENDPOINT_FORM_FACTOR) }.ok()?;
    u32::try_from(&value).ok()
}
