//! Neural noise suppression (RNNoise) behind the [`Processor`] trait.
//!
//! [`Denoiser`] wraps the pure-Rust RNNoise port `nnnoiseless`. RNNoise works on
//! fixed frames of [`FRAME_SIZE`] samples (10 ms at 48 kHz) of 16-bit-scaled
//! floats; this module hides both constraints:
//!
//! * **Any block size.** Either whole frames are processed directly
//!   (frame-aligned mode) or samples are collected into a frame one by one
//!   (FIFO mode); see below.
//! * **Normal float scale.** Input is multiplied by 32768 before RNNoise and the
//!   result divided again, so the processor works on the usual `-1.0..1.0` range.
//!
//! # Latency modes
//!
//! The mode is chosen once, in [`Processor::prepare`], from
//! [`ProcessSpec::max_block_frames`]:
//!
//! * **Frame-aligned** (`max_block_frames` is a non-zero multiple of
//!   [`FRAME_SIZE`], e.g. the engine's 480-frame blocks): every `process` call
//!   is expected to carry a whole number of frames, which are fed to RNNoise
//!   directly with no input FIFO. Latency is [`ALIGNED_LATENCY_FRAMES`] = 480
//!   frames (10 ms at 48 kHz): only RNNoise's own look-back (its 50 % overlapped
//!   analysis window means the output of frame *k* belongs to input frame
//!   *k - 1*).
//! * **FIFO** (any other `max_block_frames`): samples are collected into a frame
//!   one by one, so blocks of 1, 7, 480 or 512 frames behave identically (bit for
//!   bit). Latency is [`LATENCY_FRAMES`] = 960 frames (20 ms), independent of the
//!   block size: 480 frames to collect a frame plus the 480-frame look-back.
//!
//! [`Denoiser::latency_frames`] reports the active value. The dry path is delayed
//! by the same amount in both modes, so dry/wet blends are phase aligned. The very
//! first RNNoise output (which the library documents as containing fade-in
//! artifacts and which corresponds to audio before the stream started) is
//! replaced by silence.
//!
//! ## Unexpected block size in frame-aligned mode
//!
//! If a block whose length is not a multiple of [`FRAME_SIZE`] arrives anyway,
//! `process` neither panics nor changes the latency: that one block is passed
//! through as the delay-matched dry signal (so the stream stays continuous and
//! on time, just not denoised), the network is not run for it, its next output
//! frame is replaced by silence (the network missed audio, so that frame would
//! be garbage), and [`Denoiser::unaligned_block_count`] is incremented. Normal
//! operation resumes with the next whole-frame block. The mode itself only
//! changes at the next `prepare`, which should then be given a
//! `max_block_frames` that is not a multiple of [`FRAME_SIZE`].
//!
//! # Sample rate
//!
//! RNNoise is trained for 48 kHz. At any other rate the processor becomes a
//! delay-matched, bit-exact pass-through (same latency as the active mode) and
//! [`DenoiserParams::is_active`] returns `false`. No resampling is attempted.
//!
//! # Real-time behaviour of the underlying library
//!
//! Verified by reading `nnnoiseless` 0.5.2 and by `tests/realtime_alloc.rs`:
//!
//! * `DenoiseState::process_frame` itself uses only fixed-size stack arrays and
//!   buffers allocated when the state is created; it takes no locks.
//! * Its FFTs (through `easyfft`) keep their planner and scratch buffers in
//!   **thread-local** storage that is created lazily on the first FFT *on each
//!   thread*. The first `process` call on a thread therefore allocates (and
//!   spends hundreds of microseconds planning). Call
//!   [`warm_up_current_thread`] once on the audio thread before streaming; after
//!   that `process` performs no heap allocation. [`Denoiser::prepare`] warms up
//!   the thread it runs on, which only helps if that is also the audio thread.
//! * The library has no in-place reset. [`Denoiser::reset`] swaps in a freshly
//!   built spare state instead: [`RESET_SPARE_STATES`] spares per channel are
//!   built in `prepare`, so that many hard resets are allocation-free. After that
//!   `reset` still clears the FIFOs but keeps the network memory (a soft reset)
//!   until the next `prepare`.
//!
//! The library's recurrent state can contain denormals after long silence; the
//! engine's audio thread flushes denormals (FTZ/DAZ), and this module also
//! flushes the wet output.

