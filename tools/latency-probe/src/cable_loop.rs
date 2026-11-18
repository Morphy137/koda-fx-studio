//! The `cable-loop` command: measures the internal delay of a virtual cable.
//!
//! A render stream writes one click per second into the cable's render endpoint while a capture
//! stream listens on the cable's capture endpoint. The render thread records, for each click, the
//! QPC time of the buffer hand-off, the click's offset in that buffer and the padding ahead of it;
//! the capture thread records the QPC time of each detected click. The main thread pairs both
//! lists at the end. Only the main thread prints.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::args::CableLoopOptions;
use crate::cable_report::{CableLoopSummary, format_click_line, format_method, format_summary};
use crate::capture::{self, PacketSink};
use crate::click::{ClickDetector, ClickGenerator, ClickWrite, pair_clicks};
use crate::error::{Context, ProbeError, Result};
use crate::exclusive::is_cable_name;
use crate::flow::Flow;
use crate::plan::{
    build_plan, build_render_plan, exclusive_permit_if_requested, query_mix_format, select_endpoint,
};
use crate::queue_policy::DEFAULT_RENDER_PERIODS;
use crate::render::{self, FrameSource};
use crate::report::format_stream_report;
use crate::stats::SharedStats;
use crate::units::frames_to_hns;
use crate::wasapi::{CapturePacket, ComGuard, QpcClock, create_enumerator};
use crate::workers::{ReportReceiver, check_fatal, join_threads, receive_report};

const EVENT_QUEUE_CAPACITY: usize = 4_096;
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const TICK_INTERVAL: Duration = Duration::from_secs(1);
/// Extra listening time after the last click so its detection can arrive.
const DETECTION_GRACE: Duration = Duration::from_secs(1);

/// Counters published by the audio threads through relaxed atomics.
#[derive(Debug, Default)]
struct CableCounters {
    packets_with_qpc: AtomicU64,
    packets_with_fallback: AtomicU64,
    silent_flagged_packets: AtomicU64,
    discontinuities: AtomicU64,
    dropped_events: AtomicU64,
}

impl CableCounters {
    fn count_dropped(&self) {
        self.dropped_events.fetch_add(1, Ordering::Relaxed);
    }
}

/// Real-time capture sink: detects clicks and timestamps them on the QPC clock.
struct DetectionSink {
    detector: ClickDetector,
    channels: usize,
    sample_rate: u32,
    clock: QpcClock,
    detections: Producer<u64>,
    counters: Arc<CableCounters>,
}

impl DetectionSink {
    /// QPC time of the packet's first frame: the driver's position when valid, otherwise the
    /// current time minus the packet duration (the packet is assumed to have just ended).
    fn packet_start_hns(&self, packet: &CapturePacket<'_>) -> u64 {
        if let Some(position) = packet.qpc_position_hns() {
            self.counters
                .packets_with_qpc
                .fetch_add(1, Ordering::Relaxed);
            return position;
        }
        self.counters
            .packets_with_fallback
            .fetch_add(1, Ordering::Relaxed);
        self.clock
            .now_hns()
            .saturating_sub(frames_to_hns(packet.frames() as u64, self.sample_rate))
    }
}

impl PacketSink for DetectionSink {
    fn on_packet(&mut self, packet: &CapturePacket<'_>) {
        if packet.has_discontinuity() {
            self.counters
                .discontinuities
                .fetch_add(1, Ordering::Relaxed);
        }
        if packet.is_silent() {
            self.counters
                .silent_flagged_packets
                .fetch_add(1, Ordering::Relaxed);
            self.detector.skip_silence(packet.frames());
            return;
        }
        let start_hns = self.packet_start_hns(packet);
        let sample_rate = self.sample_rate;
        let Self {
            detector,
            channels,
            detections,
            counters,
            ..
        } = self;
        detector.scan(packet.samples(*channels), &mut |offset| {
            let time_hns = start_hns + frames_to_hns(offset as u64, sample_rate);
            if detections.push(time_hns).is_err() {
                counters.count_dropped();
            }
        });
    }
}

/// Real-time render source: writes the clicks and records their hand-off.
struct ClickSource {
    generator: ClickGenerator,
    clock: QpcClock,
    writes: Producer<ClickWrite>,
    counters: Arc<CableCounters>,
}

