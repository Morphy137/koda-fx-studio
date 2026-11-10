//! The `mute-watch` command: shows how the microphone's physical touch-mute reaches the PC.
//!
//! Two independent observations run side by side:
//! - the main thread polls `IAudioEndpointVolume` (read-only getters) every 50 ms;
//! - a capture thread analyses the audio in 100 ms windows (peak per channel, exact zeros,
//!   bit-identical channels) and hands every completed window to the main thread through a
//!   preallocated SPSC queue.
//!
//! Only the main thread prints. Nothing is ever written to the device and nothing is rendered.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::args::MuteWatchOptions;
use crate::capture::{self, PacketSink};
use crate::error::{Context, Result};
use crate::flow::Flow;
use crate::mute_report::{
    ChangeDetector, MuteWatchSummary, SignalTally, format_identical_line, format_silence_line,
    format_summary, format_volume_line, window_ms,
};
use crate::plan::{build_plan, query_mix_format, select_endpoint};
use crate::report::format_stream_report;
use crate::stats::SharedStats;
use crate::stream::OpenedStream;
use crate::wasapi::{
    CapturePacket, ComGuard, EndpointVolume, VolumeState, create_enumerator, open_endpoint,
};
use crate::window::{WindowAnalyzer, WindowStats};
use crate::workers::{check_fatal, join_threads, receive_report};

/// How often the endpoint volume and the window queue are polled.
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const WINDOWS_PER_SECOND: u32 = 10;
/// Queue capacity in windows: several minutes of audio even if the main thread stalls.
const WINDOW_QUEUE_CAPACITY: usize = 8_192;

/// A completed analysis window with the instant the capture thread finished it.
#[derive(Debug, Clone, Copy)]
struct TimedWindow {
    completed_at: Instant,
    stats: WindowStats,
}

/// Counters published by the capture thread through relaxed atomics.
#[derive(Debug, Default)]
struct CaptureCounters {
    silent_flagged_packets: AtomicU64,
    discontinuities: AtomicU64,
    dropped_windows: AtomicU64,
}

/// Real-time sink: analyses packets into windows; no allocation, locks, printing or panics.
struct WindowSink {
    analyzer: WindowAnalyzer,
    channels: usize,
    windows: Producer<TimedWindow>,
    counters: Arc<CaptureCounters>,
}

impl PacketSink for WindowSink {
    fn on_packet(&mut self, packet: &CapturePacket<'_>) {
        if packet.has_discontinuity() {
            self.counters
                .discontinuities
                .fetch_add(1, Ordering::Relaxed);
        }
        let Self {
            analyzer,
            channels,
            windows,
            counters,
        } = self;
        let mut publish = |stats: WindowStats| {
            let window = TimedWindow {
                completed_at: Instant::now(),
                stats,
            };
            if windows.push(window).is_err() {
                counters.dropped_windows.fetch_add(1, Ordering::Relaxed);
            }
        };
        if packet.is_silent() {
            counters
                .silent_flagged_packets
                .fetch_add(1, Ordering::Relaxed);
            analyzer.push_silence(packet.frames(), &mut publish);
        } else {
            analyzer.push(packet.samples(*channels), &mut publish);
        }
    }
}

/// Main-thread state: change detection, tallies and the lines printed.
struct Watcher {
    start: Instant,
    volume: EndpointVolume,
    volume_state: ChangeDetector<VolumeState>,
    last_volume: Option<VolumeState>,
    volume_error_reported: bool,
    mute_changes: u64,
    volume_changes: u64,
    volume_read_errors: u64,
    tally: SignalTally,
    windows: Consumer<TimedWindow>,
}

impl Watcher {
    fn poll_volume(&mut self) {
        let elapsed = self.start.elapsed();
        match self.volume.read() {
            Ok(state) => {
                self.volume_error_reported = false;
                self.record_volume(elapsed, state);
            }
            Err(error) => {
                self.volume_read_errors += 1;
                if !self.volume_error_reported {
                    self.volume_error_reported = true;
                    println!(
                        "[{:>8.3}s] endpoint  read error: {error}",
                        elapsed.as_secs_f64()
                    );
                }
            }
        }
    }

    fn record_volume(&mut self, elapsed: Duration, state: VolumeState) {
        let Some(change) = self.volume_state.observe(state) else {
            return;
        };
        if let Some(previous) = self.last_volume {
            if previous.muted == state.muted {
                self.volume_changes += 1;
            } else {
                self.mute_changes += 1;
            }
        }
        self.last_volume = Some(state);
        println!("{}", format_volume_line(elapsed, &change));
    }