use crate::gain::db_to_linear;
use crate::param::{AtomicF32, BoolParam, FloatParam};
use crate::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use crate::smoothing::SmoothedValue;
use crate::util::flush_denormal;
use nnnoiseless::DenoiseState;
use std::sync::Arc;

/// Samples per RNNoise frame (10 ms at 48 kHz).
pub const FRAME_SIZE: usize = DenoiseState::FRAME_SIZE;

/// Total delay in frames of the FIFO mode (any block size), the processor's
/// worst case: see the [module documentation](self). The frame-aligned mode
/// reports [`ALIGNED_LATENCY_FRAMES`] instead; use [`Denoiser::latency_frames`]
/// for the active value.
pub const LATENCY_FRAMES: usize = 2 * FRAME_SIZE;

/// Total delay in frames of the frame-aligned mode (RNNoise's look-back only).
pub const ALIGNED_LATENCY_FRAMES: usize = FRAME_SIZE;

/// The only sample rate at which the network runs, in hertz.
pub const SUPPORTED_SAMPLE_RATE_HZ: f32 = 48_000.0;

/// Number of pre-built network states per channel kept for allocation-free resets.
pub const RESET_SPARE_STATES: usize = 4;

/// Default wet amount.
pub const DEFAULT_MIX: f32 = 1.0;

/// Attenuation limit at (or above) which noise reduction is unrestricted, in dB.
pub const ATTENUATION_UNLIMITED_DB: f32 = 100.0;

/// Time the dry/wet blend takes to glide to a new value, in seconds.
pub const MIX_RAMP_SECONDS: f32 = 0.020;

/// RNNoise expects samples in the 16-bit integer range.
const PCM16_FULL_SCALE: f32 = 32_768.0;

/// Tolerance when comparing the stream rate with [`SUPPORTED_SAMPLE_RATE_HZ`], in hertz.
const SAMPLE_RATE_TOLERANCE_HZ: f32 = 0.5;

/// Lock-free parameter and status handles of a [`Denoiser`], cloneable for the
/// control thread and the UI.
#[derive(Debug, Clone)]
pub struct DenoiserParams {
    /// Wet amount, `0.0..=1.0` (0 = dry signal only, 1 = fully denoised).
    pub mix: FloatParam,
    /// Maximum noise reduction in dB, `0.0..=`[`ATTENUATION_UNLIMITED_DB`]. It
    /// is implemented as a floor on the dry share of the blend, so noise is never
    /// attenuated by more than this; [`ATTENUATION_UNLIMITED_DB`] disables it.
    pub attenuation_limit_db: FloatParam,
    voice_probability: Arc<AtomicF32>,
    active: BoolParam,
}

impl DenoiserParams {
    fn new() -> Self {
        Self {
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
            attenuation_limit_db: FloatParam::new(
                ATTENUATION_UNLIMITED_DB,
                0.0,
                ATTENUATION_UNLIMITED_DB,
            ),
            voice_probability: Arc::new(AtomicF32::new(0.0)),
            active: BoolParam::new(false),
        }
    }

    /// Latest voice-activity probability (`0.0..=1.0`) reported by RNNoise, the
    /// maximum over the channels. Updated once per frame.
    pub fn voice_probability(&self) -> f32 {
        self.voice_probability.load()
    }

    /// `false` while the processor is a plain pass-through (unsupported sample
    /// rate) or before `prepare`; `true` when the network is running.
    pub fn is_active(&self) -> bool {
        self.active.get()
    }

    /// Lets an alternative engine sharing these parameters (the high-quality
    /// denoiser) drive the same voice-activity meter. Real-time safe.
    pub fn report_voice_probability(&self, probability: f32) {
        self.voice_probability.store(probability.clamp(0.0, 1.0));
    }

