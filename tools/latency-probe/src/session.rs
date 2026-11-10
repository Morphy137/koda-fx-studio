//! The `run` command: wires capture and render threads through an SPSC ring and reports.
//!
//! Only this (main) thread prints; the audio threads publish statistics through atomics.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rtrb::RingBuffer;
use windows::Win32::Media::Audio::IMMDeviceEnumerator;

use crate::args::RunOptions;
use crate::error::{Context, ProbeError, Result};
use crate::flow::Flow;
use crate::format::{StreamFormat, plan_stream_format};
use crate::matching::select_unique;
use crate::report::{RunSummary, format_run_summary, format_stream_report, format_tick_line};
use crate::stats::SharedStats;
use crate::stream::{StreamPlan, StreamReport};
use crate::wasapi::{
    ComGuard, Endpoint, MixFormat, activate, create_enumerator, list_endpoints, open_endpoint,
};
use crate::{capture, render};

/// Ring capacity in milliseconds of audio; large enough to absorb start-up jitter.
const RING_CAPACITY_MS: u32 = 500;
const MILLISECONDS_PER_SECOND: u32 = 1_000;
/// How long to wait for both streams to report that they are open.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
const TICK_INTERVAL: Duration = Duration::from_secs(1);

type ReportReceiver = Receiver<std::result::Result<StreamReport, ProbeError>>;

pub fn run(options: &RunOptions) -> Result<()> {
    let _com = ComGuard::init_mta()?;
    let enumerator = create_enumerator()?;

    let capture_endpoint = select_endpoint(&enumerator, Flow::Capture, &options.capture)?;
    let render_endpoint = select_endpoint(&enumerator, Flow::Render, &options.render)?;
    let capture_mix = query_mix_format(&enumerator, &capture_endpoint)?;
    let render_mix = query_mix_format(&enumerator, &render_endpoint)?;

    // The capture device clock defines the internal sample rate; the render side converts.
    let internal_rate = capture_mix.sample_rate;
    let capture_plan = build_plan(capture_endpoint, &capture_mix, internal_rate, options);
    let render_plan = build_plan(render_endpoint, &render_mix, internal_rate, options);
    print_plan_banner(&capture_plan, &render_plan, options);

    let ring_channels = render_plan.format.channels;
    let ring_samples = ring_capacity_samples(internal_rate, ring_channels);
    let (producer, consumer) = RingBuffer::<f32>::new(ring_samples);
    let stats = Arc::new(SharedStats::default());

    let (capture_tx, capture_rx) = mpsc::channel();
    let (render_tx, render_rx) = mpsc::channel();
    let capture_handle = capture::spawn(
        capture_plan,
        ring_channels,
        producer,
        Arc::clone(&stats),
        capture_tx,
    )
    .context("spawn capture thread")?;
    let render_handle = render::spawn(render_plan, consumer, Arc::clone(&stats), render_tx)
        .context("spawn render thread")?;
    let handles = [capture_handle, render_handle];

    let reports = match await_reports(&capture_rx, &render_rx) {
        Ok(reports) => reports,
        Err(error) => {
            stats.request_stop();
            join_threads(handles);
            return Err(error);
        }
    };
    println!("{}\n", format_stream_report(&reports.capture));
    println!("{}\n", format_stream_report(&reports.render));

    let monitored = monitor(&stats, options.seconds, internal_rate);
    let elapsed_seconds = monitored.elapsed.as_secs_f64();
    stats.request_stop();
    let panicked = join_threads(handles);

    println!(
        "\n{}",
        format_run_summary(&RunSummary {
            capture: &reports.capture,
            render: &reports.render,
            snapshot: stats.snapshot(),
            per_second_fill: &monitored.averages,
            elapsed_seconds,
        })
    );
    finish(&stats, panicked)
}

fn select_endpoint(enumerator: &IMMDeviceEnumerator, flow: Flow, needle: &str) -> Result<Endpoint> {
    let endpoints = list_endpoints(enumerator, flow)?;
    let names: Vec<String> = endpoints
        .iter()
        .map(|endpoint| endpoint.name.clone())
        .collect();
    let index = select_unique(&names, needle)
        .map_err(|error| ProbeError::new(format!("{} device: {error}", flow.label())))?;
    Ok(endpoints[index].clone())
}

