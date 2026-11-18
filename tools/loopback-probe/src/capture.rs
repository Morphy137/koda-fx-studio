//! Capture thread: activates the process-loopback client, then drains packets in real time.
//!
//! All COM objects are created and used on the capture thread (MTA). Setup may allocate; the
//! capture loop does not: it writes into a preallocated buffer and publishes statistics with
//! atomics. The only allocation that can happen in the loop is inside `windows::core::Error`
//! construction when a WASAPI call fails, after which the loop stops.

use std::ptr;
use std::slice;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient,
    IAudioClient,
};

use crate::activation::activate_process_loopback;
use crate::args::{DriveMode, LoopbackMode};
use crate::com::{ComGuard, EventHandle, MmcssRegistration, QpcClock, WaitOutcome};
use crate::error::{Context, ProbeError, Result};
use crate::format::{CaptureFormat, SampleFormat};
use crate::levels::{BlockLevels, pcm16_to_f32};
use crate::stats::{PacketRecord, PositionTracker, SharedStats, TimestampTracker};

/// Requested shared-mode buffer duration: 20 ms, as in Microsoft's ApplicationLoopback sample.
pub const BUFFER_DURATION_HNS: i64 = 200_000;
/// Event wait timeout; also bounds how long a stop request can take to be noticed.
const EVENT_WAIT_TIMEOUT_MS: u32 = 100;
const POLL_INTERVAL: Duration = Duration::from_millis(5);
/// Extra room in the WAV buffer beyond the requested duration (stop latency, clock drift).
const BUFFER_MARGIN_SECONDS: u32 = 1;

#[derive(Debug, Clone, Copy)]
pub struct CaptureRequest {
    pub pid: u32,
    pub mode: LoopbackMode,
    pub format: CaptureFormat,
    pub drive: DriveMode,
    pub seconds: u32,
}

/// What the capture thread learned while opening the stream (reported, not acted upon).
#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub stream_flags: u32,
    pub buffer_frames: u32,
    pub device_period: std::result::Result<(i64, i64), String>,
    pub stream_latency: std::result::Result<i64, String>,
    pub mmcss: std::result::Result<(), String>,
    pub started_at: Instant,
}

pub struct CaptureOutput {
    pub samples: Vec<f32>,
    pub stopped_at: Instant,
}

pub struct RunningCapture {
    pub info: StreamInfo,
    pub stats: Arc<SharedStats>,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<CaptureOutput>,
}

impl RunningCapture {
    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    pub fn stop(self) -> Result<CaptureOutput> {
        self.stop.store(true, Ordering::Release);
        self.thread
            .join()
            .map_err(|_| ProbeError::new("capture thread panicked"))
    }
}

/// Spawns the capture thread and waits until the stream has started (or failed to).
pub fn start(request: CaptureRequest) -> Result<RunningCapture> {
    let stats = Arc::new(SharedStats::default());
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
    let thread = {
        let stats = Arc::clone(&stats);
        let stop = Arc::clone(&stop);
        thread::Builder::new()
            .name("loopback-capture".to_owned())
            .spawn(move || capture_thread(request, &stats, &stop, &ready_sender))
            .context("spawn capture thread")?
    };
    let info = match ready_receiver.recv() {
        Ok(Ok(info)) => info,
        Ok(Err(error)) => {
            let _ = thread.join();
            return Err(error);
        }
        Err(_) => return Err(ProbeError::new("capture thread exited before starting")),
    };
    Ok(RunningCapture {
        info,
        stats,
        stop,
        thread,
    })
}

struct OpenStream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: Option<EventHandle>,
    stream_flags: u32,
    buffer_frames: u32,
}