    /// Marks the parameter set as backed by a running engine.
    pub fn report_active(&self, active: bool) {
        self.active.set(active);
    }

    /// The dry share the output must keep for `mix` and the attenuation limit,
    /// shared by every engine so they respond identically to the controls.
    pub fn target_dry_weight(&self) -> f32 {
        let requested = 1.0 - self.mix.get();
        let limit_db = self.attenuation_limit_db.get();
        if limit_db >= ATTENUATION_UNLIMITED_DB {
            return requested;
        }
        requested.max(db_to_linear(-limit_db))
    }
}

/// Fixed delay (at most [`LATENCY_FRAMES`] samples) for the dry path.
#[derive(Debug, Clone)]
struct DelayLine {
    samples: Vec<f32>,
    position: usize,
}

impl DelayLine {
    /// Allocates a line that delays by `delay_frames` samples, clamped to
    /// `1..=`[`LATENCY_FRAMES`].
    fn new(delay_frames: usize) -> Self {
        Self {
            samples: vec![0.0; delay_frames.clamp(1, LATENCY_FRAMES)],
            position: 0,
        }
    }

    fn reset(&mut self) {
        self.samples.fill(0.0);
        self.position = 0;
    }

    /// Pushes `input` and returns the sample pushed one delay length ago.
    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let Some(slot) = self.samples.get_mut(self.position) else {
            return input;
        };
        let output = *slot;
        *slot = input;
        self.position += 1;
        if self.position >= self.samples.len() {
            self.position = 0;
        }
        output
    }
}

/// Everything one audio channel needs.
struct ChannelState {
    /// The running network; `None` when the processor is a pass-through.
    network: Option<Box<DenoiseState<'static>>>,
    /// Fresh states waiting to replace `network` on a hard reset.
    spare_networks: Vec<Box<DenoiseState<'static>>>,
    /// Used states, parked here so dropping them never happens on the audio thread.
    retired_networks: Vec<Box<DenoiseState<'static>>>,
    input_frame: [f32; FRAME_SIZE],
    /// Denoised audio of an earlier frame, read out sample by sample while the
    /// next frame is being collected.
    output_frame: [f32; FRAME_SIZE],
    /// Number of samples collected in `input_frame`; always below [`FRAME_SIZE`].
    fill: usize,
    discard_first_output: bool,
    last_voice_probability: f32,
    dry_delay: DelayLine,
}

impl ChannelState {
    fn new(network_enabled: bool, latency_frames: usize) -> Self {
        let build_network = || DenoiseState::new();
        let (network, spare_networks) = if network_enabled {
            (
                Some(build_network()),
                (0..RESET_SPARE_STATES).map(|_| build_network()).collect(),
            )
        } else {
            (None, Vec::with_capacity(RESET_SPARE_STATES))
        };
        Self {
            network,
            spare_networks,
            retired_networks: Vec::with_capacity(RESET_SPARE_STATES),
            input_frame: [0.0; FRAME_SIZE],
            output_frame: [0.0; FRAME_SIZE],
            fill: 0,
            discard_first_output: true,
            last_voice_probability: 0.0,
            dry_delay: DelayLine::new(latency_frames),
        }
    }

    /// Clears FIFOs and, while spares last, the network memory. No allocation.
    fn reset(&mut self) {
        self.dry_delay.reset();
        self.input_frame.fill(0.0);
        self.output_frame.fill(0.0);
        self.fill = 0;
        self.discard_first_output = true;
        self.last_voice_probability = 0.0;
        self.swap_in_spare_network();
    }

    fn swap_in_spare_network(&mut self) {
        let Some(network) = self.network.as_mut() else {
            return;
        };
        let Some(fresh) = self.spare_networks.pop() else {
            return;
        };
        let used = std::mem::replace(network, fresh);
        // Capacity equals the number of spares, so this never reallocates.
        self.retired_networks.push(used);
    }

    /// Delays `samples` by the active latency without touching them otherwise.
    fn delay_only(&mut self, samples: &mut [f32]) {
        for sample in samples.iter_mut() {
            *sample = self.dry_delay.process(*sample);
        }
    }

