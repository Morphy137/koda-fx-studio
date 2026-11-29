//! The echo canceller processor: WebRTC AEC3 (through `sonora`) fed with the aligned reference.
//!
//! # Frames and latency
//!
//! AEC3 works on 10 ms frames ([`FRAME_SIZE`] = 480 at 48 kHz). As with the RNNoise wrapper the
//! mode is chosen in `prepare` from `max_block_frames`:
//!
//! * **Frame-aligned** (a multiple of 480, the engine's case): whole frames are processed in
//!   place.
//! * **FIFO** (any other size): samples are collected into frames, adding [`FRAME_SIZE`].
//!
//! An unexpected block that is not a multiple of 480 in frame-aligned mode switches the
//! canceller to the FIFO for the rest of the session (until the next `prepare`), so every block
//! keeps going through AEC3 with one constant delay instead of passing through raw (which would
//! jump in time and let the echo through). The switch adds [`FRAME_SIZE`] of delay once: the
//! FIFO's output starts with the last processed frame, so 10 ms are repeated instead of a gap of
//! silence being inserted.
//!
//! AEC3 itself delays the signal by [`AEC3_LATENCY_FRAMES`] (~9 ms): WebRTC's three-band
//! analysis/synthesis filter bank plus its 64-sample block framing. The response is not a pure
//! delay but a short dispersive filter centred there (measured in `tests/echo.rs`).
//!
//! # States
//!
//! See [`EchoCancelState`]. Without an open reference stream AEC3 keeps running against a silent
//! reference: it then removes nothing (the voice changes by less than 1 dB, through the 80 Hz
//! high-pass and the filter bank), and the voice never jumps in time when the loopback comes and
//! goes. Only an unsupported format is a plain pass-through.
//!
//! # Strength changes
//!
//! A new AEC3 instance is built on the control thread ([`EchoCancelParams::set_strength`]) and
//! handed to the audio thread through an SPSC queue; the replaced one travels back through a
//! second queue and is dropped on the control side. The new instance re-converges in about a
//! second.
//!
//! # Real-time behaviour
//!
//! `sonora` preallocates everything when an instance is built; `tests/realtime_alloc.rs`
//! verifies that `process` does not touch the heap once warmed up. `reset` clears this wrapper's
//! FIFOs and re-primes the reference but keeps the adaptive filter (rebuilding would allocate).

use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use fs_dsp::param::AtomicF32;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use rtrb::{Consumer, Producer, RingBuffer};
use sonora::config::{
    EchoCanceller as EchoCancellerConfig, MaxProcessingRate, Pipeline, TransparentModeType,
};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::aligner::ReferenceAligner;
use crate::reference::{
    REFERENCE_SAMPLE_RATE, ReferenceProducer, ReferenceStatus, reference_channel,
};
use crate::strength::Strength;

/// Samples per AEC3 frame (10 ms at 48 kHz).
pub const FRAME_SIZE: usize = 480;
/// Delay AEC3 adds at 48 kHz: the centre of its filter bank's response (9 ms).
pub const AEC3_LATENCY_FRAMES: usize = 432;

/// Reference peak above which the far end counts as playing (−60 dBFS).
const REFERENCE_ACTIVITY_THRESHOLD: f32 = 0.001;
/// How long the "cancelling" state holds after the far end goes quiet (1 s).
const ACTIVITY_HOLD_FRAMES: u32 = 100;
/// How often AEC3's statistics are copied to the meters (250 ms).
const STATS_INTERVAL_FRAMES: u32 = 25;
/// Frames run through a fresh instance on the control thread (4.2 s), so that everything AEC3
/// does once early in its life happens there: its comfort noise generator frees its start-up
/// noise estimate after 1000 blocks (4 s), which would otherwise be a heap free on the audio
/// thread.
const WARM_UP_FRAMES: usize = 420;
/// Level of the noise fed during the warm-up (−70 dBFS), a typical microphone floor, so the
/// comfort noise estimate starts from a plausible value instead of digital silence.
const WARM_UP_NOISE: f32 = 3.0e-4;
const SWAP_QUEUE_CAPACITY: usize = 2;
const NO_VALUE: f32 = f32::NAN;

/// What the echo canceller is doing, as shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoCancelState {
    /// Not prepared, or the stream format is not 48 kHz mono/stereo: pass-through.
    Unsupported,
    /// No loopback stream (unavailable or not started): nothing to cancel against.
    NoReference,
    /// The reference is running but the PC plays nothing: nothing to cancel.
    Idle,
    /// The far end is playing and being cancelled.
    Cancelling,
}

