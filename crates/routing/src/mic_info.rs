//! Read-only description of a microphone endpoint (pure parsing; the Windows reads live in
//! `windows_mic_info`).

use serde::Serialize;

/// How the device behind an endpoint is attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    Usb,
    Bluetooth,
    /// Built-in (HD Audio), virtual or anything else.
    Other,
}

/// What an instance id tells without asking the device anything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstanceIdParts {
    pub connection: Option<Connection>,
    /// The enumerator segment as written (`USB`, `HDAUDIO`, ...), upper-cased.
    pub bus: Option<String>,
    pub vendor_id: Option<String>,
    pub product_id: Option<String>,
    /// A serial number the device reports. Windows-generated per-port ids are not serials.
    pub serial: Option<String>,
}

/// What a microphone reports about itself. Every field is optional: a missing one means the
/// device or its driver did not report it, not that something failed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MicDeviceInfo {
    pub endpoint_id: String,
    pub name: String,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub connection: Option<Connection>,
    pub bus: Option<String>,
    pub vendor_id: Option<String>,
    pub product_id: Option<String>,
    pub serial: Option<String>,
    /// USB `bcdDevice`, formatted `major.minor` (e.g. `01.00`).
    pub firmware_revision: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub bits_per_sample: Option<u16>,
}

/// Strips the `{n}.` prefix some endpoint properties put before the device instance id.
pub fn strip_instance_prefix(id: &str) -> &str {
    match id.strip_prefix('{').and_then(|rest| rest.split_once("}.")) {
        Some((_, rest)) => rest,
        None => id,
    }
}

/// The text after `key` (case-insensitive) in an `&`-separated hardware-id segment.
fn token_after<'a>(segment: &'a str, key: &str) -> Option<&'a str> {
    segment
        .split('&')
        .find_map(|token| {
            let head = token.get(..key.len())?;
            head.eq_ignore_ascii_case(key).then(|| &token[key.len()..])
        })
        .filter(|value| !value.is_empty())
}

fn hex4(value: &str) -> Option<String> {
    (value.len() == 4 && value.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| value.to_ascii_uppercase())
}

/// Parses `USB\VID_3142&PID_0068&MI_00\7&1d2e&0&0000` (optionally with a `{1}.` prefix).
pub fn parse_instance_id(id: &str) -> InstanceIdParts {
    let mut segments = strip_instance_prefix(id).trim().split('\\');
    let Some(bus) = segments.next().filter(|segment| !segment.is_empty()) else {
        return InstanceIdParts::default();
    };
    let hardware = segments.next();
    let instance = segments.next();
    let bus_upper = bus.to_ascii_uppercase();
    let connection = match bus_upper.as_str() {
        "USB" => Connection::Usb,
        "BTHENUM" | "BTHHFENUM" | "BTHLE" | "BTHLEDEVICE" => Connection::Bluetooth,
        _ => Connection::Other,
    };
    let is_usb = connection == Connection::Usb;
    let usb_hardware = hardware.filter(|_| is_usb);
    // A generated instance id always contains '&'; a device-reported serial never does.
    let serial = instance
        .filter(|value| is_usb && !value.is_empty() && !value.contains('&'))
        .map(str::to_owned);
    InstanceIdParts {
        connection: Some(connection),
        bus: Some(bus_upper),
        vendor_id: usb_hardware
            .and_then(|h| token_after(h, "VID_"))
            .and_then(hex4),
        product_id: usb_hardware
            .and_then(|h| token_after(h, "PID_"))
            .and_then(hex4),
        serial,
    }
}

/// Finds the USB `REV_xxxx` (bcdDevice) among hardware ids and formats it `major.minor`.
pub fn parse_firmware_revision<S: AsRef<str>>(hardware_ids: &[S]) -> Option<String> {
    hardware_ids.iter().find_map(|id| {
        let (_, segment) = id.as_ref().split_once('\\')?;
        let revision = token_after(segment, "REV_")?;
        if revision.len() != 4 || !revision.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        Some(format!("{}.{}", &revision[..2], &revision[2..]))
    })
}

/// Drops the placeholder manufacturers that generic Windows drivers report.
pub fn meaningful_manufacturer(value: &str) -> Option<String> {
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    let placeholder = value.is_empty()
        || value.starts_with('(')
        || ["microsoft", "generic", "unknown"]
            .iter()
            .any(|word| lower.starts_with(word));
    (!placeholder).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_usb_audio_interface_instance() {
        let parts = parse_instance_id(r"{1}.USB\VID_3142&PID_0068&MI_00\7&1D2E3F&0&0000");
        assert_eq!(parts.connection, Some(Connection::Usb));
        assert_eq!(parts.vendor_id.as_deref(), Some("3142"));
        assert_eq!(parts.product_id.as_deref(), Some("0068"));
        assert_eq!(parts.serial, None);
    }

    #[test]
    fn keeps_a_device_reported_serial() {
        let parts = parse_instance_id(r"USB\VID_3142&PID_0068\ABC123");
        assert_eq!(parts.serial.as_deref(), Some("ABC123"));
    }

    #[test]
    fn classifies_bluetooth_and_builtin() {
        let bluetooth = parse_instance_id(
            r"BTHENUM\{0000111e-0000-1000-8000-00805f9b34fb}_LOCALMFG&0000\7&1&0&BLUETOOTHDEVICE",
        );
        assert_eq!(bluetooth.connection, Some(Connection::Bluetooth));
        assert_eq!(bluetooth.vendor_id, None);
        let builtin = parse_instance_id(r"{1}.HDAUDIO\FUNC_01&VEN_10EC&DEV_0256\5&2&0&0001");
        assert_eq!(builtin.connection, Some(Connection::Other));
        assert_eq!(builtin.bus.as_deref(), Some("HDAUDIO"));
    }

    #[test]
    fn empty_or_garbled_ids_give_nothing() {
        assert_eq!(parse_instance_id(""), InstanceIdParts::default());
        assert_eq!(parse_instance_id(r"USB\VID_ZZZZ&PID_12").vendor_id, None);
    }

    #[test]
    fn formats_the_bcd_device_revision() {
        let ids = [
            r"USB\VID_3142&PID_0068&REV_0100&MI_00",
            r"USB\VID_3142&PID_0068",
        ];
        assert_eq!(parse_firmware_revision(&ids).as_deref(), Some("01.00"));
        assert_eq!(parse_firmware_revision(&[r"USB\VID_3142&PID_0068"]), None);
        assert_eq!(parse_firmware_revision(&[r"USB\VID_1&REV_01"]), None);
    }

    #[test]
    fn filters_placeholder_manufacturers() {
        assert_eq!(meaningful_manufacturer("(Standard system devices)"), None);
        assert_eq!(meaningful_manufacturer("Microsoft"), None);
        assert_eq!(
            meaningful_manufacturer(" FIFINE "),
            Some("FIFINE".to_owned())
        );
    }
}
