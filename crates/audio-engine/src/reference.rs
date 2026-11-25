//! Far-end reference for the echo canceller: what the PC plays, minus Koda FX itself.
//!
//! A dedicated thread opens a **process loopback** that excludes this process tree
//! (`PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE`), so the voice monitor and the soundboard
//! never reach the reference (they would be cancelled from the user's own voice). Process
//! loopback is independent of the output device: it captures every other process on every
//! render endpoint, so the reference follows the Windows default output (and any other device)
//! without reopening anything.
//!
//! Each packet is pushed, as 48 kHz float, into a [`ReferenceSink`] (the echo canceller's
//! lock-free ring). Gaps in the loopback clock (Phase 0: ~20 ms skipped without a discontinuity
//! flag when another process opens a stream) are detected from the QPC timestamps and filled with
//! silence, so the reference timeline seen by the canceller stays continuous and the echo path
//! delay does not jump. If the loopback cannot be opened or fails, the thread retries with
//! backoff and the sink is told the stream is closed (the canceller then has nothing to cancel).
//!
//! The streaming loop does not allocate, lock or log; failures surface through atomics in
//! [`ReferenceCaptureStatus`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::error::hresult_bits;
use crate::format::ENGINE_SAMPLE_RATE;
use crate::sys::{LoopbackStream, WaitOutcome};
use crate::threads::{EVENT_WAIT_TIMEOUT_MS, enter_realtime_thread};

/// Channels requested from the loopback (Windows downmixes or upmixes to this).
const LOOPBACK_CHANNELS: u16 = 2;
const FIRST_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(10);
/// A stream that ran this long resets the retry backoff.
const HEALTHY_RUN: Duration = Duration::from_secs(5);
const STOP_POLL: Duration = Duration::from_millis(100);
const HNS_PER_SECOND: u64 = 10_000_000;
/// Timestamp jitter tolerated before a gap is filled (2 ms).
const GAP_TOLERANCE_HNS: u64 = 20_000;
/// Longest gap filled with silence (1 s); a longer one is a stall, not a clock skip.
const MAX_GAP_HNS: u64 = HNS_PER_SECOND;
const E_FAIL_BITS: u32 = 0x8000_4005;

/// Where the loopback audio goes. Implemented by the echo canceller's ring producer; called on
/// the capture thread, so implementations must not allocate, lock or block.
pub trait ReferenceSink: Send + 'static {
    /// Interleaved 48 kHz float frames.
    fn push_interleaved(&mut self, samples: &[f32], channels: usize);
    /// Frames of silence (a silent packet or a filled clock gap).
    fn push_silence(&mut self, frames: usize);
    /// Whether a loopback stream is currently delivering audio.
    fn set_stream_open(&mut self, open: bool);
}

/// What the reference thread is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceCaptureState {
    /// Opening the loopback stream.
    Opening,
    /// Streaming.
    Running,
    /// The stream could not be opened or failed; waiting to retry (see the last error).
    Retrying,
    /// The thread ended (stop requested).
    Stopped,
}

impl ReferenceCaptureState {
    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Opening,
            1 => Self::Running,
            2 => Self::Retrying,
            _ => Self::Stopped,
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Opening => 0,
            Self::Running => 1,
            Self::Retrying => 2,
            Self::Stopped => 3,
        }
    }
}

/// Lock-free status of the reference thread, readable from any thread.
#[derive(Debug, Default)]
pub struct ReferenceCaptureStatus {
    state: AtomicU8,
    last_error_hresult: AtomicU32,
    gaps_filled: AtomicU64,
    streams_opened: AtomicU64,
}

impl ReferenceCaptureStatus {
    pub fn state(&self) -> ReferenceCaptureState {
        ReferenceCaptureState::from_u8(self.state.load(Ordering::Relaxed))
    }

    /// HRESULT of the last failure (0 if none).
    pub fn last_error_hresult(&self) -> u32 {
        self.last_error_hresult.load(Ordering::Relaxed)
    }

    /// Clock gaps filled with silence since the thread started.
    pub fn gaps_filled(&self) -> u64 {
        self.gaps_filled.load(Ordering::Relaxed)
    }

    /// Loopback streams opened since the thread started (more than one means it recovered).
    pub fn streams_opened(&self) -> u64 {
        self.streams_opened.load(Ordering::Relaxed)
    }

    fn set_state(&self, state: ReferenceCaptureState) {
        self.state.store(state.as_u8(), Ordering::Relaxed);
    }