impl EchoCancelState {
    /// Stable id for the UI.
    pub fn id(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::NoReference => "no_reference",
            Self::Idle => "idle",
            Self::Cancelling => "cancelling",
        }
    }

    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::NoReference,
            2 => Self::Idle,
            3 => Self::Cancelling,
            _ => Self::Unsupported,
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Unsupported => 0,
            Self::NoReference => 1,
            Self::Idle => 2,
            Self::Cancelling => 3,
        }
    }
}

/// One AEC3 instance and the capture channel count it was built for.
struct Engine {
    apm: AudioProcessing,
    channels: usize,
}

impl Engine {
    fn build(strength: Strength, channels: usize) -> Box<Self> {
        let config = Config {
            // sonora defaults to 32 kHz internally, which would band-limit the voice to 16 kHz
            // whenever echo cancellation is on.
            pipeline: Pipeline {
                maximum_internal_processing_rate: MaxProcessingRate::Rate48kHz,
                ..Pipeline::default()
            },
            echo_canceller: Some(EchoCancellerConfig {
                enforce_high_pass_filtering: true,
                // The HMM detector notices within a few seconds that there is no echo path
                // (headphones) and lets the voice through; Legacy needs ~6-10 s of playback and
                // suppresses the voice per band until then.
                transparent_mode: TransparentModeType::Hmm,
            }),
            ..Config::default()
        };
        let capture_channels = u16::try_from(channels).unwrap_or(1);
        let apm = AudioProcessing::builder()
            .config(config)
            .capture_config(StreamConfig::new(REFERENCE_SAMPLE_RATE, capture_channels))
            .render_config(StreamConfig::new(REFERENCE_SAMPLE_RATE, 1))
            .echo_canceller3_config(strength.config())
            .build();
        let mut engine = Box::new(Self { apm, channels });
        engine.warm_up();
        engine
    }

    fn warm_up(&mut self) {
        let silence = [0.0_f32; FRAME_SIZE];
        let mut noise = [0.0_f32; FRAME_SIZE];
        let mut render_out = [0.0_f32; FRAME_SIZE];
        let mut out = [[0.0_f32; FRAME_SIZE]; MAX_CHANNELS];
        let mut seed = 0x9E37_79B9_u32;
        for _ in 0..WARM_UP_FRAMES {
            for sample in &mut noise {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                *sample = WARM_UP_NOISE * (seed as f32 / u32::MAX as f32 * 2.0 - 1.0);
            }
            let _ = self
                .apm
                .process_render_f32(&[&silence], &mut [&mut render_out]);
            let [first, second] = &mut out;
            let sources: [&[f32]; MAX_CHANNELS] = [&noise, &noise];
            let mut destinations: [&mut [f32]; MAX_CHANNELS] = [first, second];
            let _ = self.apm.process_capture_f32(
                &sources[..self.channels],
                &mut destinations[..self.channels],
            );
        }
    }
}

/// State shared by the processor and its control handle.
struct Shared {
    strength: AtomicUsize,
    state: AtomicU8,
    erle_db: AtomicF32,
    delay_ms: AtomicF32,
    /// Capture channels of the prepared engine; 0 while unprepared or unsupported.
    prepared_channels: AtomicUsize,
    reference: Arc<ReferenceStatus>,
}

/// Control-side ends of the instance hand-over queues.
struct SwapControl {
    incoming: Producer<Box<Engine>>,
    retired: Consumer<Box<Engine>>,
}

/// Control handle: strength, and the meters the processor publishes. Cheap to clone.
#[derive(Clone)]
pub struct EchoCancelParams {
    shared: Arc<Shared>,
    swap: Arc<Mutex<SwapControl>>,
}

impl EchoCancelParams {
    /// The requested strength.
    pub fn strength(&self) -> Strength {
        Strength::from_index(self.shared.strength.load(Ordering::Relaxed)).unwrap_or_default()
    }

