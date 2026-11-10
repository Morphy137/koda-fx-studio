//! loopback-probe: Phase 0 feasibility probe for per-process loopback capture on Windows
//! (`ActivateAudioInterfaceAsync` + `VAD\Process_Loopback`). Capture only: it never renders
//! audio and never changes any device or session setting.

mod activation;
mod args;
mod capture;
mod com;
mod error;
mod format;
mod levels;
mod matching;
mod process;
mod report;
mod sessions;
mod stats;
mod wav;

use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use crate::args::{CaptureOptions, Command, SessionsOptions, Target, USAGE};
use crate::capture::{CaptureRequest, RunningCapture};
use crate::com::ComGuard;
use crate::error::Result;
use crate::format::CaptureFormat;
use crate::report::CaptureSummary;
use crate::stats::IntervalLevels;

const REPORT_INTERVAL: Duration = Duration::from_secs(1);

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let outcome = args::parse(&arguments).and_then(run);
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Help => {
            print!("{USAGE}");
            Ok(())
        }
        Command::Sessions(options) => run_sessions(&options),
        Command::Capture(options) => run_capture(&options),
    }
}

fn run_sessions(options: &SessionsOptions) -> Result<()> {
    let _com = ComGuard::init_mta()?;
    let groups = sessions::list_render_sessions(options.all_endpoints)?;
    report::print_sessions(&groups);
    Ok(())
}

fn resolve_target(target: &Target) -> Result<u32> {
    match target {
        Target::Pid(pid) => Ok(*pid),
        Target::NameSubstring(needle) => {
            let _com = ComGuard::init_mta()?;
            matching::resolve_unique_pid(&sessions::session_processes()?, needle)
        }
    }
}

fn run_capture(options: &CaptureOptions) -> Result<()> {
    let pid = resolve_target(&options.target)?;
    let format = CaptureFormat::stereo(options.sample_format, options.sample_rate);
    let executable = process::executable_name(pid).unwrap_or_else(|| "<unknown>".to_owned());
    println!(
        "Capturing {} s, mode {} (PID {pid}, {executable}), {}, {}",
        options.seconds,
        options.mode.label(),
        format.describe(),
        options.drive.label()
    );

    let running = capture::start(CaptureRequest {
        pid,
        mode: options.mode,
        format,
        drive: options.drive,
        seconds: options.seconds,
    })?;
    report::print_stream_info(&running.info, format);

    report_every_second(&running, options.seconds, format);
    let started_at = running.info.started_at;
    let stats = std::sync::Arc::clone(&running.stats);
    let output = running.stop()?;

    report::print_summary(&CaptureSummary {
        snapshot: stats.snapshot(),
        elapsed: output.stopped_at.saturating_duration_since(started_at),
        format,
    });

    if let Some(path) = &options.wav_path {
        wav::write_float_wav(path, format.sample_rate, format.channels, &output.samples)?;
        println!(
            "WAV written: {} ({} frames, 32-bit float)",
            path.display(),
            output.samples.len() / usize::from(format.channels)
        );
    }
    Ok(())
}

/// Prints per-second levels from the main thread until the duration elapses or the stream dies.
fn report_every_second(running: &RunningCapture, seconds: u32, format: CaptureFormat) {
    let mut previous = running.stats.snapshot();
    let started = Instant::now();
    for second in 1..=seconds {
        let deadline = started + REPORT_INTERVAL * second;
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
        let current = running.stats.snapshot();
        let peak = running.stats.take_interval_peak();
        report::print_interval(
            second,
            &IntervalLevels::between(&previous, &current, peak, format.channels),
        );
        previous = current;
        if running.is_finished() {
            println!("  capture thread stopped early");
            return;
        }
    }
}