    fn record_error(&self, hresult: u32) {
        self.last_error_hresult.store(hresult, Ordering::Relaxed);
    }
}

/// The running reference thread. Stopping it returns the sink.
pub struct ReferenceCapture<S: ReferenceSink> {
    stop: Arc<AtomicBool>,
    status: Arc<ReferenceCaptureStatus>,
    handle: JoinHandle<Option<S>>,
}

impl<S: ReferenceSink> ReferenceCapture<S> {
    /// Spawns the thread. On a spawn failure the sink is handed back.
    pub fn start(sink: S) -> Result<Self, S> {
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(ReferenceCaptureStatus::default());
        // The sink must survive a failed spawn, so it travels through a channel after it.
        let (hand_off, receiver) = std::sync::mpsc::channel::<S>();
        let spawned = {
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            thread::Builder::new()
                .name("fs-echo-reference".to_owned())
                .spawn(move || {
                    let mut sink = receiver.recv().ok()?;
                    thread_main(&mut sink, &stop, &status);
                    Some(sink)
                })
        };
        match spawned {
            Ok(handle) => {
                if let Err(std::sync::mpsc::SendError(sink)) = hand_off.send(sink) {
                    return Err(sink);
                }
                Ok(Self {
                    stop,
                    status,
                    handle,
                })
            }
            // The closure never ran: the sink is still ours.
            Err(_) => Err(sink),
        }
    }

    pub fn status(&self) -> &Arc<ReferenceCaptureStatus> {
        &self.status
    }

    /// Stops and joins the thread. `None` only if the thread panicked (the sink is lost).
    pub fn stop(self) -> Option<S> {
        self.stop.store(true, Ordering::Relaxed);
        self.handle.join().ok().flatten()
    }
}

fn thread_main<S: ReferenceSink>(sink: &mut S, stop: &AtomicBool, status: &ReferenceCaptureStatus) {
    let _realtime = match enter_realtime_thread() {
        Ok(realtime) => realtime,
        Err(error) => {
            status.record_error(error.hresult().unwrap_or(E_FAIL_BITS));
            status.set_state(ReferenceCaptureState::Stopped);
            return;
        }
    };
    let pid = std::process::id();
    let mut retry = FIRST_RETRY;
    while !stop.load(Ordering::Relaxed) {
        status.set_state(ReferenceCaptureState::Opening);
        match LoopbackStream::open_excluding(pid, ENGINE_SAMPLE_RATE, LOOPBACK_CHANNELS) {
            Ok(stream) => {
                let started = Instant::now();
                status.streams_opened.fetch_add(1, Ordering::Relaxed);
                if let Err(hresult) = stream_until_stopped(&stream, sink, stop, status) {
                    status.record_error(hresult);
                }
                sink.set_stream_open(false);
                if started.elapsed() >= HEALTHY_RUN {
                    retry = FIRST_RETRY;
                }
            }
            Err(error) => status.record_error(error.hresult().unwrap_or(E_FAIL_BITS)),
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
        status.set_state(ReferenceCaptureState::Retrying);
        sleep_unless_stopped(retry, stop);
        retry = (retry * 2).min(MAX_RETRY);
    }
    status.set_state(ReferenceCaptureState::Stopped);
}

fn sleep_unless_stopped(duration: Duration, stop: &AtomicBool) {
    let deadline = Instant::now() + duration;
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        thread::sleep(STOP_POLL.min(deadline - now));
    }
}

/// Real-time section: no allocation, no locks, no logging. Returns the failing HRESULT.
fn stream_until_stopped<S: ReferenceSink>(
    stream: &LoopbackStream,
    sink: &mut S,
    stop: &AtomicBool,
    status: &ReferenceCaptureStatus,
) -> Result<(), u32> {
    stream.start().map_err(|error| hresult_bits(&error))?;
    sink.set_stream_open(true);
    status.set_state(ReferenceCaptureState::Running);
    let mut gaps = GapTracker::default();
    let channels = usize::from(LOOPBACK_CHANNELS);
    while !stop.load(Ordering::Relaxed) {
        if stream.event().wait(EVENT_WAIT_TIMEOUT_MS) == WaitOutcome::Failed {
            return Err(E_FAIL_BITS);
        }
        while stream
            .next_packet_frames()
            .map_err(|error| hresult_bits(&error))?
            > 0
        {
            let Some(packet) = stream.acquire().map_err(|error| hresult_bits(&error))? else {
                break;
            };
            let missing = gaps.observe(packet.qpc_position_hns(), packet.frames());
            if missing > 0 {
                sink.push_silence(missing);
                status.gaps_filled.fetch_add(1, Ordering::Relaxed);
            }
            if packet.is_silent() {
                sink.push_silence(packet.frames());
            } else {
                sink.push_interleaved(packet.samples(channels), channels);
            }
        }
    }
    Ok(())
}