    /// Changes the strength. Builds a new AEC3 instance on the calling (control) thread when the
    /// processor is prepared; never call it from the audio thread.
    pub fn set_strength(&self, strength: Strength) {
        let previous = self
            .shared
            .strength
            .swap(strength.index(), Ordering::Relaxed);
        if previous == strength.index() {
            return;
        }
        let channels = self.shared.prepared_channels.load(Ordering::Relaxed);
        if channels == 0 {
            return;
        }
        let engine = Engine::build(strength, channels);
        let mut swap = self.swap.lock().unwrap_or_else(PoisonError::into_inner);
        while swap.retired.pop().is_ok() {}
        // Bound what can be in flight so the audio thread always has room to retire an engine.
        let in_flight = SWAP_QUEUE_CAPACITY - swap.incoming.slots() + swap.retired.slots();
        if in_flight < SWAP_QUEUE_CAPACITY {
            let _ = swap.incoming.push(engine);
        }
    }

    /// What the processor is doing.
    pub fn state(&self) -> EchoCancelState {
        EchoCancelState::from_u8(self.shared.state.load(Ordering::Relaxed))
    }

    /// AEC3's echo return loss enhancement, in dB, while it is available.
    pub fn erle_db(&self) -> Option<f32> {
        finite(self.shared.erle_db.load())
    }

    /// AEC3's current estimate of the echo path delay, in ms.
    pub fn delay_ms(&self) -> Option<f32> {
        finite(self.shared.delay_ms.load())
    }

    /// Everything needed to judge the reference timing, for logging and diagnostics on the
    /// control side: AEC3's delay estimate and how the aligner keeps the reference.
    pub fn alignment(&self) -> AlignmentStats {
        let reference = &self.shared.reference;
        AlignmentStats {
            delay_ms: self.delay_ms(),
            erle_db: self.erle_db(),
            reference_fill_ms: reference
                .reference_fill_frames()
                .map(|frames| (frames * 1_000.0 / f64::from(REFERENCE_SAMPLE_RATE)) as f32),
            read_ratio: reference.read_ratio(),
            underruns: reference.underruns(),
            dropped_frames: reference.dropped_frames(),
        }
    }

    /// The reference path status (stream open, drops, underruns).
    pub fn reference_status(&self) -> &Arc<ReferenceStatus> {
        &self.shared.reference
    }
}

/// A snapshot of the echo canceller's timing, read on the control side.
///
/// `delay_ms` is AEC3's estimate of the delay between the reference and the echo in the
/// microphone. It should stay well above zero: a value near zero with the far end playing means
/// the reference arrives about when the echo does, and lowering [`crate::TARGET_FILL`] further is
/// the only knob left. `reference_fill_ms` is the delay the ring itself adds to the reference.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlignmentStats {
    pub delay_ms: Option<f32>,
    pub erle_db: Option<f32>,
    pub reference_fill_ms: Option<f32>,
    pub read_ratio: Option<f64>,
    pub underruns: u64,
    pub dropped_frames: u64,
}

impl std::fmt::Display for AlignmentStats {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let optional =
            |value: Option<f32>| value.map_or_else(|| "-".to_owned(), |v| format!("{v:.1}"));
        write!(
            formatter,
            "aec3 delay {} ms, erle {} dB, reference fill {} ms, read ratio {}, underruns {},              dropped frames {}",
            optional(self.delay_ms),
            optional(self.erle_db),
            optional(self.reference_fill_ms),
            self.read_ratio
                .map_or_else(|| "-".to_owned(), |ratio| format!("{ratio:.5}")),
            self.underruns,
            self.dropped_frames,
        )
    }
}

fn finite(value: f32) -> Option<f32> {
    value.is_finite().then_some(value)
}

/// The per-frame state, separate from the I/O buffers so a frame can be written into them.
struct Core {
    shared: Arc<Shared>,
    engine: Option<Box<Engine>>,
    aligner: ReferenceAligner,
    reference: Box<[f32; FRAME_SIZE]>,
    render_out: Box<[f32; FRAME_SIZE]>,
    channels: usize,
    activity_hold: u32,
    stats_countdown: u32,
}

impl Core {
    fn publish_state(&self, state: EchoCancelState) {
        self.shared.state.store(state.as_u8(), Ordering::Relaxed);
    }

