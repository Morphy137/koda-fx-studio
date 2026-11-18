//! Strictly read-only HID inspector for the Fifine K688.
//!
//! This tool never writes to the device: no `write`, no output reports, no
//! `send_feature_report`. The only optional device query is
//! `get_feature_report`, gated behind `--read-feature <report_id>`.

use std::collections::HashMap;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use hidapi::{DeviceInfo, HidApi, HidDevice};

const DEFAULT_VID: u16 = 0x3142;
const DEFAULT_PID: u16 = 0x0068;
const HEX_BYTES_PER_LINE: usize = 16;
const MAX_REPORT_DESCRIPTOR_SIZE: usize = 4096;
const INPUT_BUFFER_SIZE: usize = 1024;
const FEATURE_BUFFER_SIZE: usize = 1024;
const POLL_TIMEOUT_MS: i32 = 20;
const HEX_RADIX: u32 = 16;
const USAGE_ERROR_EXIT_CODE: u8 = 2;

const USAGE: &str = "\
fs-hid-monitor - READ-ONLY HID inspector for the Fifine K688

READ-ONLY GUARANTEE: this tool never sends anything to the device (no output
reports, no feature-report writes, no writes of any kind). Devices are opened
non-exclusively.

USAGE:
    fs-hid-monitor [list] [OPTIONS]
    fs-hid-monitor monitor [OPTIONS]

COMMANDS:
    list                 List HID interfaces with their report descriptors (default)
    monitor              Print incoming input reports

OPTIONS:
    --vid <hex>          Vendor ID  (default 3142)
    --pid <hex>          Product ID (default 0068)
    --interface <n>      Only this interface number
    --duration <secs>    monitor: stop after this many seconds
    --changes-only       monitor: skip reports identical to the previous one
    --read-feature <id>  list: EXPERT. Reads (get_feature_report) feature report
                         <id> from each interface. Reading only; prints a warning.
    -h, --help           Show this help
";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    List,
    Monitor,
    Help,
}

#[derive(Debug, PartialEq, Eq)]
struct Options {
    command: Command,
    vid: u16,
    pid: u16,
    interface: Option<i32>,
    duration: Option<Duration>,
    changes_only: bool,
    read_feature: Option<u8>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            command: Command::List,
            vid: DEFAULT_VID,
            pid: DEFAULT_PID,
            interface: None,
            duration: None,
            changes_only: false,
            read_feature: None,
        }
    }
}

fn parse_hex_u16(text: &str) -> Result<u16, String> {
    let digits = text.trim_start_matches("0x").trim_start_matches("0X");
    u16::from_str_radix(digits, HEX_RADIX).map_err(|_| format!("invalid hex value: {text}"))
}

fn parse_number<T: std::str::FromStr>(text: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("invalid number: {text}"))
}

fn next_value<'a>(
    flag: &str,
    args: &mut impl Iterator<Item = &'a String>,
) -> Result<&'a String, String> {
    args.next()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "list" => options.command = Command::List,
            "monitor" => options.command = Command::Monitor,
            "-h" | "--help" => options.command = Command::Help,
            "--changes-only" => options.changes_only = true,
            "--vid" => options.vid = parse_hex_u16(next_value(arg, &mut iter)?)?,
            "--pid" => options.pid = parse_hex_u16(next_value(arg, &mut iter)?)?,
            "--interface" => options.interface = Some(parse_number(next_value(arg, &mut iter)?)?),
            "--duration" => {
                let seconds: u64 = parse_number(next_value(arg, &mut iter)?)?;
                options.duration = Some(Duration::from_secs(seconds));
            }
            "--read-feature" => {
                options.read_feature = Some(parse_number(next_value(arg, &mut iter)?)?);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(options)
}

