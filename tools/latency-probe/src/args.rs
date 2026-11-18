//! Hand-written command-line parsing.

use std::fmt;

use crate::queue_policy::DEFAULT_RENDER_PERIODS;

pub const DEFAULT_RUN_SECONDS: u32 = 10;
pub const DEFAULT_MUTE_WATCH_SECONDS: u32 = 30;
pub const DEFAULT_CABLE_LOOP_SECONDS: u32 = 10;
pub const MAX_RUN_SECONDS: u32 = 3_600;

const COMMAND_DEVICES: &str = "devices";
const COMMAND_RUN: &str = "run";
const COMMAND_MUTE_WATCH: &str = "mute-watch";
const COMMAND_CABLE_LOOP: &str = "cable-loop";
const COMMAND_EXCLUSIVE_FORMATS: &str = "exclusive-formats";
const OPTION_CAPTURE: &str = "--capture";
const OPTION_RENDER: &str = "--render";
const OPTION_SECONDS: &str = "--seconds";
const OPTION_LOW_LATENCY: &str = "--low-latency";
const OPTION_RENDER_PERIODS: &str = "--render-periods";
const OPTION_ALLOW_ANY_RENDER: &str = "--allow-any-render";
const OPTION_EXCLUSIVE_RENDER: &str = "--exclusive-render";