    /// Runs one 10 ms frame from `sources` into `destinations`.
    fn process_frame(
        &mut self,
        sources: &[[f32; FRAME_SIZE]; MAX_CHANNELS],
        destinations: &mut [&mut [f32]],
    ) {
        let stream_open = self.shared.reference.is_stream_open();
        self.aligner.read(&mut self.reference[..]);
        if !stream_open {
            // Whatever is left in the ring is stale: cancel against silence instead.
            self.reference.fill(0.0);
        }
        let peak = self
            .reference
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        self.activity_hold = if peak > REFERENCE_ACTIVITY_THRESHOLD {
            ACTIVITY_HOLD_FRAMES
        } else {
            self.activity_hold.saturating_sub(1)
        };

        let channels = self.channels;
        let Some(engine) = self.engine.as_deref_mut() else {
            copy_frames(&sources[..channels], destinations);
            self.publish_state(EchoCancelState::Unsupported);
            return;
        };

        let _ = engine
            .apm
            .process_render_f32(&[&self.reference[..]], &mut [&mut self.render_out[..]]);
        let [first, second] = sources;
        let inputs: [&[f32]; MAX_CHANNELS] = [first, second];
        let _ = engine
            .apm
            .process_capture_f32(&inputs[..channels], destinations);
        for channel in destinations.iter_mut() {
            for sample in channel.iter_mut() {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
        }

        self.stats_countdown = self.stats_countdown.saturating_sub(1);
        if self.stats_countdown == 0 {
            self.stats_countdown = STATS_INTERVAL_FRAMES;
            let stats = engine.apm.statistics();
            let erle = stats
                .echo_return_loss_enhancement
                .map_or(NO_VALUE, |value| value as f32);
            let delay = stats.delay_ms.map_or(NO_VALUE, |value| value as f32);
            self.shared.erle_db.store(erle);
            self.shared.delay_ms.store(delay);
        }
        let state = if !stream_open {
            EchoCancelState::NoReference
        } else if self.activity_hold > 0 {
            EchoCancelState::Cancelling
        } else {
            EchoCancelState::Idle
        };
        self.publish_state(state);
    }
}

/// Acoustic echo canceller. Place it before any non-linear processing (gate, denoise,
/// compression): the adaptive filter models a linear echo path.
pub struct EchoCanceller {
    core: Core,
    swap: Arc<Mutex<SwapControl>>,
    incoming: Consumer<Box<Engine>>,
    retired: Producer<Box<Engine>>,
    reference_producer: Option<ReferenceProducer>,
    input: Box<[[f32; FRAME_SIZE]; MAX_CHANNELS]>,
    output: Box<[[f32; FRAME_SIZE]; MAX_CHANNELS]>,
    fifo_fill: usize,
    aligned: bool,
}

impl Default for EchoCanceller {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoCanceller {
    /// Creates an unprepared canceller (a pass-through until `prepare`) and its reference ring.
    pub fn new() -> Self {
        let (reference_producer, consumer, status) = reference_channel();
        let (incoming_producer, incoming) = RingBuffer::new(SWAP_QUEUE_CAPACITY);
        let (retired, retired_consumer) = RingBuffer::new(SWAP_QUEUE_CAPACITY);
        let shared = Arc::new(Shared {
            strength: AtomicUsize::new(Strength::default().index()),
            state: AtomicU8::new(EchoCancelState::Unsupported.as_u8()),
            erle_db: AtomicF32::new(NO_VALUE),
            delay_ms: AtomicF32::new(NO_VALUE),
            prepared_channels: AtomicUsize::new(0),
            reference: Arc::clone(&status),
        });
        Self {
            core: Core {
                shared,
                engine: None,
                aligner: ReferenceAligner::new(consumer, status),
                reference: Box::new([0.0; FRAME_SIZE]),
                render_out: Box::new([0.0; FRAME_SIZE]),
                channels: 1,
                activity_hold: 0,
                stats_countdown: STATS_INTERVAL_FRAMES,
            },
            swap: Arc::new(Mutex::new(SwapControl {
                incoming: incoming_producer,
                retired: retired_consumer,
            })),
            incoming,
            retired,
            reference_producer: Some(reference_producer),
            input: Box::new([[0.0; FRAME_SIZE]; MAX_CHANNELS]),
            output: Box::new([[0.0; FRAME_SIZE]; MAX_CHANNELS]),
            fifo_fill: 0,
            aligned: true,
        }
    }

    /// The control handle.
    pub fn params(&self) -> EchoCancelParams {
        EchoCancelParams {
            shared: Arc::clone(&self.core.shared),
            swap: Arc::clone(&self.swap),
        }
    }

    /// The writing end of the reference ring, for the loopback capture thread. `None` after the
    /// first call.
    pub fn take_reference_producer(&mut self) -> Option<ReferenceProducer> {
        self.reference_producer.take()
    }