/// Formats bytes as space-separated lowercase hex on a single line.
fn format_hex_line(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Formats bytes as hex, `HEX_BYTES_PER_LINE` bytes per line.
fn format_hex_block(bytes: &[u8]) -> String {
    bytes
        .chunks(HEX_BYTES_PER_LINE)
        .map(format_hex_line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Remembers the last report per interface to implement `--changes-only`.
#[derive(Default)]
struct ChangeFilter {
    last_by_interface: HashMap<i32, Vec<u8>>,
}

impl ChangeFilter {
    /// Returns true when the report differs from the previous one of the interface.
    fn is_new(&mut self, interface: i32, report: &[u8]) -> bool {
        if self.last_by_interface.get(&interface).map(Vec::as_slice) == Some(report) {
            return false;
        }
        self.last_by_interface.insert(interface, report.to_vec());
        true
    }
}

fn matching_interfaces(api: &HidApi, options: &Options) -> Vec<DeviceInfo> {
    api.device_list()
        .filter(|info| info.vendor_id() == options.vid && info.product_id() == options.pid)
        .filter(|info| {
            options
                .interface
                .is_none_or(|n| info.interface_number() == n)
        })
        .cloned()
        .collect()
}

fn open_interface(api: &HidApi, info: &DeviceInfo) -> Option<HidDevice> {
    match info.open_device(api) {
        Ok(device) => Some(device),
        Err(error) => {
            eprintln!(
                "Cannot open interface {} (usage page 0x{:04X}, usage 0x{:04X}): {error}. Skipping.",
                info.interface_number(),
                info.usage_page(),
                info.usage()
            );
            None
        }
    }
}

fn print_descriptor(device: &HidDevice) {
    let mut buffer = [0u8; MAX_REPORT_DESCRIPTOR_SIZE];
    match device.get_report_descriptor(&mut buffer) {
        Ok(length) => {
            println!("Report descriptor ({length} bytes):");
            println!("{}", format_hex_block(&buffer[..length]));
        }
        Err(error) => println!("Report descriptor unavailable: {error}"),
    }
}

fn print_feature_report(device: &HidDevice, report_id: u8) {
    let mut buffer = [0u8; FEATURE_BUFFER_SIZE];
    buffer[0] = report_id;
    match device.get_feature_report(&mut buffer) {
        Ok(length) => println!(
            "Feature report {report_id} ({length} bytes):\n{}",
            format_hex_block(&buffer[..length])
        ),
        Err(error) => println!("Feature report {report_id} could not be read: {error}"),
    }
}

fn print_interface_info(info: &DeviceInfo) {
    println!("Path:          {}", info.path().to_string_lossy());
    println!("Interface:     {}", info.interface_number());
    println!("Usage page:    0x{:04X}", info.usage_page());
    println!("Usage:         0x{:04X}", info.usage());
    println!(
        "Manufacturer:  {}",
        info.manufacturer_string().unwrap_or("-")
    );
    println!("Product:       {}", info.product_string().unwrap_or("-"));
    println!("Serial:        {}", info.serial_number().unwrap_or("-"));
}

fn report_no_device(options: &Options) -> ExitCode {
    eprintln!(
        "No HID interfaces found for VID {:04X} PID {:04X}.",
        options.vid, options.pid
    );
    ExitCode::FAILURE
}

fn run_list(api: &HidApi, options: &Options) -> ExitCode {
    let interfaces = matching_interfaces(api, options);
    if interfaces.is_empty() {
        return report_no_device(options);
    }
    if let Some(report_id) = options.read_feature {
        eprintln!(
            "WARNING: --read-feature issues get_feature_report (a read) for report id {report_id} \
             on each interface. Nothing is written, but the device may still react to it."
        );
    }
    println!("Found {} HID interface(s).\n", interfaces.len());
    for info in &interfaces {
        print_interface_info(info);
        match open_interface(api, info) {
            Some(device) => {
                print_descriptor(&device);
                if let Some(report_id) = options.read_feature {
                    print_feature_report(&device, report_id);
                }
            }
            None => println!("(interface could not be opened)"),
        }
        println!();
    }
    ExitCode::SUCCESS
}

struct MonitoredInterface {
    device: HidDevice,
    interface: i32,
    usage_page: u16,
}

fn open_monitored(api: &HidApi, interfaces: &[DeviceInfo]) -> Vec<MonitoredInterface> {
    interfaces
        .iter()
        .filter_map(|info| {
            open_interface(api, info).map(|device| MonitoredInterface {
                device,
                interface: info.interface_number(),
                usage_page: info.usage_page(),
            })
        })
        .collect()
}

fn has_expired(start: Instant, duration: Option<Duration>) -> bool {
    duration.is_some_and(|limit| start.elapsed() >= limit)
}

fn run_monitor(api: &HidApi, options: &Options) -> ExitCode {
    let interfaces = matching_interfaces(api, options);
    if interfaces.is_empty() {
        return report_no_device(options);
    }
    let monitored = open_monitored(api, &interfaces);
    if monitored.is_empty() {
        eprintln!("None of the interfaces could be opened.");
        return ExitCode::FAILURE;
    }
    let opened: Vec<String> = monitored.iter().map(|m| m.interface.to_string()).collect();
    eprintln!(
        "Monitoring interface(s): {}. Press Ctrl+C to stop.",
        opened.join(", ")
    );
    println!("elapsed_ms interface usage_page length payload");

    let start = Instant::now();
    let mut filter = ChangeFilter::default();
    let mut buffer = [0u8; INPUT_BUFFER_SIZE];
    while !has_expired(start, options.duration) {
        for entry in &monitored {
            let length = match entry.device.read_timeout(&mut buffer, POLL_TIMEOUT_MS) {
                Ok(0) => continue,
                Ok(length) => length,
                Err(error) => {
                    eprintln!("Read error on interface {}: {error}", entry.interface);
                    continue;
                }
            };
            let report = &buffer[..length];
            if options.changes_only && !filter.is_new(entry.interface, report) {
                continue;
            }
            println!(
                "{} {} 0x{:04X} {} {}",
                start.elapsed().as_millis(),
                entry.interface,
                entry.usage_page,
                length,
                format_hex_line(report)
            );
        }
    }
    eprintln!("Done after {:.1} s.", start.elapsed().as_secs_f32());
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse_args(&args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::from(USAGE_ERROR_EXIT_CODE);
        }
    };
    if options.command == Command::Help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let api = match HidApi::new() {
        Ok(api) => api,
        Err(error) => {
            eprintln!("Cannot initialise HID API: {error}");
            return ExitCode::FAILURE;
        }
    };
    match options.command {
        Command::Monitor => run_monitor(&api, &options),
        _ => run_list(&api, &options),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn defaults_to_list_with_k688_ids() {
        let options = parse_args(&[]).unwrap();
        assert_eq!(options.command, Command::List);
        assert_eq!((options.vid, options.pid), (DEFAULT_VID, DEFAULT_PID));
    }

    #[test]
    fn parses_monitor_options() {
        let options = parse_args(&args(&[
            "monitor",
            "--interface",
            "3",
            "--duration",
            "5",
            "--changes-only",
        ]))
        .unwrap();
        assert_eq!(options.command, Command::Monitor);
        assert_eq!(options.interface, Some(3));
        assert_eq!(options.duration, Some(Duration::from_secs(5)));
        assert!(options.changes_only);
    }

    #[test]
    fn parses_hex_ids_with_and_without_prefix() {
        let options = parse_args(&args(&["--vid", "0x1234", "--pid", "abcd"])).unwrap();
        assert_eq!((options.vid, options.pid), (0x1234, 0xabcd));
    }

    #[test]
    fn feature_read_is_opt_in() {
        assert_eq!(parse_args(&[]).unwrap().read_feature, None);
        let options = parse_args(&args(&["--read-feature", "7"])).unwrap();
        assert_eq!(options.read_feature, Some(7));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_args(&args(&["--bogus"])).is_err());
        assert!(parse_args(&args(&["--vid"])).is_err());
        assert!(parse_args(&args(&["--vid", "zzzz"])).is_err());
        assert!(parse_args(&args(&["--duration", "x"])).is_err());
    }

    #[test]
    fn help_flag_sets_help_command() {
        assert_eq!(
            parse_args(&args(&["--help"])).unwrap().command,
            Command::Help
        );
    }

    #[test]
    fn formats_hex_line() {
        assert_eq!(format_hex_line(&[0x05, 0x0c, 0xff]), "05 0c ff");
        assert_eq!(format_hex_line(&[]), "");
    }

    #[test]
    fn formats_hex_block_in_sixteen_byte_lines() {
        let bytes: Vec<u8> = (0..20).collect();
        let block = format_hex_block(&bytes);
        let lines: Vec<&str> = block.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].split(' ').count(), HEX_BYTES_PER_LINE);
        assert_eq!(lines[1], "10 11 12 13");
    }

    #[test]
    fn change_filter_skips_repeats_per_interface() {
        let mut filter = ChangeFilter::default();
        assert!(filter.is_new(3, &[1, 2]));
        assert!(!filter.is_new(3, &[1, 2]));
        assert!(filter.is_new(4, &[1, 2]));
        assert!(filter.is_new(3, &[1, 3]));
        assert!(filter.is_new(3, &[1, 2]));
    }
}
