//! Reads what Windows knows about a capture endpoint: its properties, the device node behind it
//! (Configuration Manager) and the shared-mode mix format. Nothing is written or opened for
//! streaming, and no administrator rights are needed.

use std::ffi::c_void;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL,
    CM_Locate_DevNodeW, CR_SUCCESS,
};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_DeviceDesc, PKEY_Device_FriendlyName, PKEY_DeviceInterface_FriendlyName,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_HardwareIds, DEVPKEY_Device_Manufacturer,
    DEVPROPTYPE,
};
use windows::Win32::Foundation::{DEVPROPKEY, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::core::{GUID, HSTRING, PCWSTR};

use crate::mic_info::{
    MicDeviceInfo, meaningful_manufacturer, parse_firmware_revision, parse_instance_id,
    strip_instance_prefix,
};

/// Instance id of the audio adapter behind an endpoint (undocumented but long-stable).
const PKEY_ENDPOINT_ADAPTER_INSTANCE_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
    pid: 2,
};

/// Keeps COM initialised for the calling thread (command threads have none by default).
struct ComScope(bool);

impl ComScope {
    fn enter() -> Self {
        // SAFETY: plain initialisation call; balanced in `Drop` only when it succeeded.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful `CoInitializeEx` in `enter`.
            unsafe { CoUninitialize() };
        }
    }
}

fn endpoint_string(device: &IMMDevice, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: plain COM calls on a live device; the key outlives them.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    let value = unsafe { store.GetValue(key) }.ok()?.to_string();
    Some(value).filter(|text| !text.trim().is_empty())
}

/// One device-node property as raw UTF-16 units (strings and multi-strings alike).
fn node_property(node: u32, key: &DEVPROPKEY) -> Option<Vec<u16>> {
    let mut kind = DEVPROPTYPE::default();
    let mut bytes = 0u32;
    // SAFETY: the first call only asks for the required size; every pointer refers to a live local.
    unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, None, &mut bytes, 0) };
    if bytes == 0 {
        return None;
    }
    let mut units = vec![0u16; (bytes as usize).div_ceil(2)];
    // SAFETY: the buffer holds at least `bytes` bytes and outlives the call.
    let result = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            key,
            &mut kind,
            Some(units.as_mut_ptr().cast()),
            &mut bytes,
            0,
        )
    };
    (result == CR_SUCCESS).then_some(units)
}

fn node_string(node: u32, key: &DEVPROPKEY) -> Option<String> {
    let units = node_property(node, key)?;
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..end])).filter(|text| !text.trim().is_empty())
}

fn node_multi_string(node: u32, key: &DEVPROPKEY) -> Vec<String> {
    node_property(node, key)
        .map(|units| {
            units
                .split(|&unit| unit == 0)
                .filter(|part| !part.is_empty())
                .map(String::from_utf16_lossy)
                .collect()
        })
        .unwrap_or_default()
}

fn node_instance_id(node: u32) -> Option<String> {
    let mut buffer = [0u16; 400];
    // SAFETY: the buffer is a live local and the slice carries its length.
    let result = unsafe { CM_Get_Device_IDW(node, &mut buffer, 0) };
    if result != CR_SUCCESS {
        return None;
    }
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..end]))
}

fn locate_node(instance_id: &str) -> Option<u32> {
    let wide = HSTRING::from(instance_id);
    let mut node = 0u32;
    // SAFETY: `wide` is NUL-terminated and outlives the call; `node` is a live local.
    let result =
        unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) };
    (result == CR_SUCCESS).then_some(node)
}

fn parent_node(node: u32) -> Option<u32> {
    let mut parent = 0u32;
    // SAFETY: `parent` is a live local.
    (unsafe { CM_Get_Parent(&mut parent, node, 0) } == CR_SUCCESS).then_some(parent)
}

fn mix_format(device: &IMMDevice) -> Option<(u32, u16, u16)> {
    // SAFETY: activating an audio client and reading its mix format opens no stream.
    let client = unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }.ok()?;
    let format = unsafe { client.GetMixFormat() }.ok()?;
    if format.is_null() {
        return None;
    }
    // SAFETY: WASAPI returned a valid WAVEFORMATEX; it is freed once, right after the read.
    let header = unsafe { format.read_unaligned() };
    unsafe { CoTaskMemFree(Some(format.cast::<c_void>().cast_const())) };
    Some((
        header.nSamplesPerSec,
        header.nChannels,
        header.wBitsPerSample,
    ))
}

/// Describes one capture endpoint. Anything Windows does not report stays `None`.
pub fn read_mic_info(endpoint_id: &str) -> Result<MicDeviceInfo, String> {
    let _com = ComScope::enter();
    // SAFETY: COM is initialised by the scope above; the CLSID is constant.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|error| format!("create IMMDeviceEnumerator: {error}"))?;
    let wide_id = HSTRING::from(endpoint_id);
    // SAFETY: `wide_id` is NUL-terminated and outlives the call.
    let device = unsafe { enumerator.GetDevice(&wide_id) }
        .map_err(|error| format!("IMMDeviceEnumerator::GetDevice: {error}"))?;

    let mut info = MicDeviceInfo {
        endpoint_id: endpoint_id.to_owned(),
        name: endpoint_string(&device, &PKEY_Device_FriendlyName).unwrap_or_default(),
        model: endpoint_string(&device, &PKEY_DeviceInterface_FriendlyName)
            .or_else(|| endpoint_string(&device, &PKEY_Device_DeviceDesc)),
        ..MicDeviceInfo::default()
    };
    if let Some((rate, channels, bits)) = mix_format(&device) {
        info.sample_rate = Some(rate);
        info.channels = Some(channels);
        info.bits_per_sample = Some(bits);
    }

    let Some(adapter_id) = endpoint_string(&device, &PKEY_ENDPOINT_ADAPTER_INSTANCE_ID) else {
        return Ok(info);
    };
    let parts = parse_instance_id(&adapter_id);
    info.connection = parts.connection;
    info.bus = parts.bus;
    info.vendor_id = parts.vendor_id;
    info.product_id = parts.product_id;
    info.serial = parts.serial;

    // The audio interface node is usually a child (`MI_xx`) of the composite USB device, which
    // carries the serial number and the revision.
    let Some(node) = locate_node(strip_instance_prefix(&adapter_id)) else {
        return Ok(info);
    };
    let mut hardware_ids = Vec::new();
    for node in [Some(node), parent_node(node)].into_iter().flatten() {
        hardware_ids.extend(node_multi_string(node, &DEVPKEY_Device_HardwareIds));
        if info.serial.is_none() {
            info.serial = node_instance_id(node).and_then(|id| parse_instance_id(&id).serial);
        }
        if info.manufacturer.is_none() {
            info.manufacturer = node_string(node, &DEVPKEY_Device_Manufacturer)
                .and_then(|value| meaningful_manufacturer(&value));
        }
        if info.model.is_none() {
            info.model = node_string(node, &DEVPKEY_Device_BusReportedDeviceDesc);
        }
    }
    info.firmware_revision = parse_firmware_revision(&hardware_ids);
    Ok(info)
}