impl FrameSource for ClickSource {
    fn fill(&mut self, output: &mut [f32], padding_frames: u32) -> bool {
        if let Some(offset) = self.generator.fill(output) {
            let write = ClickWrite {
                // Read after the buffer is complete; WASAPI takes it over right after this call.
                handoff_hns: self.clock.now_hns(),
                offset_frames: offset as u32,
                padding_frames,
            };
            if self.writes.push(write).is_err() {
                self.counters.count_dropped();
            }
        }
        true
    }
}

/// Refuses render devices that are not a virtual cable, so clicks never reach real speakers.
fn ensure_cable_render(name: &str, allow_any_render: bool) -> Result<()> {
    if allow_any_render || is_cable_name(name) {
        return Ok(());
    }
    Err(ProbeError::new(format!(
        "render device \"{name}\" does not look like a virtual cable (its name does not contain \
         \"CABLE\"); refusing to play clicks into it. Pass --allow-any-render to override."
    )))
}

/// Events drained from the audio threads, in arrival order.
#[derive(Debug, Default)]
struct Collected {
    writes: Vec<ClickWrite>,
    detections_hns: Vec<u64>,
}

struct EventQueues {
    writes: Consumer<ClickWrite>,
    detections: Consumer<u64>,
}

impl EventQueues {
    fn drain_into(&mut self, collected: &mut Collected) {
        while let Ok(write) = self.writes.pop() {
            collected.writes.push(write);
        }
        while let Ok(detection) = self.detections.pop() {
            collected.detections_hns.push(detection);
        }
    }
}

pub fn run(options: &CableLoopOptions) -> Result<()> {
    let _com = ComGuard::init_mta()?;
    let enumerator = create_enumerator()?;

    let render_endpoint = select_endpoint(&enumerator, Flow::Render, &options.render)?;
    ensure_cable_render(&render_endpoint.name, options.allow_any_render)?;
    // Exclusive mode ignores --allow-any-render: it is CABLE-only, checked before any stream opens.
    let exclusive_permit =
        exclusive_permit_if_requested(&render_endpoint, options.exclusive_render)?;
    let capture_endpoint = select_endpoint(&enumerator, Flow::Capture, &options.capture)?;
    let capture_mix = query_mix_format(&enumerator, &capture_endpoint)?;
    let render_mix = query_mix_format(&enumerator, &render_endpoint)?;

    // As in `run`, the capture device defines the internal rate and the render side converts.
    let sample_rate = capture_mix.sample_rate;
    let capture_plan = build_plan(
        capture_endpoint,
        &capture_mix,
        sample_rate,
        options.low_latency,
    );
    let render_plan = build_render_plan(
        render_endpoint,
        &render_mix,
        sample_rate,
        options.low_latency,
        exclusive_permit,
    );
    println!(
        "Playing {} click(s) into \"{}\" and listening on \"{}\" ({} mode, render stream {}).\n",
        options.seconds,
        render_plan.endpoint.name,
        capture_plan.endpoint.name,
        if options.low_latency {
            "low-latency"
        } else {
            "default-period"
        },
        if render_plan.exclusive.is_some() {
            "EXCLUSIVE, capture stays shared"
        } else {
            "shared"
        }
    );

    let clock = QpcClock::new()?;
    let stats = Arc::new(SharedStats::default());
    let counters = Arc::new(CableCounters::default());
    let (write_producer, write_consumer) = RingBuffer::<ClickWrite>::new(EVENT_QUEUE_CAPACITY);
    let (detection_producer, detection_consumer) = RingBuffer::<u64>::new(EVENT_QUEUE_CAPACITY);
    let mut queues = EventQueues {
        writes: write_consumer,
        detections: detection_consumer,
    };

    let capture_channels = usize::from(capture_plan.format.channels);
    let render_channels = usize::from(render_plan.format.channels);
    let (capture_tx, capture_rx) = mpsc::channel();
    let (render_tx, render_rx) = mpsc::channel();

    let capture_counters = Arc::clone(&counters);
    let capture_handle =
        capture::spawn_sink(capture_plan, Arc::clone(&stats), capture_tx, move |_| {
            DetectionSink {
                detector: ClickDetector::new(capture_channels, sample_rate),
                channels: capture_channels,
                sample_rate,
                clock,
                detections: detection_producer,
                counters: capture_counters,
            }
        })
        .context("spawn capture thread")?;

    let render_counters = Arc::clone(&counters);
    let click_count = options.seconds;
    let render_handle = render::spawn_source(
        render_plan,
        Arc::clone(&stats),
        render_tx,
        DEFAULT_RENDER_PERIODS,
        move |_| ClickSource {
            generator: ClickGenerator::new(render_channels, sample_rate, click_count),
            clock,
            writes: write_producer,
            counters: render_counters,
        },
    )
    .context("spawn render thread")?;
    let handles = [capture_handle, render_handle];

    let (render_report, capture_report) = match await_reports(&capture_rx, &render_rx) {
        Ok(reports) => reports,
        Err(error) => {
            stats.request_stop();
            join_threads(handles);
            return Err(error);
        }
    };
    println!("{}\n", format_stream_report(&capture_report));
    println!("{}\n", format_stream_report(&render_report));
    println!("{}\n", format_method(&render_report, &capture_report));

    let mut collected = Collected::default();
    let elapsed = listen(&mut queues, &mut collected, &stats, options.seconds);
    stats.request_stop();
    let panicked = join_threads(handles);
    queues.drain_into(&mut collected);

    let pairing = pair_clicks(&collected.writes, &collected.detections_hns, sample_rate);
    for delay in &pairing.delays {
        println!("{}", format_click_line(delay, sample_rate));
    }
    println!(
        "\n{}",
        format_summary(&CableLoopSummary {
            sample_rate,
            elapsed_seconds: elapsed.as_secs_f64(),
            clicks_written: collected.writes.len(),
            pairing: &pairing,
            packets_with_qpc: counters.packets_with_qpc.load(Ordering::Relaxed),
            packets_with_fallback: counters.packets_with_fallback.load(Ordering::Relaxed),
            silent_flagged_packets: counters.silent_flagged_packets.load(Ordering::Relaxed),
            discontinuities: counters.discontinuities.load(Ordering::Relaxed),
            dropped_events: counters.dropped_events.load(Ordering::Relaxed),
        })
    );
    check_fatal(&stats, &[Flow::Capture, Flow::Render], panicked)
}

