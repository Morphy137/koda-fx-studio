//! Decides whether Windows "Listen to this device" can carry the voice into a stream.
//!
//! Pure policy over readings the routing worker already took; no OS calls.

use crate::AudioDevice;
use fs_audio_engine::{DeviceFlow, is_virtual_cable_capture};
use fs_routing::ListenReading;

/// What the Listen readings say about the endpoints that carry the voice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenVerdict {
    /// `Some(true)`: Listen is on for a relevant endpoint. `Some(false)`: every relevant
    /// endpoint reads off. `None`: a relevant endpoint could not be read.
    pub listen: Option<bool>,
    /// The endpoints with Listen on and where they play to; only set when `listen` is
    /// `Some(true)`.
    pub detail: Option<String>,
}

/// Capture endpoints that carry the voice: the microphone in use and any virtual cable output.
/// Listen on either plays the voice to a render device a screen share can capture. Other
/// microphones in the system do not carry it.
fn is_voice_endpoint(device: &AudioDevice, active_capture_id: Option<&str>) -> bool {
    device.flow == DeviceFlow::Capture
        && (active_capture_id == Some(device.id.as_str()) || is_virtual_cable_capture(device))
}

/// `devices` is the active endpoint list the readings are matched against and
/// `active_capture_id` the capture endpoint the engine is using (or would use); a failed list
/// (`device_error`) or failed `readings` leaves the answer unknown.
pub fn evaluate(
    readings: &Result<Vec<ListenReading>, String>,
    devices: &[AudioDevice],
    active_capture_id: Option<&str>,
    device_error: Option<&str>,
) -> ListenVerdict {
    let unknown = ListenVerdict {
        listen: None,
        detail: None,
    };
    let Ok(readings) = readings else {
        return unknown;
    };
    if device_error.is_some() {
        return unknown;
    }
    let mut enabled = Vec::new();
    let mut unreadable = false;
    for device in devices
        .iter()
        .filter(|d| is_voice_endpoint(d, active_capture_id))
    {
        let setting = readings
            .iter()
            .find(|r| r.endpoint_id == device.id)
            .map(|r| &r.setting);
        match setting {
            Some(Ok(setting)) if setting.enabled => {
                let target = setting
                    .target_id
                    .as_deref()
                    .and_then(|id| {
                        devices
                            .iter()
                            .find(|d| d.flow == DeviceFlow::Render && d.id == id)
                    })
                    .map(|d| d.name.as_str());
                enabled.push(match target {
                    Some(target) => format!("{} \u{2192} {target}", device.name),
                    None => device.name.clone(),
                });
            }
            Some(Ok(_)) => {}
            Some(Err(_)) | None => unreadable = true,
        }
    }
    if !enabled.is_empty() {
        return ListenVerdict {
            listen: Some(true),
            detail: Some(enabled.join("; ")),
        };
    }
    if unreadable {
        return unknown;
    }
    ListenVerdict {
        listen: Some(false),
        detail: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_audio_engine::DeviceKind;
    use fs_routing::ListenSetting;

    fn device(id: &str, name: &str, flow: DeviceFlow, kind: DeviceKind) -> AudioDevice {
        AudioDevice {
            id: id.into(),
            name: name.into(),
            flow,
            is_default: false,
            kind,
            profile: None,
            output_risk: None,
            usb_key: None,
        }
    }
    fn mic() -> AudioDevice {
        device(
            "mic",
            "USB Microphone",
            DeviceFlow::Capture,
            DeviceKind::Microphone,
        )
    }
    fn cable() -> AudioDevice {
        device(
            "cable",
            "CABLE Output",
            DeviceFlow::Capture,
            DeviceKind::VirtualCable,
        )
    }
    fn speakers() -> AudioDevice {
        device("spk", "Speakers", DeviceFlow::Render, DeviceKind::Other)
    }
    fn webcam() -> AudioDevice {
        device(
            "cam",
            "Webcam mic",
            DeviceFlow::Capture,
            DeviceKind::Microphone,
        )
    }
    fn reading(id: &str, enabled: bool, target: Option<&str>) -> ListenReading {
        ListenReading {
            endpoint_id: id.into(),
            name: id.into(),
            setting: Ok(ListenSetting {
                enabled,
                target_id: target.map(Into::into),
            }),
        }
    }
    fn failed(id: &str) -> ListenReading {
        ListenReading {
            endpoint_id: id.into(),
            name: id.into(),
            setting: Err("OpenPropertyStore: denied".into()),
        }
    }
    fn run(readings: Vec<ListenReading>, devices: &[AudioDevice]) -> ListenVerdict {
        evaluate(&Ok(readings), devices, Some("mic"), None)
    }

    #[test]
    fn all_relevant_endpoints_off_is_known_off() {
        let verdict = run(
            vec![reading("mic", false, None), reading("cable", false, None)],
            &[mic(), cable(), speakers()],
        );
        assert_eq!(verdict.listen, Some(false));
        assert_eq!(verdict.detail, None);
    }

    #[test]
    fn listen_on_the_microphone_names_the_device_and_target() {
        let verdict = run(
            vec![
                reading("mic", true, Some("spk")),
                reading("cable", false, None),
            ],
            &[mic(), cable(), speakers()],
        );
        assert_eq!(verdict.listen, Some(true));
        assert_eq!(
            verdict.detail.as_deref(),
            Some("USB Microphone \u{2192} Speakers")
        );
    }

    #[test]
    fn listen_on_the_cable_output_counts_and_default_target_is_omitted() {
        let verdict = run(
            vec![reading("mic", false, None), reading("cable", true, None)],
            &[mic(), cable(), speakers()],
        );
        assert_eq!(verdict.listen, Some(true));
        assert_eq!(verdict.detail.as_deref(), Some("CABLE Output"));
    }

    #[test]
    fn both_endpoints_with_listen_on_are_listed() {
        let verdict = run(
            vec![reading("mic", true, None), reading("cable", true, None)],
            &[mic(), cable()],
        );
        assert_eq!(
            verdict.detail.as_deref(),
            Some("USB Microphone; CABLE Output")
        );
    }

    #[test]
    fn microphones_other_than_the_active_one_are_not_relevant() {
        let verdict = run(
            vec![reading("mic", false, None), reading("cam", true, None)],
            &[mic(), webcam()],
        );
        assert_eq!(verdict.listen, Some(false));
    }

    #[test]
    fn any_active_microphone_counts_not_only_a_known_model() {
        let verdict = evaluate(
            &Ok(vec![reading("cam", true, Some("spk"))]),
            &[webcam(), speakers()],
            Some("cam"),
            None,
        );
        assert_eq!(verdict.listen, Some(true));
        assert_eq!(
            verdict.detail.as_deref(),
            Some("Webcam mic \u{2192} Speakers")
        );
    }

    #[test]
    fn an_unreadable_relevant_endpoint_is_unknown_unless_another_is_on() {
        let devices = [mic(), cable()];
        let unknown = run(vec![reading("mic", false, None), failed("cable")], &devices);
        assert_eq!(unknown.listen, None);
        let on = run(vec![failed("mic"), reading("cable", true, None)], &devices);
        assert_eq!(on.listen, Some(true));
    }

    #[test]
    fn a_relevant_endpoint_without_a_reading_is_unknown() {
        let verdict = run(vec![reading("cable", false, None)], &[mic(), cable()]);
        assert_eq!(verdict.listen, None);
    }

    #[test]
    fn failed_readings_or_device_list_are_unknown() {
        let devices = [mic()];
        assert_eq!(
            evaluate(&Err("com".into()), &devices, Some("mic"), None).listen,
            None
        );
        assert_eq!(
            evaluate(
                &Ok(vec![reading("mic", true, None)]),
                &devices,
                Some("mic"),
                Some("down")
            )
            .listen,
            None
        );
    }

    #[test]
    fn no_relevant_endpoint_connected_means_nothing_can_leak() {
        assert_eq!(run(vec![], &[webcam(), speakers()]).listen, Some(false));
    }
}
