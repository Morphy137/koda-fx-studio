//! Read-only access to the "Listen to this device" setting of a capture endpoint.

use crate::ListenSetting;
use crate::windows_backend::take_string;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::IMMDevice;
use windows::Win32::System::Com::STGM_READ;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PropVariantToBoolean, PropVariantToStringAlloc,
};
use windows::Win32::System::Variant::{VT_BOOL, VT_EMPTY, VT_LPWSTR};
use windows::core::GUID;

/// Property set of the Listen feature in an endpoint's property store.
const LISTEN_FMTID: GUID = GUID::from_u128(0x24dbb0fc_9311_4b3d_9cf0_18ff155639d4);
/// Playback endpoint ID the capture is played to (`VT_LPWSTR`; empty is the default device).
const LISTEN_TARGET: PROPERTYKEY = PROPERTYKEY {
    fmtid: LISTEN_FMTID,
    pid: 0,
};
/// The "Listen to this device" checkbox (`VT_BOOL`; absent when never configured).
const LISTEN_ENABLED: PROPERTYKEY = PROPERTYKEY {
    fmtid: LISTEN_FMTID,
    pid: 1,
};

/// Reads the Listen setting of `device`.
///
/// These keys are undocumented, but they are the ones the Windows Sound control panel and
/// the MMDevices registry hive use, and they have been stable since Windows Vista. Reading
/// is safe: the property store is opened with `STGM_READ`, so nothing here can write it,
/// and an unexpected value type is an error (reported as unknown), never a guess.
pub(crate) fn read_listen_setting(device: &IMMDevice) -> Result<ListenSetting, String> {
    // SAFETY: read-only property store of a live endpoint on this worker's MTA.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }
        .map_err(|e| format!("OpenPropertyStore: {e}"))?;
    let enabled =
        unsafe { store.GetValue(&LISTEN_ENABLED) }.map_err(|e| format!("read Listen flag: {e}"))?;
    let enabled = match enabled.vt() {
        VT_EMPTY => false,
        // SAFETY: the variant holds a boolean, checked above.
        VT_BOOL => unsafe { PropVariantToBoolean(&enabled) }
            .map_err(|e| format!("decode Listen flag: {e}"))?
            .as_bool(),
        other => return Err(format!("Listen flag has unexpected type {}", other.0)),
    };
    let target_id = unsafe { store.GetValue(&LISTEN_TARGET) }
        .ok()
        .and_then(|value| string_value(&value))
        .filter(|id| !id.is_empty());
    Ok(ListenSetting { enabled, target_id })
}

fn string_value(value: &PROPVARIANT) -> Option<String> {
    if value.vt() != VT_LPWSTR {
        return None;
    }
    // SAFETY: the variant holds a string, checked above; take_string frees the copy.
    let raw = unsafe { PropVariantToStringAlloc(value) }.ok()?;
    take_string(raw).ok()
}
