//! The `run` command: wires capture and render threads through an SPSC ring and reports.
//!
//! Only this (main) thread prints; the audio threads publish statistics through atomics.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use rtrb::RingBuffer;

use crate::args::RunOptions;
use crate::error::{Context, Result};
use crate::flow::Flow;
use crate::plan::{
    build_plan, build_render_plan, exclusive_permit_if_requested, query_mix_format, select_endpoint,
};
use crate::report::{RunSummary, format_run_summary, format_stream_report, format_tick_line};
use crate::stats::SharedStats;
use crate::stream::{StreamPlan, StreamReport};
use crate::wasapi::{ComGuard, create_enumerator};
use crate::workers::{ReportReceiver, check_fatal, join_threads, receive_report};
use crate::{capture, render};

/// Ring capacity in milliseconds of audio; large enough to absorb start-up jitter.
const RING_CAPACITY_MS: u32 = 500;
const MILLISECONDS_PER_SECOND: u32 = 1_000;
const TICK_INTERVAL: Duration = Duration::from_secs(1);

pub fn run(options: &RunOptions) -> Result<()> {
    let _com = ComGuard::init_mta()?;
    let enumerator = create_enumerator()?;

    let capture_endpoint = select_endpoint(&enumerator, Flow::Capture, &options.capture)?;
    let render_endpoint = select_endpoint(&enumerator, Flow::Render, &options.render)?;
    // The CABLE-only guard runs before any stream or client is opened.
    let exclusive_permit =
        exclusive_permit_if_requested(&render_endpoint, options.exclusive_render)?;
    let capture_mix = query_mix_format(&enumerator, &capture_endpoint)?;
    let render_mix = query_mix_format(&enumerator, &render_endpoint)?;

    // The capture device clock defines the internal sample rate; the render side converts.
    let internal_rate = capture_mix.sample_rate;
    let capture_plan = build_plan(
        capture_endpoint,
        &capture_mix,
        internal_rate,
        options.low_latency,
    );
    let render_plan = build_render_plan(
        render_endpoint,
        &render_mix,
        internal_rate,
        options.low_latency,
        exclusive_permit,
    );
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
    let render_handle = render::spawn(
        render_plan,
        consumer,
        Arc::clone(&stats),
        render_tx,
        options.render_periods,
    )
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
            render_periods: options.render_periods,
        })
    );
    check_fatal(&stats, &[Flow::Capture, Flow::Render], panicked)
}

fn ring_capacity_samples(sample_rate: u32, channels: u16) -> usize {
    let frames =
        u64::from(sample_rate) * u64::from(RING_CAPACITY_MS) / u64::from(MILLISECONDS_PER_SECOND);
    frames as usize * usize::from(channels)
}

fn print_plan_banner(capture: &StreamPlan, render: &StreamPlan, options: &RunOptions) {
    println!(
        "Probing for {} s in {} mode, {}: \"{}\" -> \"{}\"",
        options.seconds,
        if options.low_latency {
            "low-latency"
        } else {
            "default-period"
        },
        render_banner(render, options),
        capture.endpoint.name,
        render.endpoint.name
    );
    println!(
        "WARNING: the microphone is being played on the render device; use headphones or a virtual cable.\n"
    );
}

fn render_banner(render: &StreamPlan, options: &RunOptions) -> String {
    if render.exclusive.is_some() {
        return "render stream EXCLUSIVE (capture stays shared; low-latency applies to capture only)"
            .to_owned();
    }
    format!(
        "render padding target {} device period(s)",
        options.render_periods
    )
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