fn query_mix_format(enumerator: &IMMDeviceEnumerator, endpoint: &Endpoint) -> Result<StreamFormat> {
    let device = open_endpoint(enumerator, &endpoint.id)?;
    let client = activate(&device)?;
    Ok(MixFormat::query(&client)?.describe())
}

fn build_plan(
    endpoint: Endpoint,
    mix: &StreamFormat,
    internal_rate: u32,
    options: &RunOptions,
) -> StreamPlan {
    let planned = plan_stream_format(mix, internal_rate);
    StreamPlan {
        endpoint,
        format: planned.format,
        needs_conversion: planned.needs_conversion,
        low_latency: options.low_latency,
    }
}

fn ring_capacity_samples(sample_rate: u32, channels: u16) -> usize {
    let frames =
        u64::from(sample_rate) * u64::from(RING_CAPACITY_MS) / u64::from(MILLISECONDS_PER_SECOND);
    frames as usize * usize::from(channels)
}

fn print_plan_banner(capture: &StreamPlan, render: &StreamPlan, options: &RunOptions) {
    println!(
        "Probing for {} s in {} mode: \"{}\" -> \"{}\"",
        options.seconds,
        if options.low_latency {
            "low-latency"
        } else {
            "default-period"
        },
        capture.endpoint.name,
        render.endpoint.name
    );
    println!(
        "WARNING: the microphone is being played on the render device; use headphones or a virtual cable.\n"
    );
}

struct Reports {
    capture: StreamReport,
    render: StreamReport,
}

fn await_reports(capture_rx: &ReportReceiver, render_rx: &ReportReceiver) -> Result<Reports> {
    let capture = receive_report(capture_rx, Flow::Capture)?;
    let render = receive_report(render_rx, Flow::Render)?;
    Ok(Reports { capture, render })
}

fn receive_report(receiver: &ReportReceiver, flow: Flow) -> Result<StreamReport> {
    match receiver.recv_timeout(STARTUP_TIMEOUT) {
        Ok(Ok(report)) => Ok(report),
        Ok(Err(error)) => Err(ProbeError::new(format!("{} stream: {error}", flow.label()))),
        Err(_) => Err(ProbeError::new(format!(
            "{} thread did not report within {} s",
            flow.label(),
            STARTUP_TIMEOUT.as_secs()
        ))),
    }
}

struct MonitorResult {
    averages: Vec<f64>,
    elapsed: Duration,
}

/// Prints one line per second and collects the per-second average ring fill.
fn monitor(stats: &SharedStats, seconds: u32, sample_rate: u32) -> MonitorResult {
    let start = Instant::now();
    let mut previous = stats.snapshot();
    let mut averages = Vec::new();

    for second in 1..=seconds {
        let deadline = start + TICK_INTERVAL * second;
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
        if stats.stop_requested() {
            break;
        }
        let snapshot = stats.snapshot();
        if let Some(average) = snapshot.interval_average_fill(&previous) {
            averages.push(average);
        }
        println!(
            "{}",
            format_tick_line(second, &snapshot, &previous, sample_rate)
        );
        previous = snapshot;
    }
    MonitorResult {
        averages,
        elapsed: start.elapsed(),
    }
}

/// Joins the audio threads; returns true when any of them panicked.
fn join_threads(handles: [JoinHandle<()>; 2]) -> bool {
    // Every thread must be joined, so count instead of short-circuiting with `any`.
    let panicked_threads = handles
        .into_iter()
        .map(|handle| handle.join().is_err())
        .filter(|panicked| *panicked)
        .count();
    panicked_threads > 0
}

fn finish(stats: &SharedStats, panicked: bool) -> Result<()> {
    let mut problems = Vec::new();
    for flow in [Flow::Capture, Flow::Render] {
        if let Some(code) = stats.fatal_error(flow) {
            problems.push(format!(
                "{} thread stopped on a WASAPI error (HRESULT 0x{code:08X})",
                flow.label()
            ));
        }
    }
    if panicked {
        problems.push("an audio thread panicked".to_owned());
    }
    if problems.is_empty() {
        return Ok(());
    }
    Err(ProbeError::new(problems.join("; ")))
}