fn capture_thread(
    request: CaptureRequest,
    stats: &SharedStats,
    stop: &AtomicBool,
    ready: &SyncSender<Result<StreamInfo>>,
) -> CaptureOutput {
    let empty_output = || CaptureOutput {
        samples: Vec::new(),
        stopped_at: Instant::now(),
    };
    let setup = ComGuard::init_mta().and_then(|com| {
        let stream = open_stream(&request)?;
        let clock = QpcClock::new()?;
        Ok((com, stream, clock))
    });
    let (_com, stream, clock) = match setup {
        Ok(prepared) => prepared,
        Err(error) => {
            let _ = ready.send(Err(error));
            return empty_output();
        }
    };

    let mut sink = SampleSink::preallocate(sink_capacity(&request));
    let mmcss = MmcssRegistration::register_pro_audio();
    let started_at = Instant::now();
    // SAFETY: plain COM call on an initialised client.
    if let Err(error) = unsafe { stream.client.Start() } {
        let _ = ready.send(Err(ProbeError::from(error)).context("IAudioClient::Start"));
        return empty_output();
    }
    let info = StreamInfo {
        stream_flags: stream.stream_flags,
        buffer_frames: stream.buffer_frames,
        device_period: query_device_period(&stream.client),
        stream_latency: query_stream_latency(&stream.client),
        mmcss: mmcss.as_ref().map(|_| ()).map_err(ToString::to_string),
        started_at,
    };
    let _ = ready.send(Ok(info));

    run_capture_loop(&stream, &request, &mut sink, stats, stop, clock);

    let stopped_at = Instant::now();
    // SAFETY: plain COM call on a started client.
    let _ = unsafe { stream.client.Stop() };
    drop(mmcss);
    CaptureOutput {
        samples: sink.into_samples(),
        stopped_at,
    }
}

fn sink_capacity(request: &CaptureRequest) -> usize {
    let seconds = (request.seconds + BUFFER_MARGIN_SECONDS) as usize;
    seconds * request.format.sample_rate as usize * usize::from(request.format.channels)
}

fn stream_flags(drive: DriveMode) -> u32 {
    match drive {
        DriveMode::Event => AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        DriveMode::Polling => AUDCLNT_STREAMFLAGS_LOOPBACK,
    }
}

fn open_stream(request: &CaptureRequest) -> Result<OpenStream> {
    let client = activate_process_loopback(request.pid, request.mode)?;
    let wave_format = request.format.to_waveformatex();
    let flags = stream_flags(request.drive);
    // SAFETY: `wave_format` is a fully initialised WAVEFORMATEX that outlives the call; shared
    // mode only; no session GUID.
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            flags,
            BUFFER_DURATION_HNS,
            0,
            &wave_format,
            None,
        )
    }
    .context(&format!(
        "IAudioClient::Initialize({}, flags 0x{flags:08X})",
        request.format.describe()
    ))?;

    let event = match request.drive {
        DriveMode::Event => Some(attach_event(&client)?),
        DriveMode::Polling => None,
    };
    // SAFETY: plain COM call on an initialised client.
    let buffer_frames = unsafe { client.GetBufferSize() }.context("IAudioClient::GetBufferSize")?;
    // SAFETY: plain COM call on an initialised client; the service type is fixed by the generic.
    let capture: IAudioCaptureClient =
        unsafe { client.GetService() }.context("GetService(IAudioCaptureClient)")?;
    Ok(OpenStream {
        client,
        capture,
        event,
        stream_flags: flags,
        buffer_frames,
    })
}

fn attach_event(client: &IAudioClient) -> Result<EventHandle> {
    let event = EventHandle::create()?;
    // SAFETY: the event handle stays valid for as long as the stream (both live in `OpenStream`).
    unsafe { client.SetEventHandle(event.handle()) }.context("IAudioClient::SetEventHandle")?;
    Ok(event)
}

fn query_device_period(client: &IAudioClient) -> std::result::Result<(i64, i64), String> {
    let mut default_period = 0i64;
    let mut minimum_period = 0i64;
    // SAFETY: both out-pointers are valid locals for the duration of the call.
    unsafe { client.GetDevicePeriod(Some(&mut default_period), Some(&mut minimum_period)) }
        .map(|()| (default_period, minimum_period))
        .map_err(|error| ProbeError::from(error).to_string())
}

fn query_stream_latency(client: &IAudioClient) -> std::result::Result<i64, String> {
    // SAFETY: plain COM getter on an initialised client.
    unsafe { client.GetStreamLatency() }.map_err(|error| ProbeError::from(error).to_string())
}

// ---------------------------------------------------------------------------------------------
// Real-time section: no allocation, no locks, no I/O, no printing, no panics.
// ---------------------------------------------------------------------------------------------

fn run_capture_loop(
    stream: &OpenStream,
    request: &CaptureRequest,
    sink: &mut SampleSink,
    stats: &SharedStats,
    stop: &AtomicBool,
    clock: QpcClock,
) {
    let reader = PacketReader {
        capture: &stream.capture,
        format: request.format,
        clock,
    };
    let mut trackers = GapTrackers {
        positions: PositionTracker::default(),
        timestamps: TimestampTracker::new(request.format.sample_rate),
    };
    while !stop.load(Ordering::Acquire) {
        if !wait_for_data(stream.event.as_ref(), stats) {
            stats.record_stream_error(WAIT_FAILED_MARKER);
            return;
        }
        match drain_packets(&reader, sink, &mut trackers, stats) {
            Ok(had_data) => stats.record_wakeup(had_data),
            Err(hresult) => {
                stats.record_stream_error(hresult);
                return;
            }
        }
    }
}

