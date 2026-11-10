//! Phase 0 research tool: measures what WASAPI shared mode can deliver on this hardware.
//!
//! `devices` lists endpoints and their shared-mode periods (read-only); `run` loops a
//! microphone to a render device in shared mode and reports buffer sizes, ring-buffer fill,
//! under/overruns, clock drift and an estimated end-to-end latency.

mod args;
mod capture;
mod channels;
mod devices;
mod error;
mod flow;
mod format;
mod matching;
mod render;
mod report;
mod session;
mod stats;
mod stream;
mod table;
mod units;
mod wasapi;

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
