//! Manual test: microphone -> pass-through processor -> virtual cable (and optionally monitor).
//!
//! ```text
//! cargo run -p fs-audio-engine --example passthrough -- --list
//! cargo run -p fs-audio-engine --example passthrough -- --seconds 60
//! cargo run -p fs-audio-engine --example passthrough -- --seconds 10 --monitor   # headphones only!
//! cargo run -p fs-audio-engine --example passthrough -- --seconds 120 --events-only
//! ```
//!
//! The engine recovers from device changes by itself: state transitions (`STATE a -> b`), events
//! and the reconnection counter are printed. `--events-only` drops the one-line-per-second status
//! and keeps only transitions and events.
//!
//! Monitoring is OFF unless `--monitor` is given: without it the program only feeds the virtual
//! cable and plays nothing audible. With `--monitor` your own voice is played to the default
//! output, so use headphones, never speakers.

use std::env;
use std::process::ExitCode;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use fs_audio_engine::{
    Engine, EngineConfig, EngineEvent, EngineState, EngineStatus, list_devices,
    pick_default_devices,
};
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};

const DEFAULT_SECONDS: u64 = 10;
const STATUS_INTERVAL: Duration = Duration::from_secs(1);
const DECIBELS_PER_DECADE: f32 = 20.0;
/// Level reported for digital silence.
const SILENCE_FLOOR_DB: f32 = -120.0;

/// Leaves the audio untouched.
struct PassThrough;

impl Processor for PassThrough {
    fn prepare(&mut self, _spec: &ProcessSpec) {}
    fn process(&mut self, _buffer: &mut AudioBuffer) {}
    fn reset(&mut self) {}
}

struct Options {
    seconds: u64,
    monitor: bool,
    list: bool,
    events_only: bool,
}

fn parse_options() -> Result<Options, String> {
    let mut options = Options {
        seconds: DEFAULT_SECONDS,
        monitor: false,
        list: false,
        events_only: false,
    };
    let mut args = env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--seconds" => {
                let value = args.next().ok_or("--seconds needs a value")?;
                options.seconds = value
                    .parse()
                    .map_err(|_| format!("invalid --seconds value: {value}"))?;
            }
            "--monitor" => options.monitor = true,
            "--list" => options.list = true,
            "--events-only" => options.events_only = true,
            other => return Err(format!("unknown option: {other}")),
        }
    }
    Ok(options)
}

fn to_db(linear: f32) -> f32 {
    if linear <= 0.0 {
        return SILENCE_FLOOR_DB;
    }
    (DECIBELS_PER_DECADE * linear.log10()).max(SILENCE_FLOOR_DB)
}

fn print_devices() -> Result<(), fs_audio_engine::EngineError> {
    let devices = list_devices()?;
    for device in &devices {
        println!(
            "{:?} {} {:?} default={} id={}",
            device.flow, device.name, device.kind, device.is_default, device.id
        );
    }
    let picked = pick_default_devices(&devices);
    let name = |device: Option<&fs_audio_engine::DeviceInfo>| {
        device.map_or("<none>".to_owned(), |device| device.name.clone())
    };
    println!("automatic capture: {}", name(picked.capture));
    println!("automatic cable:   {}", name(picked.cable));
    println!("automatic monitor: {}", name(picked.monitor));
    Ok(())
}

fn print_stream_info(status: &EngineStatus) {
    for info in [&status.capture, &status.cable, &status.monitor]
        .into_iter()
        .flatten()
    {
        println!(
            "{:<8} {} | {:?} | {} Hz, {} ch, {:?} | period {} fr, buffer {} fr",
            info.role.label(),
            info.device_name,
            info.mode,
            info.sample_rate,
            info.channels,
            info.sample_format,
            info.period_frames,
            info.buffer_frames
        );
    }
}

