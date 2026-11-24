//! The local diagnostic report and the audio glitch watch.
//!
//! The report is plain text the user copies by hand; nothing is ever sent anywhere. It holds the
//! application version, the Windows build, the audio devices (names only, no endpoint ids), the
//! engine state and the recent errors, with the user's home folder masked out.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use fs_audio_engine::{DeviceFlow, EngineStatus};

use crate::recovery::RecoveryStatus;

/// Replaces the user's home folder in log lines (it usually contains the account name).
const HOME_PLACEHOLDER: &str = "%USERPROFILE%";
/// How often the glitch counters are sampled.
const GLITCH_SAMPLE_PERIOD: Duration = Duration::from_secs(5);
/// Glitches are reported at most this often, summed over the period.
const GLITCH_REPORT_PERIOD: Duration = Duration::from_secs(30);

/// One audio endpoint, as the report shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportDevice {
    pub name: String,
    pub flow: DeviceFlow,
    pub is_default: bool,
}

/// Everything the report shows.
#[derive(Debug, Clone, Default)]
pub struct ReportData {
    pub app_version: String,
    /// For example `Windows build 26100 (x86_64)`.
    pub os: String,
    pub generated_at: String,
    pub devices: Vec<ReportDevice>,
    /// The device names chosen in the settings (`None` = automatic).
    pub chosen_input: Option<String>,
    pub chosen_monitor: Option<String>,
    pub engine: Option<EngineStatus>,
    pub recovery: Option<RecoveryStatus>,
    pub recoveries: u32,
    /// Recent warnings and errors from the log, oldest first.
    pub recent_errors: Vec<String>,
}

/// Renders the report as plain text.
pub fn render_report(data: &ReportData) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Koda FX diagnostic report");
    let _ = writeln!(out, "Generated: {}", data.generated_at);
    let _ = writeln!(out, "Version:   {}", data.app_version);
    let _ = writeln!(out, "System:    {}", data.os);

    let _ = writeln!(out, "\n[Engine]");
    match &data.engine {
        Some(status) => write_engine(&mut out, status),
        None if data.recovery.is_some() => {
            let _ = writeln!(out, "state: rebuilding after a crash");
        }
        None => {
            let _ = writeln!(out, "state: stopped");
        }
    }
    if let Some(recovery) = &data.recovery {
        let _ = writeln!(
            out,
            "pending rebuild: attempt {} in {} ms ({})",
            recovery.attempt, recovery.retry_in_ms, recovery.reason
        );
    }
    let _ = writeln!(out, "engine rebuilds this run: {}", data.recoveries);

    let _ = writeln!(out, "\n[Devices]");
    let automatic = || "automatic".to_owned();
    let _ = writeln!(
        out,
        "chosen input:   {}",
        data.chosen_input.clone().unwrap_or_else(automatic)
    );
    let _ = writeln!(
        out,
        "chosen monitor: {}",
        data.chosen_monitor.clone().unwrap_or_else(automatic)
    );
    for device in &data.devices {
        let flow = match device.flow {
            DeviceFlow::Capture => "in ",
            DeviceFlow::Render => "out",
        };
        let default = if device.is_default { " (default)" } else { "" };
        let _ = writeln!(out, "{flow} {}{default}", device.name);
    }

    let _ = writeln!(out, "\n[Recent errors]");
    if data.recent_errors.is_empty() {
        let _ = writeln!(out, "none");
    }
    for line in &data.recent_errors {
        let _ = writeln!(out, "{line}");
    }
    out
}

fn write_engine(out: &mut String, status: &EngineStatus) {
    let _ = writeln!(out, "state: {:?}", status.state);
    if let Some(reason) = &status.reconnect_reason {
        let _ = writeln!(out, "reconnecting because: {reason}");
    }
    if let Some(failure) = &status.failure {
        let _ = writeln!(out, "failure: {failure:?}");
    }
    for stream in [&status.capture, &status.cable, &status.monitor]
        .into_iter()
        .flatten()
    {
        let _ = writeln!(
            out,
            "{}: {} | {:?} {} Hz {} ch {:?} | period {} frames",
            stream.role,
            stream.device_name,
            stream.mode,
            stream.sample_rate,
            stream.channels,
            stream.sample_format,
            stream.period_frames
        );
    }
    let _ = writeln!(out, "reconnections: {}", status.reconnections);
    let _ = writeln!(
        out,
        "cable underruns: {} | overrun frames: {}",
        status.cable_path.underruns, status.cable_path.overrun_frames
    );
    let _ = writeln!(
        out,
        "monitor underruns: {} | overrun frames: {}",
        status.monitor_path.underruns, status.monitor_path.overrun_frames
    );
    let _ = writeln!(
        out,
        "capture discontinuities: {}",
        status.capture_discontinuities
    );
}

