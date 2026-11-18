//! Static feedback risk of a monitoring output (pure logic).
//!
//! Monitoring through something the microphone can hear (speakers, a line out, the microphone's
//! own headphone jack) can build up into acoustic feedback. Headphones and headsets are safe.

use serde::Serialize;

/// `EndpointFormFactor` codes (`mmdeviceapi.h`).
const FORM_FACTOR_SPEAKERS: u32 = 1;
const FORM_FACTOR_LINE_LEVEL: u32 = 2;
const FORM_FACTOR_HEADPHONES: u32 = 3;
const FORM_FACTOR_HEADSET: u32 = 5;
const FORM_FACTOR_HANDSET: u32 = 6;

/// Case-insensitive name fragments that say "worn on the head", used when the form factor is
/// missing or contradicts the name (some wireless headsets report themselves as speakers).
const HEADPHONE_NAME_MARKERS: [&str; 7] = [
    "headphone",
    "headset",
    "earphone",
    "earbud",
    "airpods",
    "auricular",
    "buds",
];

/// Marker of a USB adapter instance id; only USB gadgets are matched as "the same device" (an
/// onboard sound chip serves speakers and microphone jacks alike).
const USB_ID_MARKER: &str = "usb\\";

/// Why an output may be picked up by the microphone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputRisk {
    /// Speakers or a line out.
    Speakers,
    /// Windows does not say what it is (HDMI, S/PDIF, wireless, ...).
    Unknown,
    /// The output is part of the same USB device as the microphone (its headphone jack).
    MicDevice,
}

/// The risk of monitoring through an endpoint; `None` means safe.
pub fn assess_output(
    form_factor: Option<u32>,
    name: &str,
    shares_device_with_mic: bool,
) -> Option<OutputRisk> {
    if shares_device_with_mic {
        return Some(OutputRisk::MicDevice);
    }
    if name_says_headphones(name) {
        return None;
    }
    match form_factor {
        Some(FORM_FACTOR_HEADPHONES | FORM_FACTOR_HEADSET | FORM_FACTOR_HANDSET) => None,
        Some(FORM_FACTOR_SPEAKERS | FORM_FACTOR_LINE_LEVEL) => Some(OutputRisk::Speakers),
        _ => Some(OutputRisk::Unknown),
    }
}

fn name_says_headphones(name: &str) -> bool {
    let lower = name.to_lowercase();
    HEADPHONE_NAME_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// Whether two adapter instance ids (`{1}.USB\VID_xxxx&PID_xxxx&MI_00\...`) name the same USB
/// device. The leading `{n}.` flow prefix is ignored.
pub fn same_usb_device(a: &str, b: &str) -> bool {
    let (a, b) = (strip_flow_prefix(a), strip_flow_prefix(b));
    a.to_lowercase().contains(USB_ID_MARKER) && a.eq_ignore_ascii_case(b)
}

fn strip_flow_prefix(id: &str) -> &str {
    id.split_once('.').map_or(id, |(_, rest)| rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headphones_and_headsets_are_safe() {
        for code in [3, 5, 6] {
            assert_eq!(assess_output(Some(code), "Output", false), None);
        }
    }

    #[test]
    fn speakers_and_line_out_are_a_risk() {
        for code in [1, 2] {
            assert_eq!(
                assess_output(Some(code), "Output", false),
                Some(OutputRisk::Speakers)
            );
        }
    }

    #[test]
    fn digital_and_missing_form_factors_are_unknown() {
        for code in [Some(0), Some(7), Some(8), Some(9), Some(10), None] {
            assert_eq!(
                assess_output(code, "Output", false),
                Some(OutputRisk::Unknown)
            );
        }
    }

    #[test]
    fn a_headphone_name_overrides_a_missing_or_wrong_form_factor() {
        assert_eq!(assess_output(None, "Headphones (WH-1000XM5)", false), None);
        assert_eq!(assess_output(Some(1), "Casque Headset", false), None);
        assert_eq!(assess_output(Some(10), "Auriculares (USB)", false), None);
    }

    #[test]
    fn the_microphones_own_device_is_a_risk_even_as_headphones() {
        assert_eq!(
            assess_output(Some(3), "Headphones (fifine)", true),
            Some(OutputRisk::MicDevice)
        );
    }

    #[test]
    fn only_usb_adapters_count_as_the_same_device() {
        let capture = r"{1}.USB\VID_3142&PID_0068&MI_00\6&1A2B";
        let render = r"{2}.USB\VID_3142&PID_0068&MI_00\6&1A2B";
        assert!(same_usb_device(capture, render));
        assert!(!same_usb_device(
            r"{1}.USB\VID_3142&PID_0068&MI_00\6&1A2B",
            r"{2}.USB\VID_0D8C&PID_0014&MI_00\7&2"
        ));
        let onboard = r"{1}.HDAUDIO\FUNC_01&VEN_10EC\5&2";
        assert!(!same_usb_device(onboard, onboard));
    }
}
