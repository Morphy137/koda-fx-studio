//! Enumeration of the active audio endpoints (read-only; changes nothing on the system).

use windows::Win32::Media::Audio::IMMDeviceEnumerator;

use crate::devices::{DeviceFlow, DeviceInfo, DeviceKind, classify, detect_profile};
use crate::error::Result;
use crate::output_risk::{assess_output, usb_device_key};
use crate::sys::{ComGuard, create_enumerator, default_endpoint_id, list_endpoints};

/// Lists the active capture and render endpoints.
pub fn list_devices() -> Result<Vec<DeviceInfo>> {
    let _com = ComGuard::init_mta()?;
    let enumerator = create_enumerator()?;
    list_devices_on(&enumerator)
}

/// Lists the active endpoints through an enumerator the caller already owns (COM initialised).
pub(crate) fn list_devices_on(enumerator: &IMMDeviceEnumerator) -> Result<Vec<DeviceInfo>> {
    let mut devices = Vec::new();
    for flow in [DeviceFlow::Capture, DeviceFlow::Render] {
        let default_id = default_endpoint_id(enumerator, flow);
        for endpoint in list_endpoints(enumerator, flow)? {
            let kind = classify(flow, &endpoint.name);
            let profile = (kind == DeviceKind::Microphone)
                .then(|| detect_profile(endpoint.hardware_id.as_deref(), &endpoint.name))
                .flatten();
            let output_risk = (flow == DeviceFlow::Render)
                .then(|| assess_output(endpoint.form_factor, &endpoint.name))
                .flatten();
            let usb_key = endpoint.hardware_id.as_deref().and_then(usb_device_key);
            devices.push(DeviceInfo {
                is_default: default_id.as_deref() == Some(endpoint.id.as_str()),
                kind,
                profile,
                output_risk,
                usb_key,
                id: endpoint.id,
                name: endpoint.name,
                flow,
            });
        }
    }
    Ok(devices)
}