fn await_reports(
    capture_rx: &ReportReceiver,
    render_rx: &ReportReceiver,
) -> Result<(crate::stream::StreamReport, crate::stream::StreamReport)> {
    let capture = receive_report(capture_rx, Flow::Capture)?;
    let render = receive_report(render_rx, Flow::Render)?;
    Ok((render, capture))
}

/// Drains the event queues and prints a progress line each second until the clicks and the
/// grace period are over (or an audio thread fails). Returns the time spent listening.
fn listen(
    queues: &mut EventQueues,
    collected: &mut Collected,
    stats: &SharedStats,
    seconds: u32,
) -> Duration {
    let start = Instant::now();
    let deadline = start + Duration::from_secs(u64::from(seconds)) + DETECTION_GRACE;
    let mut next_tick = start + TICK_INTERVAL;
    let mut tick = 1;
    while Instant::now() < deadline && !stats.stop_requested() {
        thread::sleep(POLL_INTERVAL);
        queues.drain_into(collected);
        if Instant::now() >= next_tick {
            println!(
                "[{tick:>3}s] clicks written {}, detected {}",
                collected.writes.len(),
                collected.detections_hns.len()
            );
            tick += 1;
            next_tick += TICK_INTERVAL;
        }
    }
    start.elapsed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cable_endpoints_are_accepted_in_any_case() {
        assert!(ensure_cable_render("CABLE Input (VB-Audio Virtual Cable)", false).is_ok());
        assert!(ensure_cable_render("cable in 16ch", false).is_ok());
    }

    #[test]
    fn other_render_devices_are_refused() {
        let error = ensure_cable_render("Headphones (Realtek Audio)", false)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Headphones (Realtek Audio)"));
        assert!(error.contains("--allow-any-render"));
    }

    #[test]
    fn the_override_allows_any_render_device() {
        assert!(ensure_cable_render("Headphones (Realtek Audio)", true).is_ok());
    }
}