    /// Denoises `samples` in place, blending with the delayed dry signal using
    /// the ramp of dry weights. Returns the latest voice probability.
    fn denoise(&mut self, samples: &mut [f32], dry_weight: &mut SmoothedValue) -> f32 {
        for sample in samples.iter_mut() {
            let input = *sample;
            let dry = self.dry_delay.process(input);
            let wet = self.output_frame.get(self.fill).copied().unwrap_or(0.0);
            if let Some(slot) = self.input_frame.get_mut(self.fill) {
                *slot = finite_or_zero(input) * PCM16_FULL_SCALE;
            }
            self.fill += 1;
            if self.fill >= FRAME_SIZE {
                self.run_network();
            }
            let dry_share = dry_weight.next();
            *sample = dry * dry_share + wet * (1.0 - dry_share);
        }
        self.last_voice_probability
    }

    /// Frame-aligned mode: denoises whole frames directly, blending with the
    /// delayed dry signal. `samples.len()` must be a multiple of [`FRAME_SIZE`]
    /// (a trailing partial frame would be left untouched).
    fn denoise_aligned(&mut self, samples: &mut [f32], dry_weight: &mut SmoothedValue) -> f32 {
        let mut dry_frame = [0.0_f32; FRAME_SIZE];
        for frame in samples.as_chunks_mut::<FRAME_SIZE>().0 {
            for ((sample, dry), slot) in frame
                .iter()
                .zip(dry_frame.iter_mut())
                .zip(self.input_frame.iter_mut())
            {
                *dry = self.dry_delay.process(*sample);
                *slot = finite_or_zero(*sample) * PCM16_FULL_SCALE;
            }
            self.run_network();
            for ((sample, dry), wet) in frame
                .iter_mut()
                .zip(dry_frame.iter())
                .zip(self.output_frame.iter())
            {
                let dry_share = dry_weight.next();
                *sample = dry * dry_share + wet * (1.0 - dry_share);
            }
        }
        self.last_voice_probability
    }

    /// Frame-aligned mode, block of unexpected length: delay-matched dry
    /// audio only, and the next network output is discarded.
    fn bridge_unaligned_block(&mut self, samples: &mut [f32]) -> f32 {
        self.delay_only(samples);
        self.discard_first_output = true;
        self.last_voice_probability
    }

    /// Runs RNNoise on the collected frame and rearms the collector.
    fn run_network(&mut self) {
        self.fill = 0;
        let Some(network) = self.network.as_mut() else {
            return;
        };
        self.last_voice_probability = network
            .process_frame(&mut self.output_frame, &self.input_frame)
            .clamp(0.0, 1.0);
        if self.discard_first_output {
            self.discard_first_output = false;
            self.output_frame.fill(0.0);
            return;
        }
        for sample in self.output_frame.iter_mut() {
            *sample = flush_denormal(*sample / PCM16_FULL_SCALE);
        }
    }
}