    fn drain_windows(&mut self) {
        while let Ok(window) = self.windows.pop() {
            let elapsed = window.completed_at.saturating_duration_since(self.start);
            let changes = self.tally.observe(&window.stats);
            if let Some(change) = changes.silence {
                println!("{}", format_silence_line(elapsed, &change, &window.stats));
            }
            if let Some(change) = changes.identical {
                println!("{}", format_identical_line(elapsed, &change));
            }
        }
    }
}

pub fn run(options: &MuteWatchOptions) -> Result<()> {
    let _com = ComGuard::init_mta()?;
    let enumerator = create_enumerator()?;
    let endpoint = select_endpoint(&enumerator, Flow::Capture, &options.capture)?;
    let mix = query_mix_format(&enumerator, &endpoint)?;
    let volume = EndpointVolume::open(&open_endpoint(&enumerator, &endpoint.id)?)?;

    println!(
        "Watching \"{}\" for {} s (read-only: endpoint mute/volume getters and a shared-mode capture, nothing is rendered).",
        endpoint.name, options.seconds
    );
    println!("Touch the microphone's mute button now; lines appear whenever something changes.\n");

    let sample_rate = mix.sample_rate;
    let channels = usize::from(mix.channels);
    let window_frames = (sample_rate / WINDOWS_PER_SECOND) as usize;
    let plan = build_plan(endpoint, &mix, sample_rate, false);

    let stats = Arc::new(SharedStats::default());
    let counters = Arc::new(CaptureCounters::default());
    let (producer, consumer) = RingBuffer::<TimedWindow>::new(WINDOW_QUEUE_CAPACITY);
    let (report_tx, report_rx) = mpsc::channel();
    let sink_counters = Arc::clone(&counters);
    let handle = capture::spawn_sink(
        plan,
        Arc::clone(&stats),
        report_tx,
        move |_: &OpenedStream| WindowSink {
            analyzer: WindowAnalyzer::new(channels, window_frames),
            channels,
            windows: producer,
            counters: sink_counters,
        },
    )
    .context("spawn capture thread")?;

    let report = match receive_report(&report_rx, Flow::Capture) {
        Ok(report) => report,
        Err(error) => {
            stats.request_stop();
            join_threads([handle]);
            return Err(error);
        }
    };
    println!("{}\n", format_stream_report(&report));

    let mut watcher = Watcher {
        start: Instant::now(),
        volume,
        volume_state: ChangeDetector::new(),
        last_volume: None,
        volume_error_reported: false,
        mute_changes: 0,
        volume_changes: 0,
        volume_read_errors: 0,
        tally: SignalTally::new(),
        windows: consumer,
    };
    watch(&mut watcher, &stats, options.seconds);
    let elapsed_seconds = watcher.start.elapsed().as_secs_f64();

    stats.request_stop();
    let panicked = join_threads([handle]);
    watcher.drain_windows();

    println!(
        "\n{}",
        format_summary(&MuteWatchSummary {
            elapsed_seconds,
            window_ms: window_ms(window_frames, sample_rate),
            tally: &watcher.tally,
            mute_changes: watcher.mute_changes,
            volume_changes: watcher.volume_changes,
            volume_read_errors: watcher.volume_read_errors,
            silent_flagged_packets: counters.silent_flagged_packets.load(Ordering::Relaxed),
            discontinuities: counters.discontinuities.load(Ordering::Relaxed),
            dropped_windows: counters.dropped_windows.load(Ordering::Relaxed),
        })
    );
    check_fatal(&stats, &[Flow::Capture], panicked)
}

/// Polls until the duration elapses or the capture thread stops on an error.
fn watch(watcher: &mut Watcher, stats: &SharedStats, seconds: u32) {
    let deadline = watcher.start + Duration::from_secs(u64::from(seconds));
    let mut next_poll = watcher.start;
    while Instant::now() < deadline && !stats.stop_requested() {
        watcher.poll_volume();
        watcher.drain_windows();
        next_poll += POLL_INTERVAL;
        thread::sleep(next_poll.saturating_duration_since(Instant::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_a_tenth_of_a_second() {
        assert_eq!((48_000 / WINDOWS_PER_SECOND) as usize, 4_800);
    }

    #[test]
    fn queue_holds_minutes_of_windows() {
        let minutes = WINDOW_QUEUE_CAPACITY as u32 / WINDOWS_PER_SECOND / 60;
        assert!(minutes >= 10);
    }
}