/// Finds frames missing between consecutive packets from their QPC timestamps.
#[derive(Debug, Default)]
struct GapTracker {
    expected_next_hns: Option<u64>,
}

impl GapTracker {
    /// Frames missing before a packet of `frames` frames stamped `qpc_hns`.
    fn observe(&mut self, qpc_hns: Option<u64>, frames: usize) -> usize {
        let Some(qpc_hns) = qpc_hns else {
            self.expected_next_hns = None;
            return 0;
        };
        let missing = match self.expected_next_hns {
            Some(expected) if qpc_hns > expected + GAP_TOLERANCE_HNS => {
                let gap_hns = (qpc_hns - expected).min(MAX_GAP_HNS);
                usize::try_from(gap_hns * u64::from(ENGINE_SAMPLE_RATE) / HNS_PER_SECOND)
                    .unwrap_or(0)
            }
            _ => 0,
        };
        self.expected_next_hns =
            Some(qpc_hns + frames as u64 * HNS_PER_SECOND / u64::from(ENGINE_SAMPLE_RATE));
        missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKET: usize = 480;
    const PACKET_HNS: u64 = 100_000;

    #[test]
    fn contiguous_packets_have_no_gap() {
        let mut tracker = GapTracker::default();
        assert_eq!(tracker.observe(Some(1_000_000), PACKET), 0);
        assert_eq!(tracker.observe(Some(1_000_000 + PACKET_HNS), PACKET), 0);
        // Jitter below the tolerance is ignored.
        assert_eq!(
            tracker.observe(Some(1_000_000 + 2 * PACKET_HNS + 5_000), PACKET),
            0
        );
    }

    #[test]
    fn a_skipped_clock_is_measured_in_frames() {
        let mut tracker = GapTracker::default();
        tracker.observe(Some(0), PACKET);
        // 20 ms skipped.
        assert_eq!(tracker.observe(Some(PACKET_HNS + 200_000), PACKET), 960);
    }

    #[test]
    fn long_stalls_and_timestamp_errors_are_bounded() {
        let mut tracker = GapTracker::default();
        tracker.observe(Some(0), PACKET);
        assert_eq!(
            tracker.observe(Some(PACKET_HNS + 50 * HNS_PER_SECOND), PACKET),
            ENGINE_SAMPLE_RATE as usize
        );
        assert_eq!(tracker.observe(None, PACKET), 0);
        assert_eq!(
            tracker.observe(Some(u64::MAX / 2), PACKET),
            0,
            "no reference after an error"
        );
    }

    #[test]
    fn states_round_trip() {
        for state in [
            ReferenceCaptureState::Opening,
            ReferenceCaptureState::Running,
            ReferenceCaptureState::Retrying,
            ReferenceCaptureState::Stopped,
        ] {
            assert_eq!(ReferenceCaptureState::from_u8(state.as_u8()), state);
        }
    }

    struct CountingSink {
        frames: usize,
        open: bool,
    }

    impl ReferenceSink for CountingSink {
        fn push_interleaved(&mut self, samples: &[f32], channels: usize) {
            self.frames += samples.len() / channels;
        }
        fn push_silence(&mut self, frames: usize) {
            self.frames += frames;
        }
        fn set_stream_open(&mut self, open: bool) {
            self.open = open;
        }
    }

    /// Opens the real process loopback for two seconds. Run by hand on Windows 10 2004+.
    #[test]
    #[ignore = "needs the Windows audio stack"]
    fn reference_capture_live() {
        let capture = ReferenceCapture::start(CountingSink {
            frames: 0,
            open: false,
        })
        .unwrap_or_else(|_| panic!("spawn"));
        thread::sleep(Duration::from_secs(2));
        let status = Arc::clone(capture.status());
        assert_eq!(status.state(), ReferenceCaptureState::Running);
        let sink = capture.stop().expect("joined");
        assert!(!sink.open, "the stream is closed after a stop");
        println!(
            "captured {} frames in 2 s, {} gaps filled",
            sink.frames,
            status.gaps_filled()
        );
        assert!(sink.frames > 80_000, "{} frames", sink.frames);
    }
}