#[inline]
fn finite_or_zero(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

/// Makes the calling thread ready to run RNNoise without heap allocation.
///
/// `nnnoiseless` creates FFT planners and scratch buffers lazily, per thread,
/// on the first frame it processes. Call this once from the audio thread before
/// the first [`Denoiser::process`]; it allocates and takes a few hundred
/// microseconds, so it must not be called from inside the audio callback.
pub fn warm_up_current_thread() {
    let mut network = DenoiseState::new();
    let silence = [0.0_f32; FRAME_SIZE];
    let mut output = [0.0_f32; FRAME_SIZE];
    network.process_frame(&mut output, &silence);
}

/// RNNoise noise suppression as a [`Processor`], mono or stereo.
///
/// See the [module documentation](self) for latency, sample-rate and real-time
/// behaviour.
pub struct Denoiser {
    params: DenoiserParams,
    channels: Vec<ChannelState>,
    /// Weight of the (delayed) dry signal in the output, `1 - mix` with the
    /// attenuation floor applied.
    dry_weight: SmoothedValue,
    network_active: bool,
    frame_aligned: bool,
    latency_frames: usize,
    unaligned_blocks: u32,
}

impl Denoiser {
    /// Creates a denoiser with default parameters. Call [`Processor::prepare`]
    /// before use. Allocates.
    pub fn new() -> Self {
        let params = DenoiserParams::new();
        let dry_weight = SmoothedValue::new(Self::target_dry_weight(&params), MIX_RAMP_SECONDS);
        Self {
            params,
            channels: Vec::new(),
            dry_weight,
            network_active: false,
            frame_aligned: false,
            latency_frames: LATENCY_FRAMES,
            unaligned_blocks: 0,
        }
    }

    /// Handles to the parameters and status values for the control and UI threads.
    pub fn params(&self) -> DenoiserParams {
        self.params.clone()
    }

    /// Whether the network is running (48 kHz and prepared).
    pub fn is_active(&self) -> bool {
        self.network_active
    }

    /// Whether the processor runs in frame-aligned mode (latency
    /// [`ALIGNED_LATENCY_FRAMES`]); decided by the last `prepare`.
    pub fn is_frame_aligned(&self) -> bool {
        self.frame_aligned
    }

    /// Number of blocks since the last `prepare` that broke the frame-aligned
    /// assumption and were bridged with dry audio. Always 0 in FIFO mode.
    /// Saturates at `u32::MAX`.
    pub fn unaligned_block_count(&self) -> u32 {
        self.unaligned_blocks
    }

    fn target_dry_weight(params: &DenoiserParams) -> f32 {
        params.target_dry_weight()
    }
}

impl Default for Denoiser {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Denoiser {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.network_active =
            (spec.sample_rate - SUPPORTED_SAMPLE_RATE_HZ).abs() <= SAMPLE_RATE_TOLERANCE_HZ;
        self.frame_aligned =
            spec.max_block_frames >= FRAME_SIZE && spec.max_block_frames.is_multiple_of(FRAME_SIZE);
        self.latency_frames = if self.frame_aligned {
            ALIGNED_LATENCY_FRAMES
        } else {
            LATENCY_FRAMES
        };
        self.unaligned_blocks = 0;
        let channel_count = spec.channels.clamp(1, MAX_CHANNELS);
        self.channels = (0..channel_count)
            .map(|_| ChannelState::new(self.network_active, self.latency_frames))
            .collect();
        if self.network_active {
            warm_up_current_thread();
        }
        self.dry_weight
            .set_target(Self::target_dry_weight(&self.params));
        self.dry_weight.prepare(spec.sample_rate);
        self.params.active.set(self.network_active);
        self.params.voice_probability.store(0.0);
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        if self.channels.is_empty() {
            return;
        }
        let frames = buffer.frames();
        let channel_count = buffer.channel_count().min(self.channels.len());
        if !self.network_active {
            for (index, channel) in self.channels.iter_mut().enumerate().take(channel_count) {
                channel.delay_only(buffer.channel_mut(index));
            }
            return;
        }
        self.dry_weight
            .set_target(Self::target_dry_weight(&self.params));
        let unaligned = self.frame_aligned && !frames.is_multiple_of(FRAME_SIZE);
        if unaligned {
            self.unaligned_blocks = self.unaligned_blocks.saturating_add(1);
        }
        let mut voice_probability = 0.0_f32;
        for (index, channel) in self.channels.iter_mut().enumerate().take(channel_count) {
            let mut ramp = self.dry_weight;
            let samples = buffer.channel_mut(index);
            let probability = if unaligned {
                channel.bridge_unaligned_block(samples)
            } else if self.frame_aligned {
                channel.denoise_aligned(samples, &mut ramp)
            } else {
                channel.denoise(samples, &mut ramp)
            };
            voice_probability = voice_probability.max(probability);
        }
        self.dry_weight.skip(frames);
        self.params.voice_probability.store(voice_probability);
    }

    fn reset(&mut self) {
        self.channels.iter_mut().for_each(ChannelState::reset);
        self.dry_weight.snap_to_target();
        self.params.voice_probability.store(0.0);
    }

    fn latency_frames(&self) -> usize {
        self.latency_frames
    }
}

#[cfg(test)]
mod tests;