    fn accept_new_engine(&mut self) {
        while let Ok(engine) = self.incoming.pop() {
            let replaced = if engine.channels == self.core.channels {
                self.core.engine.replace(engine)
            } else {
                Some(engine)
            };
            if let Some(old) = replaced {
                // The control side bounds what is in flight, so this queue has room; if it
                // somehow had none, leaking the old engine is better than freeing it here.
                if let Err(rtrb::PushError::Full(old)) = self.retired.push(old) {
                    std::mem::forget(old);
                }
            }
        }
    }

    fn process_aligned(&mut self, buffer: &mut AudioBuffer) {
        let frames = buffer.frames();
        if !frames.is_multiple_of(FRAME_SIZE) {
            // `self.output` holds the last processed frame: the FIFO plays it first.
            self.aligned = false;
            self.fifo_fill = 0;
            self.process_fifo(buffer);
            return;
        }
        let channels = self.core.channels;
        let mut start = 0;
        while start < frames {
            let end = start + FRAME_SIZE;
            for channel in 0..channels {
                self.input[channel].copy_from_slice(&buffer.channel(channel)[start..end]);
            }
            let (first, second) = buffer.split_stereo_mut();
            if channels == 1 {
                self.core
                    .process_frame(&self.input, &mut [&mut first[start..end]]);
            } else {
                self.core.process_frame(
                    &self.input,
                    &mut [&mut first[start..end], &mut second[start..end]],
                );
            }
            for channel in 0..channels {
                self.output[channel].copy_from_slice(&buffer.channel(channel)[start..end]);
            }
            start = end;
        }
    }

    fn process_fifo(&mut self, buffer: &mut AudioBuffer) {
        let channels = self.core.channels;
        for index in 0..buffer.frames() {
            for channel in 0..channels {
                let sample = &mut buffer.channel_mut(channel)[index];
                self.input[channel][self.fifo_fill] = *sample;
                *sample = self.output[channel][self.fifo_fill];
            }
            self.fifo_fill += 1;
            if self.fifo_fill == FRAME_SIZE {
                self.fifo_fill = 0;
                let [first, second] = &mut *self.output;
                if channels == 1 {
                    self.core.process_frame(&self.input, &mut [&mut first[..]]);
                } else {
                    self.core
                        .process_frame(&self.input, &mut [&mut first[..], &mut second[..]]);
                }
            }
        }
    }
}

fn copy_frames(sources: &[[f32; FRAME_SIZE]], destinations: &mut [&mut [f32]]) {
    for (source, destination) in sources.iter().zip(destinations.iter_mut()) {
        destination.copy_from_slice(&source[..destination.len()]);
    }
}

impl Processor for EchoCanceller {
    fn prepare(&mut self, spec: &ProcessSpec) {
        let supported = (spec.sample_rate - REFERENCE_SAMPLE_RATE as f32).abs() < 0.5
            && (1..=MAX_CHANNELS).contains(&spec.channels);
        let channels = spec.channels.clamp(1, MAX_CHANNELS);
        self.core.channels = channels;
        self.aligned =
            spec.max_block_frames > 0 && spec.max_block_frames.is_multiple_of(FRAME_SIZE);
        while self.incoming.pop().is_ok() {}
        let shared = Arc::clone(&self.core.shared);
        if supported {
            let rebuild = self
                .core
                .engine
                .as_ref()
                .is_none_or(|engine| engine.channels != channels);
            if rebuild {
                let strength = Strength::from_index(shared.strength.load(Ordering::Relaxed))
                    .unwrap_or_default();
                self.core.engine = Some(Engine::build(strength, channels));
            }
            shared.prepared_channels.store(channels, Ordering::Relaxed);
        } else {
            self.core.engine = None;
            shared.prepared_channels.store(0, Ordering::Relaxed);
            self.core.publish_state(EchoCancelState::Unsupported);
        }
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.accept_new_engine();
        if self.aligned {
            self.process_aligned(buffer);
        } else {
            self.process_fifo(buffer);
        }
    }

    fn reset(&mut self) {
        self.fifo_fill = 0;
        for channel in self.input.iter_mut().chain(self.output.iter_mut()) {
            channel.fill(0.0);
        }
        self.core.aligner.restart();
        self.core.activity_hold = 0;
    }

    fn latency_frames(&self) -> usize {
        match (&self.core.engine, self.aligned) {
            (None, _) => 0,
            (Some(_), true) => AEC3_LATENCY_FRAMES,
            (Some(_), false) => AEC3_LATENCY_FRAMES + FRAME_SIZE,
        }
    }
}
