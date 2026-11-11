//! Device descriptions, classification and the automatic device choice (pure logic).

use serde::Serialize;

/// Case-insensitive marker of the Fifine microphone family.
const K688_NAME_MARKER: &str = "fifine";
/// Case-insensitive marker of the stereo VB-Cable render endpoint.
const CABLE_INPUT_NAME_MARKER: &str = "cable input";
/// Case-insensitive marker of the 16-channel VB-Cable endpoint, never used.
const CABLE_16_CHANNEL_MARKER: &str = "16ch";
/// Case-insensitive markers of VB-Audio virtual cable endpoints of any flow.
const VIRTUAL_CABLE_VENDOR_MARKERS: [&str; 2] = ["vb-audio", "cable output"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceFlow {
    Capture,
    Render,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    K688,
    VirtualCable,
    Other,
}

/// An active audio endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub flow: DeviceFlow,
    pub is_default: bool,
    pub kind: DeviceKind,
}

fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(needle)
}

/// Classifies an endpoint from its flow and friendly name.
pub fn classify(flow: DeviceFlow, name: &str) -> DeviceKind {
    if contains_ignore_case(name, K688_NAME_MARKER) {
        return DeviceKind::K688;
    }
    let is_stereo_cable_input = flow == DeviceFlow::Render
        && contains_ignore_case(name, CABLE_INPUT_NAME_MARKER)
        && !contains_ignore_case(name, CABLE_16_CHANNEL_MARKER);
    if is_stereo_cable_input {
        return DeviceKind::VirtualCable;
    }
    DeviceKind::Other
}

fn of_flow(devices: &[DeviceInfo], flow: DeviceFlow) -> impl Iterator<Item = &DeviceInfo> {
    devices.iter().filter(move |device| device.flow == flow)
}

/// Whether a capture endpoint is the recording side of a VB-Audio virtual cable.
///
/// Such an endpoint carries whatever is rendered to the cable, i.e. the
/// engine's own output: capturing from it would feed the engine back into
/// itself.
fn is_virtual_cable_capture(device: &DeviceInfo) -> bool {
    device.flow == DeviceFlow::Capture
        && VIRTUAL_CABLE_VENDOR_MARKERS
            .iter()
            .any(|marker| contains_ignore_case(&device.name, marker))
}

/// The K688 if present, otherwise the default capture endpoint, unless that
/// default is a virtual cable (never picked automatically, see
/// [`is_virtual_cable_capture`]).
pub fn default_capture_device(devices: &[DeviceInfo]) -> Option<&DeviceInfo> {
    of_flow(devices, DeviceFlow::Capture)
        .find(|device| device.kind == DeviceKind::K688)
        .or_else(|| {
            of_flow(devices, DeviceFlow::Capture)
                .find(|device| device.is_default && !is_virtual_cable_capture(device))
        })
}

/// The two-channel "CABLE Input" endpoint.
pub fn default_cable_device(devices: &[DeviceInfo]) -> Option<&DeviceInfo> {
    of_flow(devices, DeviceFlow::Render).find(|device| device.kind == DeviceKind::VirtualCable)
}

/// The default render endpoint.
pub fn default_monitor_device(devices: &[DeviceInfo]) -> Option<&DeviceInfo> {
    of_flow(devices, DeviceFlow::Render).find(|device| device.is_default)
}

/// The automatic choices for the three roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultDevices<'a> {
    pub capture: Option<&'a DeviceInfo>,
    pub cable: Option<&'a DeviceInfo>,
    pub monitor: Option<&'a DeviceInfo>,
}

/// Picks the default capture, cable and monitor endpoints.
pub fn pick_default_devices(devices: &[DeviceInfo]) -> DefaultDevices<'_> {
    DefaultDevices {
        capture: default_capture_device(devices),
        cable: default_cable_device(devices),
        monitor: default_monitor_device(devices),
    }
}