fn print_status_line(elapsed: u64, status: &EngineStatus) {
    let cable = &status.cable_path;
    println!(
        "t={elapsed:>3}s {:?} reconnections={} in {:>6.1}/{:>6.1} dBFS out {:>6.1}/{:>6.1} dBFS muted={} | cable fill {:>6.1} fr ratio {:.6} under {} ({} fr) over {} fr primed={} | disc {} | latency {}",
        status.state,
        status.reconnections,
        to_db(status.input.peak),
        to_db(status.input.rms),
        to_db(status.output.peak),
        to_db(status.output.rms),
        status.hardware_muted,
        cable.ring_fill_frames,
        cable.resample_ratio,
        cable.underruns,
        cable.underrun_frames,
        cable.overrun_frames,
        cable.primed,
        status.capture_discontinuities,
        status
            .latency
            .cable_ms
            .map_or("n/a".to_owned(), |ms| format!("{ms:.1} ms")),
    );
}

fn print_state_change(previous: EngineState, current: EngineState, elapsed: Duration) {
    println!(
        "STATE {previous:?} -> {current:?} at t={:.2}s",
        elapsed.as_secs_f64()
    );
}

fn print_event(event: &EngineEvent) {
    println!("EVENT {event:?}");
}

fn print_summary(status: &EngineStatus) {
    let cable = &status.cable_path;
    let mode = status
        .cable
        .as_ref()
        .map_or("unknown".to_owned(), |info| format!("{:?}", info.mode));
    println!("--- summary ---");
    println!("state:               {:?}", status.state);
    println!("reconnections:       {}", status.reconnections);
    println!("cable mode:          {mode}");
    println!("captured frames:     {}", status.captured_frames);
    println!("ring fill (smoothed): {:.1} frames", cable.ring_fill_frames);
    println!("resample ratio:      {:.6}", cable.resample_ratio);
    println!(
        "underruns:           {} ({} frames)",
        cable.underruns, cable.underrun_frames
    );
    println!("overruns:            {} frames", cable.overrun_frames);
    println!(
        "capture discontinuities: {}",
        status.capture_discontinuities
    );
    println!(
        "estimated latency (cable path): {}",
        status
            .latency
            .cable_ms
            .map_or("n/a".to_owned(), |ms| format!("{ms:.1} ms"))
    );
    if let Some(failure) = &status.failure {
        println!("failure: {failure:?}");
    }
    if let Some(reason) = &status.reconnect_reason {
        println!("reconnecting because: {reason}");
    }
}

fn run(options: &Options) -> Result<(), fs_audio_engine::EngineError> {
    let config = EngineConfig {
        monitor_enabled: options.monitor,
        ..EngineConfig::default()
    };
    let engine = Engine::start(config, Box::new(PassThrough))?;
    println!(
        "pid {} | running for {} s | monitoring {}",
        std::process::id(),
        options.seconds,
        if options.monitor { "ON" } else { "off" }
    );
    print_stream_info(&engine.status());

    let started = Instant::now();
    let deadline = started + Duration::from_secs(options.seconds);
    let mut next_report = started + STATUS_INTERVAL;
    let mut last_state = engine.state();
    while Instant::now() < deadline {
        match engine.events().recv_timeout(Duration::from_millis(50)) {
            Ok(event) => print_event(&event),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let state = engine.state();
        if state != last_state {
            print_state_change(last_state, state, started.elapsed());
            last_state = state;
        }
        if Instant::now() >= next_report {
            next_report += STATUS_INTERVAL;
            let status = engine.status();
            if !options.events_only {
                print_status_line(started.elapsed().as_secs(), &status);
            }
            if status.failure.is_some() {
                break;
            }
        }
    }
    let final_status = engine.status();
    while let Ok(event) = engine.events().try_recv() {
        print_event(&event);
    }
    engine.stop();
    print_summary(&final_status);
    Ok(())
}

fn main() -> ExitCode {
    let options = match parse_options() {
        Ok(options) => options,
        Err(message) => {
            eprintln!(
                "{message}\nusage: passthrough [--seconds <n>] [--monitor] [--events-only] [--list]"
            );
            return ExitCode::from(2);
        }
    };
    let result = if options.list {
        print_devices()
    } else {
        run(&options)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
