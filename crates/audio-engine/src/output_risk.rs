//! Static feedback risk of a monitoring output (pure logic).
//!
//! Monitoring through speakers or a line out can be picked up by the microphone and build up
//! into acoustic feedback. Headphones and headsets are safe, and anything Windows does not
//! identify is not reported: a wrong warning is worse than none. Whether the output is the
//! microphone's own device is decided by the UI from [`usb_device_key`], against the microphone
//! actually in use.

use serde::Serialize;

/// `EndpointFormFactor` codes (`mmdeviceapi.h`).
const FORM_FACTOR_SPEAKERS: u32 = 1;
const FORM_FACTOR_LINE_LEVEL: u32 = 2;

/// Case-insensitive name fragments that say "worn on the head"; some wireless or USB headsets
/// report themselves as speakers.
const HEADPHONE_NAME_MARKERS: [&str; 7] = [
    "headphone",
    "headset",
    "earphone",
    "earbud",
    "airpods",
    "auricular",
    "audifono",
];

/// Marker of a USB adapter instance id; only USB gadgets get a key (an onboard sound chip serves
/// speakers and microphone jacks alike).
const USB_ID_MARKER: &str = "usb\\";

/// Why an output may be picked up by the microphone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputRisk {
    /// Speakers or a line out.
    Speakers,
}

/// The risk of monitoring through an endpoint; `None` means safe or not known to be a risk.
pub fn assess_output(form_factor: Option<u32>, name: &str) -> Option<OutputRisk> {
    if name_says_headphones(name) {
        return None;
    }
    match form_factor {
        Some(FORM_FACTOR_SPEAKERS | FORM_FACTOR_LINE_LEVEL) => Some(OutputRisk::Speakers),
        _ => None,
    }
}

fn name_says_headphones(name: &str) -> bool {
    let lower = name.to_lowercase();
    HEADPHONE_NAME_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// Identity of the USB device behind an endpoint, from its adapter instance id
/// (`{1}.USB\VID_xxxx&PID_xxxx&MI_00\...`): the same for the capture and render endpoints of
/// one device, `None` for anything that is not USB.
pub fn usb_device_key(hardware_id: &str) -> Option<String> {
    let rest = hardware_id
        .split_once('.')
        .map_or(hardware_id, |(_, rest)| rest)
        .to_lowercase();
    rest.starts_with(USB_ID_MARKER).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headphones_and_headsets_are_safe() {
        for code in [3, 5, 6] {
            assert_eq!(assess_output(Some(code), "Output"), None);
        }
    }

    #[test]
    fn speakers_and_line_out_are_a_risk() {
        for code in [1, 2] {
            assert_eq!(
                assess_output(Some(code), "Output"),
                Some(OutputRisk::Speakers)
            );
        }
    }

    #[test]
    fn unknown_and_digital_form_factors_are_not_reported() {
        for code in [Some(0), Some(7), Some(8), Some(9), Some(10), None] {
            assert_eq!(assess_output(code, "Output"), None);
        }
    }

    #[test]
    fn a_headphone_name_overrides_a_speakers_form_factor() {
        assert_eq!(assess_output(Some(1), "Casque Headset"), None);
        assert_eq!(assess_output(Some(1), "Audifonos PRO (PRO)"), None);
    }

    #[test]
    fn capture_and_render_of_one_usb_device_share_a_key() {
        let capture = r"{1}.USB\VID_3142&PID_0068&MI_00\6&1A2B";
        let render = r"{2}.USB\VID_3142&PID_0068&MI_00\6&1A2B";
        assert_eq!(usb_device_key(capture), usb_device_key(render));
        assert!(usb_device_key(capture).is_some());
        assert_ne!(
            usb_device_key(capture),
            usb_device_key(r"{2}.USB\VID_0D8C&PID_0014&MI_00\7&2")
        );
    }

    #[test]
    fn non_usb_endpoints_have_no_key() {
        assert_eq!(usb_device_key(r"{1}.HDAUDIO\FUNC_01&VEN_10EC\5&2"), None);
    }
}
