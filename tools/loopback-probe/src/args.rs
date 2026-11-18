//! Hand-written command-line parsing (no CLI framework on purpose).

use std::path::PathBuf;

use crate::error::{ProbeError, Result};
use crate::format::{DEFAULT_SAMPLE_RATE, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE, SampleFormat};

pub const DEFAULT_CAPTURE_SECONDS: u32 = 5;
/// Upper bound that keeps the preallocated capture buffer reasonable (~230 MB at 48 kHz stereo f32).
pub const MAX_CAPTURE_SECONDS: u32 = 600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Sessions(SessionsOptions),
    Capture(CaptureOptions),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionsOptions {
    /// List the sessions of every active render endpoint instead of only the default one.
    pub all_endpoints: bool,
}

/// How the process to capture is designated on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Pid(u32),
    /// Case-insensitive substring of the executable name, resolved through the session list.
    NameSubstring(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopbackMode {
    /// Capture only the target process and its children.
    Include,
    /// Capture everything except the target process and its children.
    Exclude,
}

impl LoopbackMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Include => "include",
            Self::Exclude => "exclude",
        }
    }
}

/// How the capture thread learns that data is available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveMode {
    /// `AUDCLNT_STREAMFLAGS_EVENTCALLBACK` + `SetEventHandle`.
    Event,
    /// Timer-based polling of `GetNextPacketSize`.
    Polling,
}

impl DriveMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Event => "event-driven",
            Self::Polling => "polling",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureOptions {
    pub target: Target,
    pub mode: LoopbackMode,
    pub seconds: u32,
    pub wav_path: Option<PathBuf>,
    pub sample_format: SampleFormat,
    pub sample_rate: u32,
    pub drive: DriveMode,
}

pub const USAGE: &str = "\
loopback-probe - per-process loopback capture feasibility probe (capture only, never renders)

USAGE:
    loopback-probe [sessions] [--all]
    loopback-probe capture (--pid <pid> | --name <exe substring>) --mode include|exclude
                           [--seconds <n>] [--wav <path>] [--format f32|i16]
                           [--rate <hz>] [--poll]
    loopback-probe --help

COMMANDS:
    sessions   (default) List processes with audio sessions on the default render endpoint:
               PID, executable, session state and current peak level.
               --all          Also list the sessions of every other active render endpoint.
    capture    Capture the audio of a process tree (include) or of everything except it (exclude).
               --pid <pid>    Target process id (see `sessions`).
               --name <text>  Alternative to --pid: case-insensitive substring of the executable
                              name, resolved through the session list; must match exactly one PID.
               --mode <m>     include | exclude (required).
               --seconds <n>  Capture duration, 1..=600 (default 5).
               --wav <path>   Write the captured audio (32-bit float WAV) after the capture ends.
               --format <f>   Capture format requested from Windows: f32 (default) or i16.
               --rate <hz>    Capture sample rate, 8000..=192000 (default 48000). Always stereo.
               --poll         Poll GetNextPacketSize on a timer instead of event-driven mode.
";

pub fn parse(arguments: &[String]) -> Result<Command> {
    let Some((first, rest)) = arguments.split_first() else {
        return Ok(Command::Sessions(SessionsOptions::default()));
    };
    if is_help_flag(first) {
        return Ok(Command::Help);
    }
    match first.as_str() {
        "sessions" => parse_sessions(rest),
        "capture" => parse_capture(rest),
        flag if flag.starts_with("--") => parse_sessions(arguments),
        other => Err(ProbeError::new(format!(
            "unknown command `{other}` (try --help)"
        ))),
    }
}

fn is_help_flag(argument: &str) -> bool {
    matches!(argument, "--help" | "-h" | "help")
}

fn parse_sessions(arguments: &[String]) -> Result<Command> {
    let mut options = SessionsOptions::default();
    for argument in arguments {
        match argument.as_str() {
            "--all" => options.all_endpoints = true,
            flag if is_help_flag(flag) => return Ok(Command::Help),
            other => {
                return Err(ProbeError::new(format!(
                    "unexpected argument `{other}` for `sessions`"
                )));
            }
        }
    }
    Ok(Command::Sessions(options))
}

