//! Phase 0 research tool: measures what WASAPI shared mode can deliver on this hardware.
//!
//! `devices` lists endpoints and their shared-mode periods (read-only); `run` loops a
//! microphone to a render device in shared mode and reports buffer sizes, ring-buffer fill,
//! under/overruns, clock drift and an estimated end-to-end latency; `mute-watch` shows how the
//! microphone's touch-mute reaches the PC; `cable-loop` measures a virtual cable's own delay.
//! `--exclusive-render` (run, cable-loop) and `exclusive-formats` explore WASAPI exclusive mode on
//! the render side of a virtual cable only; capture is always shared.

mod args;
mod cable_loop;
mod cable_report;
mod capture;
mod channels;
mod click;
mod devices;
mod error;
mod exclusive;
mod exclusive_formats;
mod exclusive_stream;
mod flow;
mod format;
mod matching;
mod mute_report;
mod mute_watch;
mod plan;
mod queue_policy;
mod render;
mod report;
mod session;
mod stats;
mod stream;
mod table;
mod units;
mod wasapi;
mod window;
mod workers;

use std::process::ExitCode;

use args::Command;

const EXIT_USAGE: u8 = 2;

fn main() -> ExitCode {
    match args::parse_args(std::env::args().skip(1)) {
        Ok(Command::Help) => {
            println!("{}", args::usage());
            ExitCode::SUCCESS
        }
        Ok(Command::Devices) => finish(devices::run()),
        Ok(Command::Run(options)) => finish(session::run(&options)),
        Ok(Command::MuteWatch(options)) => finish(mute_watch::run(&options)),
        Ok(Command::CableLoop(options)) => finish(cable_loop::run(&options)),
        Ok(Command::ExclusiveFormats(options)) => finish(exclusive_formats::run(&options)),
        Err(error) => {
            eprintln!("error: {error}\n\n{}", args::usage());
            ExitCode::from(EXIT_USAGE)
        }
    }
}

fn finish(result: error::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