/// Marker stored as "stream error" when `WaitForSingleObject` itself fails (`E_FAIL`).
pub const WAIT_FAILED_MARKER: i32 = 0x8000_4005_u32 as i32;

/// Returns `false` only if waiting failed irrecoverably.
fn wait_for_data(event: Option<&EventHandle>, stats: &SharedStats) -> bool {
    let Some(event) = event else {
        thread::sleep(POLL_INTERVAL);
        return true;
    };
    match event.wait(EVENT_WAIT_TIMEOUT_MS) {
        WaitOutcome::Signaled => true,
        WaitOutcome::TimedOut => {
            stats.record_wait_timeout();
            true
        }
        WaitOutcome::Failed => false,
    }
}

/// Borrowed view of what the loop needs to read packets.
struct PacketReader<'a> {
    capture: &'a IAudioCaptureClient,
    format: CaptureFormat,
    clock: QpcClock,
}

/// Per-stream continuity trackers (device position and QPC timestamps).
struct GapTrackers {
    positions: PositionTracker,
    timestamps: TimestampTracker,
}

/// Reads every pending packet. Returns whether any data was available, or the failing HRESULT.
fn drain_packets(
    reader: &PacketReader<'_>,
    sink: &mut SampleSink,
    trackers: &mut GapTrackers,
    stats: &SharedStats,
) -> std::result::Result<bool, i32> {
    let mut had_data = false;
    loop {
        // SAFETY: plain COM call on a started capture client.
        let pending =
            unsafe { reader.capture.GetNextPacketSize() }.map_err(|error| error.code().0)?;
        if pending == 0 {
            return Ok(had_data);
        }
        had_data = true;
        let record = read_one_packet(reader, sink, trackers)?;
        stats.record_packet(&record);
    }
}

