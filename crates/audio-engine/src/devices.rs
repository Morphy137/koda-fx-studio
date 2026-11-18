//! Device descriptions, classification and the automatic device choice (pure logic).

use serde::Serialize;

use crate::output_risk::OutputRisk;

/// USB vendor/product pair of the Fifine K688, as it appears in a hardware or instance id.
const K688_USB_ID: &str = "vid_3142&pid_0068";
/// Case-insensitive marker of the Fifine microphone family, used only when Windows gives no
/// hardware id for the endpoint.
const K688_NAME_FALLBACK_MARKER: &str = "fifine";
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
    /// A capture endpoint that is a real microphone (anything but a virtual cable output).
    Microphone,
    VirtualCable,
    Other,
}

/// A known microphone model whose quirks the engine handles explicitly. Every other microphone
/// works through the generic path, so a profile is an optimisation and never a requirement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MicProfile {
    FifineK688,
}

impl MicProfile {
    /// Windows presents the microphone as several channels that carry one physical signal, so
    /// the first channel is the signal and no downmix is needed.
    pub fn is_mono_presented_as_multichannel(self) -> bool {
        match self {
            Self::FifineK688 => true,
        }
    }

    /// The hardware mute makes the capture stream exact digital zeros, so digital silence means
    /// "muted on the device".
    pub fn mutes_to_digital_silence(self) -> bool {
        match self {
            Self::FifineK688 => true,
        }
    }
}

/// An active audio endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub flow: DeviceFlow,
    pub is_default: bool,
    pub kind: DeviceKind,
    /// The known microphone model, when the endpoint is one.
    pub profile: Option<MicProfile>,
    /// For a render endpoint: why monitoring through it may cause acoustic feedback; `None` when
    /// it is safe (headphones) or not a render endpoint.
    pub output_risk: Option<OutputRisk>,
    /// Identity of the USB device behind the endpoint (see `usb_device_key`), when it is USB.
    pub usb_key: Option<String>,
}

fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(needle)
}

/// Whether a name is the recording side of a VB-Audio virtual cable.
fn is_virtual_cable_capture_name(name: &str) -> bool {
    VIRTUAL_CABLE_VENDOR_MARKERS
        .iter()
        .any(|marker| contains_ignore_case(name, marker))
}

/// Classifies an endpoint from its flow and friendly name.
pub fn classify(flow: DeviceFlow, name: &str) -> DeviceKind {
    if flow == DeviceFlow::Capture && !is_virtual_cable_capture_name(name) {
        return DeviceKind::Microphone;
    }
    let is_stereo_cable_input = flow == DeviceFlow::Render
        && contains_ignore_case(name, CABLE_INPUT_NAME_MARKER)
        && !contains_ignore_case(name, CABLE_16_CHANNEL_MARKER);
    if is_stereo_cable_input {
        return DeviceKind::VirtualCable;
    }
    DeviceKind::Other
}

/// Recognises a known microphone model. The USB vendor/product id in the endpoint's hardware id
/// decides; the friendly name is consulted only when Windows reported no hardware id at all.
pub fn detect_profile(hardware_id: Option<&str>, name: &str) -> Option<MicProfile> {
    let known = match hardware_id.filter(|id| !id.is_empty()) {
        Some(id) => contains_ignore_case(id, K688_USB_ID),
        None => contains_ignore_case(name, K688_NAME_FALLBACK_MARKER),
    };
    known.then_some(MicProfile::FifineK688)
}

fn of_flow(devices: &[DeviceInfo], flow: DeviceFlow) -> impl Iterator<Item = &DeviceInfo> {
    devices.iter().filter(move |device| device.flow == flow)
}

/// Whether a capture endpoint is the recording side of a VB-Audio virtual cable.
///
/// Such an endpoint carries whatever is rendered to the cable, i.e. the
/// engine's own output: capturing from it would feed the engine back into
/// itself.
pub fn is_virtual_cable_capture(device: &DeviceInfo) -> bool {
    device.flow == DeviceFlow::Capture && is_virtual_cable_capture_name(&device.name)
}

