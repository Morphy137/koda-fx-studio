//! Hand-written command-line parsing.

use std::fmt;

pub const DEFAULT_RUN_SECONDS: u32 = 10;
pub const MAX_RUN_SECONDS: u32 = 3_600;

const COMMAND_DEVICES: &str = "devices";
const COMMAND_RUN: &str = "run";
const OPTION_CAPTURE: &str = "--capture";
const OPTION_RENDER: &str = "--render";
const OPTION_SECONDS: &str = "--seconds";
const OPTION_LOW_LATENCY: &str = "--low-latency";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Devices,
    Run(RunOptions),
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOptions {
    pub capture: String,
    pub render: String,
    pub seconds: u32,
    pub low_latency: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgsError {
    UnknownCommand(String),
    UnknownOption(String),
    UnexpectedArgument(String),
    MissingValue(&'static str),
    MissingRequired(&'static str),
    InvalidSeconds(String),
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
                write!(formatter, "option {option} is required for \"run\"")
            }
            ArgsError::InvalidSeconds(value) => write!(
                formatter,
                "invalid --seconds value \"{value}\" (expected an integer from 1 to {MAX_RUN_SECONDS})"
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
         \x20 fs-latency-probe run --capture <name> --render <name> [--seconds <n>] [--low-latency]\n\
         \x20 fs-latency-probe help\n\
         \n\
         COMMANDS:\n\
         \x20 devices     List active endpoints with mix format, device period and engine periods (default).\n\
         \x20 run         Capture from a microphone and play to a render device in shared mode.\n\
         \n\
         RUN OPTIONS:\n\
         \x20 --capture <name>   Case-insensitive substring of the capture device name.\n\
         \x20 --render <name>    Case-insensitive substring of the render device name.\n\
         \x20 --seconds <n>      Duration in seconds, 1 to {MAX_RUN_SECONDS} (default {DEFAULT_RUN_SECONDS}).\n\
         \x20 --low-latency      Use IAudioClient3 with the minimum engine period.\n\
         \n\
         WARNING: \"run\" plays the microphone on the chosen output. Use headphones or a\n\
         virtual cable, never speakers, to avoid feedback."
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

fn parse_run_options(mut args: impl Iterator<Item = String>) -> Result<RunOptions, ArgsError> {
    let mut capture: Option<String> = None;
    let mut render: Option<String> = None;
    let mut seconds = DEFAULT_RUN_SECONDS;
    let mut low_latency = false;

    while let Some(argument) = args.next() {
        let (name, inline_value) = split_inline_value(&argument);
        match name {
            OPTION_CAPTURE => capture = Some(take_value(OPTION_CAPTURE, inline_value, &mut args)?),
            OPTION_RENDER => render = Some(take_value(OPTION_RENDER, inline_value, &mut args)?),
            OPTION_SECONDS => {
                let value = take_value(OPTION_SECONDS, inline_value, &mut args)?;
                seconds = parse_seconds(&value)?;
            }
            OPTION_LOW_LATENCY if inline_value.is_none() => low_latency = true,
            _ if name.starts_with("--") => return Err(ArgsError::UnknownOption(argument)),
            _ => return Err(ArgsError::UnexpectedArgument(argument)),
        }
    }

    Ok(RunOptions {
        capture: capture.ok_or(ArgsError::MissingRequired(OPTION_CAPTURE))?,
        render: render.ok_or(ArgsError::MissingRequired(OPTION_RENDER))?,
        seconds,
        low_latency,
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, ArgsError> {
        parse_args(args.iter().map(|argument| (*argument).to_owned()))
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
        ]);
        assert_eq!(
            command,
            Ok(Command::Run(RunOptions {
                capture: "fifine".to_owned(),
                render: "cable".to_owned(),
                seconds: 30,
                low_latency: true,
            }))
        );
    }

    #[test]
    fn run_applies_defaults() {
        let command = parse(&["run", "--capture", "a", "--render", "b"]);
        assert_eq!(
            command,
            Ok(Command::Run(RunOptions {
                capture: "a".to_owned(),
                render: "b".to_owned(),
                seconds: DEFAULT_RUN_SECONDS,
                low_latency: false,
            }))
        );
    }

    #[test]
    fn run_accepts_inline_values() {
        let command = parse(&["run", "--capture=a b", "--render=c", "--seconds=5"]);
        assert_eq!(
            command,
            Ok(Command::Run(RunOptions {
                capture: "a b".to_owned(),
                render: "c".to_owned(),
                seconds: 5,
                low_latency: false,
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
}