fn read_one_packet(
    reader: &PacketReader<'_>,
    sink: &mut SampleSink,
    trackers: &mut GapTrackers,
) -> std::result::Result<PacketRecord, i32> {
    let PacketReader {
        capture,
        format,
        clock,
    } = *reader;
    let mut data: *mut u8 = ptr::null_mut();
    let mut frames = 0u32;
    let mut flags = 0u32;
    let mut device_position = 0u64;
    let mut qpc_position_hns = 0u64;
    // SAFETY: every out-pointer is a valid local for the duration of the call.
    unsafe {
        capture.GetBuffer(
            &mut data,
            &mut frames,
            &mut flags,
            Some(&mut device_position),
            Some(&mut qpc_position_hns),
        )
    }
    .map_err(|error| error.code().0)?;
    let read_at_hns = clock.now_hns();
    let position_gap_frames = trackers.positions.observe(device_position, frames);
    let timestamp_gap_hns = trackers.timestamps.observe(qpc_position_hns, frames);

    let packet = PacketFlags::from_bits(flags);
    let sample_count = frames as usize * usize::from(format.channels);
    let (levels, frames_not_stored) = if packet.silent || data.is_null() {
        (
            BlockLevels::default(),
            sink.push_silence(sample_count, format.channels),
        )
    } else {
        // SAFETY: WASAPI guarantees `data` points at `frames` frames in the negotiated format,
        // valid until ReleaseBuffer below.
        unsafe { consume_samples(data, sample_count, format, sink) }
    };

    // SAFETY: releases exactly the frames obtained from the matching GetBuffer.
    unsafe { capture.ReleaseBuffer(frames) }.map_err(|error| error.code().0)?;

    Ok(PacketRecord {
        frames,
        levels,
        silent_flag: packet.silent,
        discontinuity: packet.discontinuity,
        timestamp_error: packet.timestamp_error,
        read_latency_hns: (!packet.timestamp_error)
            .then(|| read_at_hns?.checked_sub(qpc_position_hns))
            .flatten(),
        frames_not_stored,
        position_gap_frames,
        timestamp_gap_hns,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PacketFlags {
    silent: bool,
    discontinuity: bool,
    timestamp_error: bool,
}

impl PacketFlags {
    fn from_bits(flags: u32) -> Self {
        // The flag constants are small positive i32 newtypes; the casts are lossless.
        let has = |flag: i32| flags & flag as u32 != 0;
        Self {
            silent: has(AUDCLNT_BUFFERFLAGS_SILENT.0),
            discontinuity: has(AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0),
            timestamp_error: has(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0),
        }
    }
}

/// # Safety
/// `data` must point at `sample_count` readable, properly aligned samples of `format`.
unsafe fn consume_samples(
    data: *const u8,
    sample_count: usize,
    format: CaptureFormat,
    sink: &mut SampleSink,
) -> (BlockLevels, u32) {
    match format.sample_format {
        SampleFormat::Float32 => {
            // SAFETY: guaranteed by the caller.
            let samples = unsafe { slice::from_raw_parts(data.cast::<f32>(), sample_count) };
            sink.push_samples(samples.iter().copied(), format.channels)
        }
        SampleFormat::Pcm16 => {
            // SAFETY: guaranteed by the caller.
            let samples = unsafe { slice::from_raw_parts(data.cast::<i16>(), sample_count) };
            sink.push_samples(
                samples.iter().map(|&sample| pcm16_to_f32(sample)),
                format.channels,
            )
        }
    }
}

/// Preallocated interleaved f32 buffer filled by the capture loop.
pub struct SampleSink {
    buffer: Vec<f32>,
    written: usize,
}

impl SampleSink {
    /// Allocates and touches every page up front so the real-time loop never page-faults on it.
    pub fn preallocate(capacity: usize) -> Self {
        let mut buffer = Vec::with_capacity(capacity);
        buffer.resize(capacity, 0.0);
        Self { buffer, written: 0 }
    }

    /// Stores the samples while they fit; returns their levels and the frames that did not fit.
    pub fn push_samples(
        &mut self,
        samples: impl ExactSizeIterator<Item = f32>,
        channels: u16,
    ) -> (BlockLevels, u32) {
        let mut levels = BlockLevels::default();
        let total = samples.len();
        let mut stored = 0usize;
        for sample in samples {
            levels.accumulate(sample);
            if let Some(slot) = self.buffer.get_mut(self.written) {
                *slot = sample;
                self.written += 1;
                stored += 1;
            }
        }
        (levels, frames_of(total - stored, channels))
    }

    pub fn push_silence(&mut self, sample_count: usize, channels: u16) -> u32 {
        let available = self.buffer.len() - self.written;
        let stored = sample_count.min(available);
        // The buffer was zero-filled at allocation and never rewritten behind `written`.
        self.written += stored;
        frames_of(sample_count - stored, channels)
    }

    pub fn into_samples(mut self) -> Vec<f32> {
        self.buffer.truncate(self.written);
        self.buffer
    }
}

fn frames_of(samples: usize, channels: u16) -> u32 {
    u32::try_from(samples / usize::from(channels.max(1))).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sink_stores_until_full_and_counts_overflow() {
        let mut sink = SampleSink::preallocate(4);
        let (levels, dropped) = sink.push_samples([0.5, -0.5].into_iter(), 2);
        assert_eq!(levels.peak, 0.5);
        assert_eq!(dropped, 0);
        let (_, dropped) = sink.push_samples([0.1, 0.2, 0.3, 0.4].into_iter(), 2);
        assert_eq!(dropped, 1);
        assert_eq!(sink.into_samples(), vec![0.5, -0.5, 0.1, 0.2]);
    }

    #[test]
    fn silence_advances_the_sink_with_zeros() {
        let mut sink = SampleSink::preallocate(6);
        sink.push_samples([1.0, 1.0].into_iter(), 2);
        assert_eq!(sink.push_silence(6, 2), 1);
        assert_eq!(sink.into_samples(), vec![1.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn packet_flags_are_decoded() {
        let flags = PacketFlags::from_bits(0b111);
        assert!(flags.silent && flags.discontinuity && flags.timestamp_error);
        assert_eq!(
            PacketFlags::from_bits(0),
            PacketFlags {
                silent: false,
                discontinuity: false,
                timestamp_error: false
            }
        );
    }

    #[test]
    fn sink_capacity_covers_duration_plus_margin() {
        let request = CaptureRequest {
            pid: 1,
            mode: LoopbackMode::Include,
            format: CaptureFormat::stereo(SampleFormat::Float32, 48_000),
            drive: DriveMode::Event,
            seconds: 5,
        };
        assert_eq!(sink_capacity(&request), 6 * 48_000 * 2);
    }

    #[test]
    fn event_mode_adds_the_event_callback_flag() {
        assert_eq!(
            stream_flags(DriveMode::Event),
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        );
        assert_eq!(
            stream_flags(DriveMode::Polling),
            AUDCLNT_STREAMFLAGS_LOOPBACK
        );
    }
}