/// The default capture endpoint, unless it is a virtual cable (never picked automatically,
/// see [`is_virtual_cable_capture`]). A saved choice is resolved before this, in `plan`.
pub fn default_capture_device(devices: &[DeviceInfo]) -> Option<&DeviceInfo> {
    of_flow(devices, DeviceFlow::Capture)
        .find(|device| device.is_default && !is_virtual_cable_capture(device))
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
            profile: None,
            output_risk: None,
            usb_key: None,
        }
    }

    /// A capture endpoint whose hardware id marks it as the K688.
    pub fn k688(id: &str, is_default: bool) -> DeviceInfo {
        let name = "Microphone (fifine Microphone)";
        DeviceInfo {
            profile: detect_profile(Some(r"USB\VID_3142&PID_0068&MI_00\6&1"), name),
            ..device(id, name, DeviceFlow::Capture, is_default)
        }
    }

    /// Removes an endpoint the way Windows does when it is unplugged: if it was the default
    /// capture endpoint, the first remaining real microphone becomes the default.
    pub fn without(devices: Vec<DeviceInfo>, id: &str) -> Vec<DeviceInfo> {
        let removed_default = devices
            .iter()
            .any(|entry| entry.id == id && entry.is_default && entry.flow == DeviceFlow::Capture);
        let mut remaining: Vec<_> = devices.into_iter().filter(|entry| entry.id != id).collect();
        if removed_default
            && let Some(next) = remaining
                .iter_mut()
                .find(|entry| entry.kind == DeviceKind::Microphone)
        {
            next.is_default = true;
        }
        remaining
    }

    /// A device list shaped like the owner's machine.
    pub fn owner_machine() -> Vec<DeviceInfo> {
        vec![
            k688("cap-mic", true),
            device(
                "cap-cable",
                "CABLE Output (VB-Audio Virtual Cable)",
                DeviceFlow::Capture,
                false,
            ),
            device("cap-web", "Webcam Mic", DeviceFlow::Capture, false),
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
    fn classifies_by_flow_and_name_ignoring_case() {
        assert_eq!(
            classify(DeviceFlow::Capture, "Microphone (FIFINE Microphone)"),
            DeviceKind::Microphone
        );
        assert_eq!(
            classify(DeviceFlow::Capture, "Headset Mic (Anything)"),
            DeviceKind::Microphone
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
    fn the_k688_is_recognised_by_its_usb_id_first() {
        let hardware_id = r"{1}.USB\VID_3142&PID_0068&MI_00&2A1B&0&0000";
        assert_eq!(
            detect_profile(
                Some(hardware_id),
                "Microphone (whatever the user renamed it)"
            ),
            Some(MicProfile::FifineK688)
        );
        assert_eq!(
            detect_profile(
                Some(r"USB\VID_046D&PID_0A38"),
                "Microphone (fifine Microphone)"
            ),
            None
        );
    }

    #[test]
    fn the_name_is_only_a_fallback_without_a_hardware_id() {
        assert_eq!(
            detect_profile(None, "Microphone (FIFINE Microphone)"),
            Some(MicProfile::FifineK688)
        );
        assert_eq!(
            detect_profile(Some(""), "Microphone (fifine Microphone)"),
            Some(MicProfile::FifineK688)
        );
        assert_eq!(detect_profile(None, "Webcam Mic"), None);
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
    fn capture_is_the_windows_default_not_a_preferred_brand() {
        let mut devices = owner_machine();
        for entry in &mut devices {
            entry.is_default = entry.id == "cap-web";
        }
        assert_eq!(default_capture_device(&devices).unwrap().id, "cap-web");
    }

    #[test]
    fn capture_follows_the_default_when_the_k688_is_unplugged() {
        let devices = without(owner_machine(), "cap-mic");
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