#[derive(Default)]
struct CaptureBuilder {
    pid: Option<u32>,
    name: Option<String>,
    mode: Option<LoopbackMode>,
    seconds: Option<u32>,
    wav_path: Option<PathBuf>,
    sample_format: Option<SampleFormat>,
    sample_rate: Option<u32>,
    poll: bool,
}

fn parse_capture(arguments: &[String]) -> Result<Command> {
    let mut builder = CaptureBuilder::default();
    let mut remaining = arguments.iter();
    while let Some(flag) = remaining.next() {
        if is_help_flag(flag) {
            return Ok(Command::Help);
        }
        if flag == "--poll" {
            builder.poll = true;
            continue;
        }
        let value = remaining
            .next()
            .ok_or_else(|| ProbeError::new(format!("`{flag}` expects a value")))?;
        apply_capture_flag(&mut builder, flag, value)?;
    }
    builder.finish().map(Command::Capture)
}

fn apply_capture_flag(builder: &mut CaptureBuilder, flag: &str, value: &str) -> Result<()> {
    match flag {
        "--pid" => builder.pid = Some(parse_pid(value)?),
        "--name" => builder.name = Some(parse_name(value)?),
        "--mode" => builder.mode = Some(parse_mode(value)?),
        "--seconds" => builder.seconds = Some(parse_seconds(value)?),
        "--wav" => builder.wav_path = Some(PathBuf::from(value)),
        "--format" => builder.sample_format = Some(parse_format(value)?),
        "--rate" => builder.sample_rate = Some(parse_rate(value)?),
        other => {
            return Err(ProbeError::new(format!(
                "unexpected argument `{other}` for `capture`"
            )));
        }
    }
    Ok(())
}

impl CaptureBuilder {
    fn finish(self) -> Result<CaptureOptions> {
        let target = match (self.pid, self.name) {
            (Some(pid), None) => Target::Pid(pid),
            (None, Some(name)) => Target::NameSubstring(name),
            (Some(_), Some(_)) => {
                return Err(ProbeError::new("use either --pid or --name, not both"));
            }
            (None, None) => {
                return Err(ProbeError::new(
                    "capture needs --pid <pid> or --name <text>",
                ));
            }
        };
        let mode = self
            .mode
            .ok_or_else(|| ProbeError::new("capture needs --mode include|exclude"))?;
        Ok(CaptureOptions {
            target,
            mode,
            seconds: self.seconds.unwrap_or(DEFAULT_CAPTURE_SECONDS),
            wav_path: self.wav_path,
            sample_format: self.sample_format.unwrap_or(SampleFormat::Float32),
            sample_rate: self.sample_rate.unwrap_or(DEFAULT_SAMPLE_RATE),
            drive: if self.poll {
                DriveMode::Polling
            } else {
                DriveMode::Event
            },
        })
    }
}

fn parse_pid(value: &str) -> Result<u32> {
    let pid: u32 = value
        .parse()
        .map_err(|_| ProbeError::new(format!("invalid PID `{value}`")))?;
    if pid == 0 {
        return Err(ProbeError::new(
            "PID 0 (system sounds / idle) cannot be a loopback target",
        ));
    }
    Ok(pid)
}

fn parse_name(value: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ProbeError::new("--name needs a non-empty text"));
    }
    Ok(trimmed.to_owned())
}

fn parse_mode(value: &str) -> Result<LoopbackMode> {
    match value.to_ascii_lowercase().as_str() {
        "include" => Ok(LoopbackMode::Include),
        "exclude" => Ok(LoopbackMode::Exclude),
        _ => Err(ProbeError::new(format!(
            "invalid mode `{value}` (expected include or exclude)"
        ))),
    }
}

fn parse_seconds(value: &str) -> Result<u32> {
    let seconds: u32 = value
        .parse()
        .map_err(|_| ProbeError::new(format!("invalid duration `{value}`")))?;
    if !(1..=MAX_CAPTURE_SECONDS).contains(&seconds) {
        return Err(ProbeError::new(format!(
            "duration must be between 1 and {MAX_CAPTURE_SECONDS} seconds"
        )));
    }
    Ok(seconds)
}

fn parse_format(value: &str) -> Result<SampleFormat> {
    match value.to_ascii_lowercase().as_str() {
        "f32" | "float" => Ok(SampleFormat::Float32),
        "i16" | "pcm16" => Ok(SampleFormat::Pcm16),
        _ => Err(ProbeError::new(format!(
            "invalid format `{value}` (expected f32 or i16)"
        ))),
    }
}