/// Looks an endpoint up by id, restricted to one flow.
pub fn find_device<'a>(
    devices: &'a [DeviceInfo],
    flow: DeviceFlow,
    id: &str,
) -> Option<&'a DeviceInfo> {
    of_flow(devices, flow).find(|device| device.id == id)
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    pub fn device(id: &str, name: &str, flow: DeviceFlow, is_default: bool) -> DeviceInfo {
        DeviceInfo {
            id: id.to_owned(),
            name: name.to_owned(),
            flow,
            is_default,
            kind: classify(flow, name),
        }
    }

    /// A device list shaped like the owner's machine.
    pub fn owner_machine() -> Vec<DeviceInfo> {
        vec![
            device(
                "cap-mic",
                "Microphone (fifine Microphone)",
                DeviceFlow::Capture,
                false,
            ),
            device(
                "cap-cable",
                "CABLE Output (VB-Audio Virtual Cable)",
                DeviceFlow::Capture,
                false,
            ),
            device("cap-web", "Webcam Mic", DeviceFlow::Capture, true),
            device("ren-head", "Audifonos PRO", DeviceFlow::Render, true),
            device(
                "ren-cable",
                "CABLE Input (VB-Audio Virtual Cable)",
                DeviceFlow::Render,
                false,
            ),
            device(
                "ren-cable16",
                "CABLE In 16ch (VB-Audio Virtual Cable)",
                DeviceFlow::Render,
                false,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    #[test]
    fn classifies_by_name_ignoring_case() {
        assert_eq!(
            classify(DeviceFlow::Capture, "Microphone (FIFINE Microphone)"),
            DeviceKind::K688
        );
        assert_eq!(
            classify(DeviceFlow::Render, "CABLE Input (VB-Audio Virtual Cable)"),
            DeviceKind::VirtualCable
        );
        assert_eq!(
            classify(DeviceFlow::Render, "cable input"),
            DeviceKind::VirtualCable
        );
        assert_eq!(
            classify(DeviceFlow::Render, "Headphones"),
            DeviceKind::Other
        );
    }

    #[test]
    fn cable_output_and_16_channel_cable_are_not_the_cable_input() {
        assert_eq!(
            classify(DeviceFlow::Capture, "CABLE Output (VB-Audio Virtual Cable)"),
            DeviceKind::Other
        );
        assert_eq!(
            classify(DeviceFlow::Render, "CABLE In 16ch (VB-Audio Virtual Cable)"),
            DeviceKind::Other
        );
    }

    #[test]
    fn capture_prefers_the_k688_over_the_default() {
        let devices = owner_machine();
        assert_eq!(default_capture_device(&devices).unwrap().id, "cap-mic");
    }

    #[test]
    fn capture_falls_back_to_the_default_endpoint() {
        let devices: Vec<_> = owner_machine()
            .into_iter()
            .filter(|device| device.kind != DeviceKind::K688)
            .collect();
        assert_eq!(default_capture_device(&devices).unwrap().id, "cap-web");
    }

    #[test]
    fn capture_never_falls_back_to_the_virtual_cable_output() {
        let devices = vec![
            device(
                "cap-cable",
                "CABLE Output (VB-Audio Virtual Cable)",
                DeviceFlow::Capture,
                true,
            ),
            device(
                "ren-cable",
                "CABLE Input (VB-Audio Virtual Cable)",
                DeviceFlow::Render,
                false,
            ),
        ];
        assert_eq!(default_capture_device(&devices), None);
    }

    #[test]
    fn cable_is_the_two_channel_input() {
        let devices = owner_machine();
        assert_eq!(default_cable_device(&devices).unwrap().id, "ren-cable");
    }

    #[test]
    fn monitor_is_the_default_render_endpoint() {
        let devices = owner_machine();
        assert_eq!(default_monitor_device(&devices).unwrap().id, "ren-head");
    }

    #[test]
    fn default_selection_bundles_the_three_roles() {
        let devices = owner_machine();
        let picked = pick_default_devices(&devices);
        assert_eq!(picked.capture.unwrap().id, "cap-mic");
        assert_eq!(picked.cable.unwrap().id, "ren-cable");
        assert_eq!(picked.monitor.unwrap().id, "ren-head");
    }

    #[test]
    fn missing_devices_give_none() {
        assert!(default_capture_device(&[]).is_none());
        assert!(default_cable_device(&[]).is_none());
        assert!(default_monitor_device(&[]).is_none());
    }

    #[test]
    fn find_respects_the_flow() {
        let devices = owner_machine();
        assert!(find_device(&devices, DeviceFlow::Render, "ren-cable").is_some());
        assert!(find_device(&devices, DeviceFlow::Capture, "ren-cable").is_none());
    }
}