/// Masks `home` (the user's profile folder) in `text`, ignoring case and slash direction.
pub fn redact_home(text: &str, home: Option<&str>) -> String {
    let Some(home) = home.map(|home| home.trim_end_matches(['\\', '/'])) else {
        return text.to_owned();
    };
    if home.is_empty() {
        return text.to_owned();
    }
    let normalize = |value: &str| value.to_lowercase().replace('/', "\\");
    let needle = normalize(home);
    let haystack = normalize(text);
    // Lower-casing can change byte lengths outside ASCII; only redact when it did not.
    if haystack.len() != text.len() || needle.len() != home.len() {
        return text.replace(home, HOME_PLACEHOLDER);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = 0;
    for (start, _) in haystack.match_indices(&needle) {
        if start < rest {
            continue;
        }
        out.push_str(&text[rest..start]);
        out.push_str(HOME_PLACEHOLDER);
        rest = start + needle.len();
    }
    out.push_str(&text[rest..]);
    out
}

/// Turns the real-time glitch counters (read from atomics by a control thread) into occasional
/// log lines: the audio thread itself never logs.
#[derive(Debug, Clone, Default)]
pub struct GlitchWatch {
    last_sample: Option<Instant>,
    last_report: Option<Instant>,
    /// The counter total at the last report.
    reported_total: Option<u64>,
}

impl GlitchWatch {
    /// Whether the counters should be read now.
    pub fn should_sample(&mut self, now: Instant) -> bool {
        let due = self
            .last_sample
            .is_none_or(|last| now.saturating_duration_since(last) >= GLITCH_SAMPLE_PERIOD);
        if due {
            self.last_sample = Some(now);
        }
        due
    }

    /// Feeds the current total; returns the glitches to report since the last report, at most
    /// once per [`GLITCH_REPORT_PERIOD`].
    pub fn observe(&mut self, total: u64, now: Instant) -> Option<u64> {
        let Some(reported) = self.reported_total else {
            self.reported_total = Some(total);
            self.last_report = Some(now);
            return None;
        };
        if total < reported {
            // A new engine started its counters from zero.
            self.reported_total = Some(total);
            return None;
        }
        let quiet = self
            .last_report
            .is_some_and(|last| now.saturating_duration_since(last) < GLITCH_REPORT_PERIOD);
        if total == reported || quiet {
            return None;
        }
        self.reported_total = Some(total);
        self.last_report = Some(now);
        Some(total - reported)
    }

    /// Forgets the counters (the engine stopped).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The glitch total the watch follows: output underruns plus capture discontinuities.
pub fn glitch_total(status: &EngineStatus) -> u64 {
    status
        .cable_path
        .underruns
        .saturating_add(status.monitor_path.underruns)
        .saturating_add(status.capture_discontinuities)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_redacted_whatever_the_case_and_slashes() {
        let home = Some(r"C:\Users\Alice");
        assert_eq!(
            redact_home(r"cannot read C:\users\alice\Music\a.wav", home),
            r"cannot read %USERPROFILE%\Music\a.wav"
        );
        assert_eq!(
            redact_home("C:/Users/Alice/x and C:\\Users\\Alice\\y", home),
            r"%USERPROFILE%/x and %USERPROFILE%\y"
        );
        assert_eq!(redact_home("no path here", home), "no path here");
        assert_eq!(redact_home(r"C:\Users\Alice\x", None), r"C:\Users\Alice\x");
        assert_eq!(redact_home("x", Some("")), "x");
    }

    #[test]
    fn report_lists_devices_and_errors_without_ids() {
        let data = ReportData {
            app_version: "1.2.3".into(),
            os: "Windows build 26100 (x86_64)".into(),
            generated_at: "2026-11-24T10:00:00Z".into(),
            devices: vec![
                ReportDevice {
                    name: "Microphone (K688)".into(),
                    flow: DeviceFlow::Capture,
                    is_default: true,
                },
                ReportDevice {
                    name: "Headphones".into(),
                    flow: DeviceFlow::Render,
                    is_default: false,
                },
            ],
            chosen_input: Some("Microphone (K688)".into()),
            recovery: Some(RecoveryStatus {
                attempt: 2,
                reason: "the audio processor was lost".into(),
                retry_in_ms: 1500,
            }),
            recoveries: 1,
            recent_errors: vec!["WARN cannot open".into()],
            ..ReportData::default()
        };
        let text = render_report(&data);
        assert!(text.contains("Version:   1.2.3"));
        assert!(text.contains("in  Microphone (K688) (default)"));
        assert!(text.contains("out Headphones\n"));
        assert!(text.contains("chosen monitor: automatic"));
        assert!(text.contains("state: rebuilding after a crash"));
        assert!(text.contains("pending rebuild: attempt 2 in 1500 ms"));
        assert!(text.contains("engine rebuilds this run: 1"));
        assert!(text.ends_with("[Recent errors]\nWARN cannot open\n"));
    }

    #[test]
    fn glitches_are_sampled_and_reported_sparingly() {
        let start = Instant::now();
        let mut watch = GlitchWatch::default();
        assert!(watch.should_sample(start));
        assert!(!watch.should_sample(start + Duration::from_secs(1)));
        assert!(watch.should_sample(start + GLITCH_SAMPLE_PERIOD));

        assert_eq!(
            watch.observe(4, start),
            None,
            "the first reading is the baseline"
        );
        assert_eq!(watch.observe(9, start + Duration::from_secs(5)), None);
        assert_eq!(watch.observe(9, start + GLITCH_REPORT_PERIOD), Some(5));
        assert_eq!(watch.observe(9, start + GLITCH_REPORT_PERIOD * 3), None);
        assert_eq!(watch.observe(12, start + GLITCH_REPORT_PERIOD * 3), Some(3));
        assert_eq!(watch.observe(1, start + GLITCH_REPORT_PERIOD * 5), None);
        assert_eq!(watch.observe(2, start + GLITCH_REPORT_PERIOD * 5), Some(1));
    }
}