fn parse_rate(value: &str) -> Result<u32> {
    let rate: u32 = value
        .parse()
        .map_err(|_| ProbeError::new(format!("invalid sample rate `{value}`")))?;
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&rate) {
        return Err(ProbeError::new(format!(
            "sample rate must be between {MIN_SAMPLE_RATE} and {MAX_SAMPLE_RATE} Hz"
        )));
    }
    Ok(rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(line: &str) -> Result<Command> {
        let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        parse(&words)
    }

    fn capture_options(line: &str) -> CaptureOptions {
        match parse_words(line).expect("valid command line") {
            Command::Capture(options) => options,
            other => panic!("expected capture, got {other:?}"),
        }
    }

    #[test]
    fn no_arguments_lists_default_endpoint_sessions() {
        assert_eq!(
            parse_words("").unwrap(),
            Command::Sessions(SessionsOptions::default())
        );
    }

    #[test]
    fn sessions_accepts_all_flag_with_or_without_command() {
        let expected = Command::Sessions(SessionsOptions {
            all_endpoints: true,
        });
        assert_eq!(parse_words("sessions --all").unwrap(), expected);
        assert_eq!(parse_words("--all").unwrap(), expected);
    }

    #[test]
    fn help_flags_are_recognised_everywhere() {
        assert_eq!(parse_words("--help").unwrap(), Command::Help);
        assert_eq!(parse_words("-h").unwrap(), Command::Help);
        assert_eq!(parse_words("capture --help").unwrap(), Command::Help);
    }

    #[test]
    fn capture_uses_defaults() {
        let options = capture_options("capture --pid 1234 --mode include");
        assert_eq!(options.target, Target::Pid(1234));
        assert_eq!(options.mode, LoopbackMode::Include);
        assert_eq!(options.seconds, DEFAULT_CAPTURE_SECONDS);
        assert_eq!(options.wav_path, None);
        assert_eq!(options.sample_format, SampleFormat::Float32);
        assert_eq!(options.sample_rate, DEFAULT_SAMPLE_RATE);
        assert_eq!(options.drive, DriveMode::Event);
    }

    #[test]
    fn capture_parses_every_option() {
        let options = capture_options(
            "capture --name Spotify --mode EXCLUDE --seconds 9 --wav out.wav --format i16 --rate 44100 --poll",
        );
        assert_eq!(options.target, Target::NameSubstring("Spotify".to_owned()));
        assert_eq!(options.mode, LoopbackMode::Exclude);
        assert_eq!(options.seconds, 9);
        assert_eq!(options.wav_path, Some(PathBuf::from("out.wav")));
        assert_eq!(options.sample_format, SampleFormat::Pcm16);
        assert_eq!(options.sample_rate, 44_100);
        assert_eq!(options.drive, DriveMode::Polling);
    }

    #[test]
    fn capture_rejects_missing_or_conflicting_targets() {
        assert!(parse_words("capture --mode include").is_err());
        assert!(parse_words("capture --pid 1 --name x --mode include").is_err());
    }

    #[test]
    fn capture_requires_mode() {
        assert!(parse_words("capture --pid 42").is_err());
        assert!(parse_words("capture --pid 42 --mode both").is_err());
    }

    #[test]
    fn capture_rejects_invalid_values() {
        assert!(parse_words("capture --pid abc --mode include").is_err());
        assert!(parse_words("capture --pid 0 --mode include").is_err());
        assert!(parse_words("capture --pid 1 --mode include --seconds 0").is_err());
        assert!(parse_words("capture --pid 1 --mode include --seconds 601").is_err());
        assert!(parse_words("capture --pid 1 --mode include --rate 100").is_err());
        assert!(parse_words("capture --pid 1 --mode include --format f64").is_err());
        assert!(parse_words("capture --pid 1 --mode include --seconds").is_err());
    }

    #[test]
    fn unknown_command_and_flags_are_errors() {
        assert!(parse_words("record").is_err());
        assert!(parse_words("sessions --bogus").is_err());
        assert!(parse_words("capture --pid 1 --mode include --bogus 3").is_err());
    }
}
