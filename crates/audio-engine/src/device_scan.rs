//! Enumeration of the active audio endpoints (read-only; changes nothing on the system).

use crate::devices::{DeviceFlow, DeviceInfo, classify};
use crate::error::Result;
use crate::sys::{ComGuard, create_enumerator, default_endpoint_id, list_endpoints};

/// Lists the active capture and render endpoints.
pub fn list_devices() -> Result<Vec<DeviceInfo>> {
    let _com = ComGuard::init_mta()?;
    let enumerator = create_enumerator()?;

    let mut devices = Vec::new();
    for flow in [DeviceFlow::Capture, DeviceFlow::Render] {
        let default_id = default_endpoint_id(&enumerator, flow);
        for endpoint in list_endpoints(&enumerator, flow)? {
            devices.push(DeviceInfo {
                is_default: default_id.as_deref() == Some(endpoint.id.as_str()),
                kind: classify(flow, &endpoint.name),
                id: endpoint.id,
                name: endpoint.name,
                flow,
            });
        }
    }
    Ok(devices)
}