const RUN_OPTIONS: &[&str] = &[
    OPTION_CAPTURE,
    OPTION_RENDER,
    OPTION_SECONDS,
    OPTION_LOW_LATENCY,
    OPTION_RENDER_PERIODS,
    OPTION_EXCLUSIVE_RENDER,
];
const MUTE_WATCH_OPTIONS: &[&str] = &[OPTION_CAPTURE, OPTION_SECONDS];
const CABLE_LOOP_OPTIONS: &[&str] = &[
    OPTION_RENDER,
    OPTION_CAPTURE,
    OPTION_SECONDS,
    OPTION_LOW_LATENCY,
    OPTION_ALLOW_ANY_RENDER,
    OPTION_EXCLUSIVE_RENDER,
];
const EXCLUSIVE_FORMATS_OPTIONS: &[&str] = &[OPTION_RENDER];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Devices,
    Run(RunOptions),
    MuteWatch(MuteWatchOptions),
    CableLoop(CableLoopOptions),
    ExclusiveFormats(ExclusiveFormatsOptions),
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOptions {
    pub capture: String,
    pub render: String,
    pub seconds: u32,
    pub low_latency: bool,
    /// Device periods of audio the render loop keeps queued (at least 1).
    pub render_periods: u32,
    /// Opens the render stream in exclusive mode (virtual cables only).
    pub exclusive_render: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MuteWatchOptions {
    pub capture: String,
    pub seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CableLoopOptions {
    pub render: String,
    pub capture: String,
    pub seconds: u32,
    pub low_latency: bool,
    /// Skips the safety check that the render device is a virtual cable.
    pub allow_any_render: bool,
    /// Opens the render stream in exclusive mode (virtual cables only, never overridable).
    pub exclusive_render: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExclusiveFormatsOptions {
    pub render: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgsError {
    UnknownCommand(String),
    UnknownOption(String),
    UnexpectedArgument(String),
    MissingValue(&'static str),
    MissingRequired(&'static str),
    InvalidSeconds(String),
    InvalidRenderPeriods(String),
}

impl fmt::Display for ArgsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArgsError::UnknownCommand(name) => write!(formatter, "unknown command \"{name}\""),
            ArgsError::UnknownOption(name) => write!(formatter, "unknown option \"{name}\""),
            ArgsError::UnexpectedArgument(name) => {
                write!(formatter, "unexpected argument \"{name}\"")
            }
            ArgsError::MissingValue(option) => write!(formatter, "option {option} needs a value"),
            ArgsError::MissingRequired(option) => {
                write!(formatter, "option {option} is required for this command")
            }
            ArgsError::InvalidSeconds(value) => write!(
                formatter,
                "invalid --seconds value \"{value}\" (expected an integer from 1 to {MAX_RUN_SECONDS})"
            ),
            ArgsError::InvalidRenderPeriods(value) => write!(
                formatter,
                "invalid --render-periods value \"{value}\" (expected an integer of at least 1)"
            ),
        }
    }
}

pub fn usage() -> String {
    format!(
        "fs-latency-probe: measures what WASAPI shared mode delivers on this machine.\n\
         \n\
         USAGE:\n\
         \x20 fs-latency-probe [devices]\n\
         \x20 fs-latency-probe run --capture <name> --render <name> [--seconds <n>] [--low-latency] [--render-periods <n>] [--exclusive-render]\n\
         \x20 fs-latency-probe mute-watch --capture <name> [--seconds <n>]\n\
         \x20 fs-latency-probe cable-loop --render <name> --capture <name> [--seconds <n>] [--low-latency] [--allow-any-render] [--exclusive-render]\n\
         \x20 fs-latency-probe exclusive-formats --render <name>\n\
         \x20 fs-latency-probe help\n\
         \n\
         COMMANDS:\n\
         \x20 devices      List active endpoints with mix format, device period and engine periods (default).\n\
         \x20 run          Capture from a microphone and play to a render device in shared mode.\n\
         \x20 mute-watch   Watch how the microphone's touch-mute shows up (endpoint mute/volume and digital silence).\n\
         \x20 cable-loop   Measure the internal delay of a virtual cable with clicks (render -> capture).\n\
         \x20 exclusive-formats  List the sample formats a virtual cable render device accepts in exclusive mode (silent, opens no stream).\n\
         \n\
         OPTIONS:\n\
         \x20 --capture <name>       Case-insensitive substring of the capture device name.\n\
         \x20 --render <name>        Case-insensitive substring of the render device name.\n\
         \x20 --seconds <n>          Duration in seconds, 1 to {MAX_RUN_SECONDS} (defaults: run {DEFAULT_RUN_SECONDS}, mute-watch {DEFAULT_MUTE_WATCH_SECONDS}, cable-loop {DEFAULT_CABLE_LOOP_SECONDS}).\n\
         \x20 --low-latency          Use IAudioClient3 with the minimum engine period (run, cable-loop).\n\
         \x20 --render-periods <n>   Device periods of audio kept queued in the render buffer, at least 1 (run, default {DEFAULT_RENDER_PERIODS}).\n\
         \x20 --allow-any-render     cable-loop only: allow a render device whose name does not contain \"CABLE\".\n\
         \x20 --exclusive-render     Open the render stream in WASAPI exclusive mode (run, cable-loop). Refused unless the render device name contains \"CABLE\"; no override. Capture always stays shared.\n\
         \n\
         WARNING: \"run\" plays the microphone on the chosen output. Use headphones or a\n\
         virtual cable, never speakers, to avoid feedback. \"cable-loop\" plays clicks and refuses\n\
         render devices that are not a virtual cable unless --allow-any-render is given.\n\
         \"mute-watch\" and \"devices\" are read-only and silent."
    )
}

/// Parses the arguments that follow the program name.
pub fn parse_args<I>(args: I) -> Result<Command, ArgsError>
where
    I: IntoIterator<Item = String>,
{
    let mut args = args.into_iter();
    let Some(command) = args.next() else {
        return Ok(Command::Devices);
    };

    match command.as_str() {
        COMMAND_DEVICES => reject_extra_arguments(args).map(|()| Command::Devices),
        COMMAND_RUN => parse_run_options(args).map(Command::Run),
        COMMAND_MUTE_WATCH => parse_mute_watch_options(args).map(Command::MuteWatch),
        COMMAND_CABLE_LOOP => parse_cable_loop_options(args).map(Command::CableLoop),
        COMMAND_EXCLUSIVE_FORMATS => {
            parse_exclusive_formats_options(args).map(Command::ExclusiveFormats)
        }
        "help" | "--help" | "-h" => Ok(Command::Help),
        _ => Err(ArgsError::UnknownCommand(command)),
    }
}

fn reject_extra_arguments(mut args: impl Iterator<Item = String>) -> Result<(), ArgsError> {
    match args.next() {
        Some(extra) => Err(ArgsError::UnexpectedArgument(extra)),
        None => Ok(()),
    }
}

/// Every option any command accepts, before the per-command defaults are applied.
#[derive(Debug, Default)]
struct RawOptions {
    capture: Option<String>,
    render: Option<String>,
    seconds: Option<u32>,
    low_latency: bool,
    allow_any_render: bool,
    exclusive_render: bool,
    render_periods: Option<u32>,
}

fn parse_run_options(args: impl Iterator<Item = String>) -> Result<RunOptions, ArgsError> {
    let raw = scan_options(args, RUN_OPTIONS)?;
    Ok(RunOptions {
        capture: require(raw.capture, OPTION_CAPTURE)?,
        render: require(raw.render, OPTION_RENDER)?,
        seconds: raw.seconds.unwrap_or(DEFAULT_RUN_SECONDS),
        low_latency: raw.low_latency,
        render_periods: raw.render_periods.unwrap_or(DEFAULT_RENDER_PERIODS),
        exclusive_render: raw.exclusive_render,
    })
}

fn parse_mute_watch_options(
    args: impl Iterator<Item = String>,
) -> Result<MuteWatchOptions, ArgsError> {
    let raw = scan_options(args, MUTE_WATCH_OPTIONS)?;
    Ok(MuteWatchOptions {
        capture: require(raw.capture, OPTION_CAPTURE)?,
        seconds: raw.seconds.unwrap_or(DEFAULT_MUTE_WATCH_SECONDS),
    })
}

fn parse_cable_loop_options(
    args: impl Iterator<Item = String>,
) -> Result<CableLoopOptions, ArgsError> {
    let raw = scan_options(args, CABLE_LOOP_OPTIONS)?;
    Ok(CableLoopOptions {
        render: require(raw.render, OPTION_RENDER)?,
        capture: require(raw.capture, OPTION_CAPTURE)?,
        seconds: raw.seconds.unwrap_or(DEFAULT_CABLE_LOOP_SECONDS),
        low_latency: raw.low_latency,
        allow_any_render: raw.allow_any_render,
        exclusive_render: raw.exclusive_render,
    })
}

fn parse_exclusive_formats_options(
    args: impl Iterator<Item = String>,
) -> Result<ExclusiveFormatsOptions, ArgsError> {
    let raw = scan_options(args, EXCLUSIVE_FORMATS_OPTIONS)?;
    Ok(ExclusiveFormatsOptions {
        render: require(raw.render, OPTION_RENDER)?,
    })
}

fn require<T>(value: Option<T>, option: &'static str) -> Result<T, ArgsError> {
    value.ok_or(ArgsError::MissingRequired(option))
}

/// Reads `--name value` / `--name=value` / flag options, accepting only those in `allowed`.
fn scan_options(
    mut args: impl Iterator<Item = String>,
    allowed: &[&str],
) -> Result<RawOptions, ArgsError> {
    let mut raw = RawOptions::default();

    while let Some(argument) = args.next() {
        let (name, inline_value) = split_inline_value(&argument);
        if !allowed.contains(&name) {
            return Err(unrecognised(argument));
        }
        match name {
            OPTION_CAPTURE => {
                raw.capture = Some(take_value(OPTION_CAPTURE, inline_value, &mut args)?)
            }
            OPTION_RENDER => raw.render = Some(take_value(OPTION_RENDER, inline_value, &mut args)?),
            OPTION_SECONDS => {
                let value = take_value(OPTION_SECONDS, inline_value, &mut args)?;
                raw.seconds = Some(parse_seconds(&value)?);
            }
            OPTION_RENDER_PERIODS => {
                let value = take_value(OPTION_RENDER_PERIODS, inline_value, &mut args)?;
                raw.render_periods = Some(parse_render_periods(&value)?);
            }
            OPTION_LOW_LATENCY if inline_value.is_none() => raw.low_latency = true,
            OPTION_ALLOW_ANY_RENDER if inline_value.is_none() => raw.allow_any_render = true,
            OPTION_EXCLUSIVE_RENDER if inline_value.is_none() => raw.exclusive_render = true,
            _ => return Err(unrecognised(argument)),
        }
    }
    Ok(raw)
}

fn unrecognised(argument: String) -> ArgsError {
    if argument.starts_with("--") {
        ArgsError::UnknownOption(argument)
    } else {
        ArgsError::UnexpectedArgument(argument)
    }
}

/// Splits `--name=value` into (`--name`, Some(`value`)); other arguments are returned untouched.
fn split_inline_value(argument: &str) -> (&str, Option<&str>) {
    match argument.split_once('=') {
        Some((name, value)) if name.starts_with("--") => (name, Some(value)),
        _ => (argument, None),
    }
}

fn take_value(
    option: &'static str,
    inline_value: Option<&str>,
    args: &mut impl Iterator<Item = String>,
) -> Result<String, ArgsError> {
    let value = match inline_value {
        Some(value) => Some(value.to_owned()),
        None => args.next(),
    };
    match value {
        Some(value) if !value.is_empty() => Ok(value),
        _ => Err(ArgsError::MissingValue(option)),
    }
}

fn parse_seconds(value: &str) -> Result<u32, ArgsError> {
    match value.parse::<u32>() {
        Ok(seconds) if (1..=MAX_RUN_SECONDS).contains(&seconds) => Ok(seconds),
        _ => Err(ArgsError::InvalidSeconds(value.to_owned())),
    }
}

fn parse_render_periods(value: &str) -> Result<u32, ArgsError> {
    match value.parse::<u32>() {
        Ok(periods) if periods >= 1 => Ok(periods),
        _ => Err(ArgsError::InvalidRenderPeriods(value.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, ArgsError> {
        parse_args(args.iter().map(|argument| (*argument).to_owned()))
    }

    fn run_options(capture: &str, render: &str) -> RunOptions {
        RunOptions {
            capture: capture.to_owned(),
            render: render.to_owned(),
            seconds: DEFAULT_RUN_SECONDS,
            low_latency: false,
            render_periods: DEFAULT_RENDER_PERIODS,
            exclusive_render: false,
        }
    }

    #[test]
    fn no_arguments_lists_devices() {
        assert_eq!(parse(&[]), Ok(Command::Devices));
        assert_eq!(parse(&["devices"]), Ok(Command::Devices));
    }

    #[test]
    fn devices_rejects_extra_arguments() {
        assert_eq!(
            parse(&["devices", "now"]),
            Err(ArgsError::UnexpectedArgument("now".to_owned()))
        );
    }

    #[test]
    fn help_variants_are_recognised() {
        for variant in ["help", "--help", "-h"] {
            assert_eq!(parse(&[variant]), Ok(Command::Help));
        }
    }

    #[test]
    fn unknown_command_is_rejected() {
        assert_eq!(
            parse(&["fly"]),
            Err(ArgsError::UnknownCommand("fly".to_owned()))
        );
    }

    #[test]
    fn run_parses_all_options() {
        let command = parse(&[
            "run",
            "--capture",
            "fifine",
            "--render",
            "cable",
            "--seconds",
            "30",
            "--low-latency",
            "--render-periods",
            "3",
        ]);
        assert_eq!(
            command,
            Ok(Command::Run(RunOptions {
                seconds: 30,
                low_latency: true,
                render_periods: 3,
                ..run_options("fifine", "cable")
            }))
        );
    }

    #[test]
    fn run_applies_defaults() {
        let command = parse(&["run", "--capture", "a", "--render", "b"]);
        assert_eq!(command, Ok(Command::Run(run_options("a", "b"))));
    }

    #[test]
    fn run_accepts_inline_values() {
        let command = parse(&[
            "run",
            "--capture=a b",
            "--render=c",
            "--seconds=5",
            "--render-periods=2",
        ]);
        assert_eq!(
            command,
            Ok(Command::Run(RunOptions {
                seconds: 5,
                render_periods: 2,
                ..run_options("a b", "c")
            }))
        );
    }

    #[test]
    fn run_requires_both_devices() {
        assert_eq!(
            parse(&["run", "--render", "b"]),
            Err(ArgsError::MissingRequired("--capture"))
        );
        assert_eq!(
            parse(&["run", "--capture", "a"]),
            Err(ArgsError::MissingRequired("--render"))
        );
    }

    #[test]
    fn run_rejects_missing_values() {
        assert_eq!(
            parse(&["run", "--capture"]),
            Err(ArgsError::MissingValue("--capture"))
        );
        assert_eq!(
            parse(&["run", "--capture="]),
            Err(ArgsError::MissingValue("--capture"))
        );
    }

    #[test]
    fn run_rejects_invalid_seconds() {
        for value in ["0", "-3", "abc", "3601", ""] {
            let result = parse(&["run", "--capture", "a", "--render", "b", "--seconds", value]);
            assert!(
                matches!(
                    result,
                    Err(ArgsError::InvalidSeconds(_) | ArgsError::MissingValue(_))
                ),
                "value {value:?} gave {result:?}"
            );
        }
    }

    #[test]
    fn run_rejects_invalid_render_periods() {
        for value in ["0", "-1", "two", "1.5"] {
            let result = parse(&[
                "run",
                "--capture",
                "a",
                "--render",
                "b",
                "--render-periods",
                value,
            ]);
            assert_eq!(
                result,
                Err(ArgsError::InvalidRenderPeriods(value.to_owned()))
            );
        }
        assert_eq!(
            parse(&["run", "--capture", "a", "--render", "b", "--render-periods"]),
            Err(ArgsError::MissingValue("--render-periods"))
        );
    }

    #[test]
    fn run_rejects_unknown_options_and_positionals() {
        assert_eq!(
            parse(&["run", "--loud"]),
            Err(ArgsError::UnknownOption("--loud".to_owned()))
        );
        assert_eq!(
            parse(&["run", "stray"]),
            Err(ArgsError::UnexpectedArgument("stray".to_owned()))
        );
    }

    #[test]
    fn run_rejects_options_of_other_commands() {
        assert_eq!(
            parse(&["run", "--allow-any-render"]),
            Err(ArgsError::UnknownOption("--allow-any-render".to_owned()))
        );
    }

    #[test]
    fn flags_reject_inline_values() {
        assert_eq!(
            parse(&["run", "--low-latency=yes"]),
            Err(ArgsError::UnknownOption("--low-latency=yes".to_owned()))
        );
    }

    #[test]
    fn mute_watch_applies_defaults() {
        assert_eq!(
            parse(&["mute-watch", "--capture", "fifine"]),
            Ok(Command::MuteWatch(MuteWatchOptions {
                capture: "fifine".to_owned(),
                seconds: DEFAULT_MUTE_WATCH_SECONDS,
            }))
        );
    }

    #[test]
    fn mute_watch_parses_seconds() {
        assert_eq!(
            parse(&["mute-watch", "--capture=fifine", "--seconds", "10"]),
            Ok(Command::MuteWatch(MuteWatchOptions {
                capture: "fifine".to_owned(),
                seconds: 10,
            }))
        );
    }

    #[test]
    fn mute_watch_requires_capture_and_rejects_foreign_options() {
        assert_eq!(
            parse(&["mute-watch"]),
            Err(ArgsError::MissingRequired("--capture"))
        );
        assert_eq!(
            parse(&["mute-watch", "--capture", "a", "--render", "b"]),
            Err(ArgsError::UnknownOption("--render".to_owned()))
        );
        assert_eq!(
            parse(&["mute-watch", "--capture", "a", "--low-latency"]),
            Err(ArgsError::UnknownOption("--low-latency".to_owned()))
        );
    }

    #[test]
    fn cable_loop_parses_all_options() {
        let command = parse(&[
            "cable-loop",
            "--render",
            "CABLE Input",
            "--capture",
            "CABLE Output",
            "--seconds",
            "20",
            "--low-latency",
            "--allow-any-render",
        ]);
        assert_eq!(
            command,
            Ok(Command::CableLoop(CableLoopOptions {
                render: "CABLE Input".to_owned(),
                capture: "CABLE Output".to_owned(),
                seconds: 20,
                low_latency: true,
                allow_any_render: true,
                exclusive_render: false,
            }))
        );
    }

    #[test]
    fn cable_loop_applies_defaults() {
        assert_eq!(
            parse(&["cable-loop", "--render", "a", "--capture", "b"]),
            Ok(Command::CableLoop(CableLoopOptions {
                render: "a".to_owned(),
                capture: "b".to_owned(),
                seconds: DEFAULT_CABLE_LOOP_SECONDS,
                low_latency: false,
                allow_any_render: false,
                exclusive_render: false,
            }))
        );
    }

    #[test]
    fn cable_loop_requires_both_devices() {
        assert_eq!(
            parse(&["cable-loop", "--capture", "b"]),
            Err(ArgsError::MissingRequired("--render"))
        );
        assert_eq!(
            parse(&["cable-loop", "--render", "a"]),
            Err(ArgsError::MissingRequired("--capture"))
        );
    }

    #[test]
    fn cable_loop_rejects_render_periods() {
        assert_eq!(
            parse(&[
                "cable-loop",
                "--render",
                "a",
                "--capture",
                "b",
                "--render-periods",
                "2"
            ]),
            Err(ArgsError::UnknownOption("--render-periods".to_owned()))
        );
    }

    #[test]
    fn run_parses_the_exclusive_render_flag() {
        let command = parse(&[
            "run",
            "--capture",
            "a",
            "--render",
            "b",
            "--exclusive-render",
        ]);
        assert_eq!(
            command,
            Ok(Command::Run(RunOptions {
                exclusive_render: true,
                ..run_options("a", "b")
            }))
        );
    }

    #[test]
    fn cable_loop_parses_the_exclusive_render_flag() {
        let command = parse(&[
            "cable-loop",
            "--render",
            "a",
            "--capture",
            "b",
            "--exclusive-render",
        ]);
        assert_eq!(
            command,
            Ok(Command::CableLoop(CableLoopOptions {
                render: "a".to_owned(),
                capture: "b".to_owned(),
                seconds: DEFAULT_CABLE_LOOP_SECONDS,
                low_latency: false,
                allow_any_render: false,
                exclusive_render: true,
            }))
        );
    }

    #[test]
    fn the_exclusive_render_flag_takes_no_value_and_is_not_global() {
        assert_eq!(
            parse(&["run", "--exclusive-render=yes"]),
            Err(ArgsError::UnknownOption(
                "--exclusive-render=yes".to_owned()
            ))
        );
        assert_eq!(
            parse(&["mute-watch", "--capture", "a", "--exclusive-render"]),
            Err(ArgsError::UnknownOption("--exclusive-render".to_owned()))
        );
        assert_eq!(
            parse(&["exclusive-formats", "--render", "a", "--exclusive-render"]),
            Err(ArgsError::UnknownOption("--exclusive-render".to_owned()))
        );
    }

    #[test]
    fn there_is_no_exclusive_capture_option() {
        for command in ["run", "cable-loop", "mute-watch", "exclusive-formats"] {
            for option in ["--exclusive-capture", "--exclusive"] {
                assert_eq!(
                    parse(&[command, option]),
                    Err(ArgsError::UnknownOption(option.to_owned()))
                );
            }
        }
    }

    #[test]
    fn exclusive_formats_needs_only_a_render_device() {
        assert_eq!(
            parse(&["exclusive-formats", "--render", "CABLE Input"]),
            Ok(Command::ExclusiveFormats(ExclusiveFormatsOptions {
                render: "CABLE Input".to_owned(),
            }))
        );
        assert_eq!(
            parse(&["exclusive-formats"]),
            Err(ArgsError::MissingRequired("--render"))
        );
        assert_eq!(
            parse(&["exclusive-formats", "--render", "a", "--capture", "b"]),
            Err(ArgsError::UnknownOption("--capture".to_owned()))
        );
    }
}
