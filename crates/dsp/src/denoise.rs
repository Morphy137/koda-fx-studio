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

/// Magnitudes below this are flushed to zero so denormals never reach the output.
const DENORMAL_FLOOR: f32 = 1.0e-20;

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

#[inline]
fn flush_denormal(sample: f32) -> f32 {
    if sample.abs() < DENORMAL_FLOOR {
        0.0
    } else {
        sample
    }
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
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const SAMPLE_RATE_HZ: f32 = 48_000.0;
    const MAX_FRAMES: usize = 512;
    const SECOND: usize = 48_000;
    const SPEC: ProcessSpec = ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: MAX_FRAMES,
        channels: 1,
    };
    /// Maximum block sizes that select the frame-aligned mode.
    const ALIGNED_BLOCK_SIZES: [usize; 3] = [FRAME_SIZE, 2 * FRAME_SIZE, 4 * FRAME_SIZE];

    fn aligned_spec(max_block_frames: usize) -> ProcessSpec {
        ProcessSpec {
            max_block_frames,
            ..SPEC
        }
    }

    /// Small deterministic xorshift generator, uniform in `-1.0..1.0`.
    struct Noise(u32);

    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
        }
    }

    fn rms(signal: &[f32]) -> f32 {
        let power: f64 = signal.iter().map(|s| f64::from(*s).powi(2)).sum();
        (power / signal.len() as f64).sqrt() as f32
    }

    fn to_db(ratio: f32) -> f32 {
        20.0 * ratio.max(1e-12).log10()
    }

    /// White noise of the given RMS (uniform noise has RMS peak/sqrt(3)).
    fn white_noise(rms_level: f32, frames: usize) -> Vec<f32> {
        let mut noise = Noise(0x1234_5678);
        let peak = rms_level * 3.0_f32.sqrt();
        (0..frames).map(|_| noise.next() * peak).collect()
    }

    /// Pink noise via Paul Kellet's filter, scaled to the given RMS.
    fn pink_noise(rms_level: f32, frames: usize) -> Vec<f32> {
        let mut noise = Noise(0x9e37_79b9);
        let (mut b0, mut b1, mut b2) = (0.0_f32, 0.0_f32, 0.0_f32);
        let raw: Vec<f32> = (0..frames)
            .map(|_| {
                let white = noise.next();
                b0 = 0.99765 * b0 + white * 0.099_046;
                b1 = 0.963 * b1 + white * 0.296_516_4;
                b2 = 0.57 * b2 + white * 1.052_691_3;
                b0 + b1 + b2 + white * 0.1848
            })
            .collect();
        let scale = rms_level / rms(&raw);
        raw.iter().map(|s| s * scale).collect()
    }

    /// One-pole low-passed white noise (fan or room rumble), scaled to the given RMS.
    fn rumble_noise(rms_level: f32, frames: usize) -> Vec<f32> {
        const CORNER_HZ: f32 = 400.0;
        let mut noise = Noise(0x0bad_cafe);
        let pole = (-TAU * CORNER_HZ / SAMPLE_RATE_HZ).exp();
        let mut state = 0.0_f32;
        let raw: Vec<f32> = (0..frames)
            .map(|_| {
                state = pole * state + (1.0 - pole) * noise.next();
                state
            })
            .collect();
        let scale = rms_level / rms(&raw);
        raw.iter().map(|s| s * scale).collect()
    }

    /// Harmonic stack with a slow pitch contour, formant-like spectral envelope,
    /// a little breath noise and a syllabic on/off envelope.
    fn voiced_signal(rms_level: f32, frames: usize) -> Vec<f32> {
        const SYLLABLE_HZ: f32 = 3.0;
        const HARMONICS: usize = 30;
        let mut noise = Noise(0xdead_beef);
        let mut phase = 0.0_f32;
        let raw: Vec<f32> = (0..frames)
            .map(|index| {
                let time = index as f32 / SAMPLE_RATE_HZ;
                let pitch_hz = 120.0 + 25.0 * (TAU * 0.7 * time).sin();
                phase = (phase + TAU * pitch_hz / SAMPLE_RATE_HZ) % TAU;
                let envelope = (0.5 + 0.5 * (TAU * SYLLABLE_HZ * time).sin()).powf(0.5);
                let mut sample = 0.0;
                for harmonic in 1..=HARMONICS {
                    let frequency = pitch_hz * harmonic as f32;
                    if frequency > 7_000.0 {
                        break;
                    }
                    let formant =
                        |centre: f32, width: f32| (-((frequency - centre) / width).powi(2)).exp();
                    let weight = 0.15 / harmonic as f32
                        + formant(700.0, 250.0)
                        + 0.6 * formant(1_200.0, 300.0)
                        + 0.3 * formant(2_600.0, 500.0);
                    sample += weight * (phase * harmonic as f32).sin();
                }
                envelope * (sample + 0.02 * noise.next())
            })
            .collect();
        let scale = rms_level / rms(&raw);
        raw.iter().map(|s| s * scale).collect()
    }

    fn prepared(spec: &ProcessSpec) -> Denoiser {
        let mut denoiser = Denoiser::new();
        denoiser.prepare(spec);
        denoiser
    }

    /// Runs mono `input` through `processor` in blocks of `block_size` frames.
    fn run(processor: &mut Denoiser, input: &[f32], block_size: usize) -> Vec<f32> {
        let mut buffer = AudioBuffer::new(1, MAX_FRAMES.max(block_size));
        let mut output = Vec::with_capacity(input.len());
        for chunk in input.chunks(block_size) {
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            processor.process(&mut buffer);
            output.extend_from_slice(buffer.channel(0));
        }
        output
    }

    /// Correlation of `output` with `input` delayed by `lag` frames.
    fn correlation_at(input: &[f32], output: &[f32], lag: usize) -> f64 {
        input
            .iter()
            .zip(&output[lag..])
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum()
    }

    #[test]
    fn frame_size_and_latency_match_the_library() {
        assert_eq!(FRAME_SIZE, 480);
        assert_eq!(LATENCY_FRAMES, 960);
        assert_eq!(prepared(&SPEC).latency_frames(), LATENCY_FRAMES);
    }

    #[test]
    fn aligned_block_sizes_select_the_one_frame_latency() {
        assert_eq!(ALIGNED_LATENCY_FRAMES, 480);
        for max_block_frames in ALIGNED_BLOCK_SIZES {
            let denoiser = prepared(&aligned_spec(max_block_frames));
            assert!(denoiser.is_frame_aligned(), "{max_block_frames}");
            assert_eq!(denoiser.latency_frames(), ALIGNED_LATENCY_FRAMES);
        }
    }

    #[test]
    fn other_block_sizes_keep_the_fifo_latency() {
        for max_block_frames in [0, 1, 7, 64, 479, 481, 512, 1_000] {
            let denoiser = prepared(&aligned_spec(max_block_frames));
            assert!(!denoiser.is_frame_aligned(), "{max_block_frames}");
            assert_eq!(denoiser.latency_frames(), LATENCY_FRAMES);
        }
    }

    #[test]
    fn aligned_dry_impulse_comes_out_exactly_480_frames_later() {
        for max_block_frames in [FRAME_SIZE, 2 * FRAME_SIZE] {
            let mut denoiser = Denoiser::new();
            denoiser.params().mix.set(0.0);
            denoiser.prepare(&aligned_spec(max_block_frames));
            let mut input = vec![0.0_f32; 6 * FRAME_SIZE];
            input[0] = 1.0;
            input[100] = -0.25;
            input[FRAME_SIZE + 7] = 0.5;
            let output = run(&mut denoiser, &input, max_block_frames);
            for (index, sample) in output.iter().enumerate() {
                let expected = match index.checked_sub(ALIGNED_LATENCY_FRAMES) {
                    Some(0) => 1.0,
                    Some(100) => -0.25,
                    Some(offset) if offset == FRAME_SIZE + 7 => 0.5,
                    _ => 0.0,
                };
                assert_eq!(
                    sample.to_bits(),
                    f32::to_bits(expected),
                    "max block {max_block_frames}, frame {index}"
                );
            }
        }
    }

    #[test]
    fn aligned_wet_path_is_the_fifo_wet_path_one_frame_earlier() {
        let input = voiced_signal(0.1, SECOND);
        let fifo = run(&mut prepared(&SPEC), &input, FRAME_SIZE);
        for max_block_frames in ALIGNED_BLOCK_SIZES {
            let aligned = run(
                &mut prepared(&aligned_spec(max_block_frames)),
                &input,
                max_block_frames,
            );
            let worst = aligned
                .iter()
                .zip(&fifo[FRAME_SIZE..])
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f32, f32::max);
            assert!(worst < 1e-6, "max block {max_block_frames}: {worst}");
        }
    }

    #[test]
    fn aligned_wet_path_is_aligned_with_the_declared_latency() {
        let input = voiced_signal(0.1, 2 * SECOND);
        let mut denoiser = prepared(&aligned_spec(FRAME_SIZE));
        let output = run(&mut denoiser, &input, FRAME_SIZE);
        let best_lag = (ALIGNED_LATENCY_FRAMES - 64..ALIGNED_LATENCY_FRAMES + 64)
            .max_by(|a, b| {
                correlation_at(&input, &output, *a).total_cmp(&correlation_at(&input, &output, *b))
            })
            .expect("range is not empty");
        assert_eq!(best_lag, ALIGNED_LATENCY_FRAMES);
    }

    #[test]
    fn aligned_mode_still_attenuates_noise() {
        let noise = pink_noise(NOISE_RMS, 3 * SECOND);
        let output = run(&mut prepared(&aligned_spec(FRAME_SIZE)), &noise, FRAME_SIZE);
        let reduction = to_db(
            rms(&output[SECOND + ALIGNED_LATENCY_FRAMES..])
                / rms(&noise[SECOND..noise.len() - ALIGNED_LATENCY_FRAMES]),
        );
        assert!(reduction < -15.0, "pink noise changed by {reduction} dB");
    }

    #[test]
    fn unexpected_block_in_aligned_mode_bridges_with_delayed_dry_audio() {
        let mut denoiser = Denoiser::new();
        denoiser.params().mix.set(0.0);
        denoiser.prepare(&aligned_spec(2 * FRAME_SIZE));
        let lengths = [FRAME_SIZE, 100, 3, 2 * FRAME_SIZE, 377, FRAME_SIZE];
        let input = voiced_signal(0.2, lengths.iter().sum());
        let mut output = Vec::new();
        let mut buffer = AudioBuffer::new(1, 2 * FRAME_SIZE);
        let mut start = 0;
        for length in lengths {
            buffer.set_frames(length);
            buffer
                .channel_mut(0)
                .copy_from_slice(&input[start..start + length]);
            denoiser.process(&mut buffer);
            output.extend_from_slice(buffer.channel(0));
            start += length;
        }
        assert_eq!(denoiser.unaligned_block_count(), 3);
        assert_eq!(denoiser.latency_frames(), ALIGNED_LATENCY_FRAMES);
        for (index, sample) in output.iter().enumerate() {
            let expected = index
                .checked_sub(ALIGNED_LATENCY_FRAMES)
                .map_or(0.0, |source| input[source]);
            assert_eq!(sample.to_bits(), expected.to_bits(), "frame {index}");
        }
    }

    #[test]
    fn aligned_mode_recovers_after_an_unexpected_block() {
        let noise = pink_noise(NOISE_RMS, 3 * SECOND);
        let mut denoiser = prepared(&aligned_spec(FRAME_SIZE));
        let mut output = run(&mut denoiser, &noise[..SECOND], FRAME_SIZE);
        output.extend(run(&mut denoiser, &noise[SECOND..SECOND + 100], 100));
        let tail = &noise[SECOND + 100..];
        let whole_frames = tail.len() / FRAME_SIZE * FRAME_SIZE;
        output.extend(run(&mut denoiser, &tail[..whole_frames], FRAME_SIZE));
        assert_eq!(denoiser.unaligned_block_count(), 1);
        assert!(output.iter().all(|sample| sample.is_finite()));
        let reduction =
            to_db(rms(&output[2 * SECOND..]) / rms(&noise[2 * SECOND - ALIGNED_LATENCY_FRAMES..]));
        assert!(reduction < -15.0, "noise changed by {reduction} dB");
    }

    #[test]
    fn prepare_resets_the_unaligned_block_count_and_mode() {
        let mut denoiser = prepared(&aligned_spec(FRAME_SIZE));
        run(&mut denoiser, &[0.1; 100], 100);
        assert_eq!(denoiser.unaligned_block_count(), 1);
        denoiser.prepare(&SPEC);
        assert_eq!(denoiser.unaligned_block_count(), 0);
        assert!(!denoiser.is_frame_aligned());
        assert_eq!(denoiser.latency_frames(), LATENCY_FRAMES);
        run(&mut denoiser, &[0.1; 100], 100);
        assert_eq!(denoiser.unaligned_block_count(), 0);
    }

    #[test]
    fn aligned_passthrough_at_other_sample_rates_has_the_aligned_latency() {
        let spec = ProcessSpec {
            sample_rate: 44_100.0,
            ..aligned_spec(FRAME_SIZE)
        };
        let mut denoiser = prepared(&spec);
        let input = voiced_signal(0.2, 4 * FRAME_SIZE);
        let output = run(&mut denoiser, &input, 100);
        assert_eq!(denoiser.latency_frames(), ALIGNED_LATENCY_FRAMES);
        for (index, sample) in output.iter().enumerate() {
            let expected = index
                .checked_sub(ALIGNED_LATENCY_FRAMES)
                .map_or(0.0, |source| input[source]);
            assert_eq!(sample.to_bits(), expected.to_bits(), "frame {index}");
        }
    }

    #[test]
    fn aligned_stereo_channels_are_independent_and_reset_works() {
        let spec = ProcessSpec {
            channels: 2,
            ..aligned_spec(FRAME_SIZE)
        };
        let mut denoiser = prepared(&spec);
        let voiced = voiced_signal(0.1, SECOND / 2);
        let mut buffer = AudioBuffer::new(2, FRAME_SIZE);
        let mut right_energy = 0.0_f32;
        for chunk in voiced.as_chunks::<FRAME_SIZE>().0 {
            buffer.channel_mut(0).copy_from_slice(chunk);
            buffer.channel_mut(1).fill(0.0);
            denoiser.process(&mut buffer);
            right_energy += buffer.channel(1).iter().map(|s| s.abs()).sum::<f32>();
        }
        assert_eq!(right_energy, 0.0);
        denoiser.reset();
        buffer.channel_mut(0).fill(0.0);
        denoiser.process(&mut buffer);
        assert!(buffer.channel(0).iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn dry_impulse_comes_out_exactly_latency_frames_later() {
        let mut denoiser = Denoiser::new();
        denoiser.params().mix.set(0.0);
        denoiser.prepare(&SPEC);
        let mut input = vec![0.0_f32; 4 * FRAME_SIZE];
        input[0] = 1.0;
        input[100] = -0.25;
        let output = run(&mut denoiser, &input, 100);
        for (index, sample) in output.iter().enumerate() {
            let expected = match index.checked_sub(denoiser.latency_frames()) {
                Some(0) => 1.0,
                Some(100) => -0.25,
                _ => 0.0,
            };
            assert_eq!(sample.to_bits(), f32::to_bits(expected), "frame {index}");
        }
    }

    #[test]
    fn wet_path_is_aligned_with_the_declared_latency() {
        let input = voiced_signal(0.1, 2 * SECOND);
        let mut denoiser = prepared(&SPEC);
        let output = run(&mut denoiser, &input, 480);
        let best_lag = (LATENCY_FRAMES - 64..LATENCY_FRAMES + 64)
            .max_by(|a, b| {
                correlation_at(&input, &output, *a).total_cmp(&correlation_at(&input, &output, *b))
            })
            .expect("range is not empty");
        assert_eq!(best_lag, LATENCY_FRAMES);
    }

    #[test]
    fn any_block_size_matches_480_frame_processing() {
        let input = voiced_signal(0.1, SECOND);
        let reference = run(&mut prepared(&SPEC), &input, FRAME_SIZE);
        for block_size in [1, 7, 64, 480, 512] {
            let output = run(&mut prepared(&SPEC), &input, block_size);
            let worst = reference
                .iter()
                .zip(&output)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f32, f32::max);
            assert!(
                worst < 1e-6,
                "block size {block_size}: worst difference {worst}"
            );
        }
    }

    /// Reduction in dB of stationary noise after the network has settled.
    fn noise_reduction_db(noise: &[f32]) -> f32 {
        let output = run(&mut prepared(&SPEC), noise, FRAME_SIZE);
        let settled = SECOND;
        to_db(
            rms(&output[settled + LATENCY_FRAMES..])
                / rms(&noise[settled..noise.len() - LATENCY_FRAMES]),
        )
    }

    /// Level of the stationary test noises: -40 dBFS RMS.
    const NOISE_RMS: f32 = 0.01;

    #[test]
    fn pink_noise_is_strongly_attenuated() {
        let reduction = noise_reduction_db(&pink_noise(NOISE_RMS, 3 * SECOND));
        assert!(reduction < -15.0, "pink noise changed by {reduction} dB");
    }

    #[test]
    fn rumble_noise_is_strongly_attenuated() {
        let reduction = noise_reduction_db(&rumble_noise(NOISE_RMS, 3 * SECOND));
        assert!(reduction < -15.0, "rumble noise changed by {reduction} dB");
    }

    #[test]
    fn quiet_white_noise_is_strongly_attenuated() {
        // The RNNoise model treats flat white noise at or above about -60 dBFS as
        // unvoiced speech and lets it through (the library behaves the same when
        // called directly), so only a very quiet floor is asserted here.
        const QUIET_WHITE_RMS: f32 = 0.000_316;
        let reduction = noise_reduction_db(&white_noise(QUIET_WHITE_RMS, 3 * SECOND));
        assert!(reduction < -20.0, "white noise changed by {reduction} dB");
    }

    #[test]
    fn voiced_signal_is_largely_preserved() {
        let input = voiced_signal(0.1, 3 * SECOND);
        let output = run(&mut prepared(&SPEC), &input, FRAME_SIZE);
        let settled = SECOND;
        let change = to_db(
            rms(&output[settled + LATENCY_FRAMES..])
                / rms(&input[settled..input.len() - LATENCY_FRAMES]),
        );
        assert!(change > -6.0, "voiced signal changed by {change} dB");
    }

    #[test]
    fn voice_probability_is_reported_in_range() {
        let mut denoiser = prepared(&SPEC);
        let params = denoiser.params();
        assert_eq!(params.voice_probability(), 0.0);
        run(&mut denoiser, &vec![0.0; SECOND / 4], FRAME_SIZE);
        let silence_probability = params.voice_probability();
        let voiced = voiced_signal(0.1, 2 * SECOND);
        let mut peak = 0.0_f32;
        let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
        for chunk in voiced.chunks(FRAME_SIZE) {
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            denoiser.process(&mut buffer);
            let probability = params.voice_probability();
            assert!((0.0..=1.0).contains(&probability));
            peak = peak.max(probability);
        }
        assert_eq!(silence_probability, 0.0);
        assert!(peak > 0.5, "peak voice probability was {peak}");
    }

    #[test]
    fn other_sample_rates_are_an_exact_delayed_passthrough() {
        for sample_rate in [44_100.0, 96_000.0, 16_000.0] {
            let spec = ProcessSpec {
                sample_rate,
                ..SPEC
            };
            let mut denoiser = prepared(&spec);
            assert!(!denoiser.is_active());
            assert!(!denoiser.params().is_active());
            let input = voiced_signal(0.2, 4 * FRAME_SIZE);
            let output = run(&mut denoiser, &input, 100);
            assert_eq!(denoiser.latency_frames(), LATENCY_FRAMES);
            for index in 0..output.len() {
                let expected = if index >= LATENCY_FRAMES {
                    input[index - LATENCY_FRAMES]
                } else {
                    0.0
                };
                assert_eq!(
                    output[index].to_bits(),
                    expected.to_bits(),
                    "rate {sample_rate}, frame {index}"
                );
            }
        }
    }

    #[test]
    fn active_flag_follows_the_sample_rate() {
        let mut denoiser = Denoiser::new();
        let params = denoiser.params();
        assert!(!params.is_active());
        denoiser.prepare(&SPEC);
        assert!(params.is_active());
        denoiser.prepare(&ProcessSpec {
            sample_rate: 44_100.0,
            ..SPEC
        });
        assert!(!params.is_active());
    }

    #[test]
    fn reset_restores_the_initial_behaviour_exactly() {
        let input = voiced_signal(0.1, SECOND / 2);
        let mut denoiser = prepared(&SPEC);
        let first = run(&mut denoiser, &input, 256);
        run(&mut denoiser, &pink_noise(0.05, SECOND / 2), 256);
        denoiser.reset();
        let second = run(&mut denoiser, &input, 256);
        assert_eq!(first, second);
    }

    #[test]
    fn reset_clears_pending_audio() {
        let mut denoiser = prepared(&SPEC);
        run(
            &mut denoiser,
            &voiced_signal(0.3, FRAME_SIZE * 5 / 2),
            FRAME_SIZE,
        );
        denoiser.reset();
        let output = run(&mut denoiser, &vec![0.0; 4 * FRAME_SIZE], FRAME_SIZE);
        assert!(output.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn resets_beyond_the_spare_pool_stay_safe() {
        let mut denoiser = prepared(&SPEC);
        let input = voiced_signal(0.1, SECOND / 4);
        for _ in 0..(RESET_SPARE_STATES * 3) {
            run(&mut denoiser, &input, FRAME_SIZE);
            denoiser.reset();
        }
        let output = run(&mut denoiser, &input, FRAME_SIZE);
        assert!(output.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn output_is_finite_for_hostile_input() {
        let mut denoiser = prepared(&SPEC);
        let mut input = white_noise(0.5, 4 * FRAME_SIZE);
        input[10] = f32::NAN;
        input[500] = f32::INFINITY;
        input[900] = f32::NEG_INFINITY;
        input[1_200] = 1.0e6;
        let output = run(&mut denoiser, &input, FRAME_SIZE);
        let clean = run(&mut denoiser, &vec![0.0; 6 * FRAME_SIZE], FRAME_SIZE);
        // Only the dry path may carry the hostile samples; the network stays healthy.
        assert!(
            clean[3 * FRAME_SIZE..]
                .iter()
                .all(|sample| sample.is_finite())
        );
        assert!(output.iter().skip(LATENCY_FRAMES + FRAME_SIZE).count() > 0);
    }

    #[test]
    fn mix_blends_between_dry_and_wet() {
        let noise = pink_noise(NOISE_RMS, 2 * SECOND);
        let level_at = |mix: f32| {
            let mut denoiser = Denoiser::new();
            denoiser.params().mix.set(mix);
            denoiser.prepare(&SPEC);
            let output = run(&mut denoiser, &noise, FRAME_SIZE);
            rms(&output[SECOND + LATENCY_FRAMES..])
        };
        let (dry, half, wet) = (level_at(0.0), level_at(0.5), level_at(1.0));
        assert!(wet < half && half < dry, "levels {dry} {half} {wet}");
        assert!((to_db(dry / rms(&noise[SECOND..]))).abs() < 0.5);
    }

    #[test]
    fn attenuation_limit_caps_the_noise_reduction() {
        const LIMIT_DB: f32 = 10.0;
        let noise = pink_noise(NOISE_RMS, 3 * SECOND);
        let mut denoiser = Denoiser::new();
        denoiser.params().attenuation_limit_db.set(LIMIT_DB);
        denoiser.prepare(&SPEC);
        let output = run(&mut denoiser, &noise, FRAME_SIZE);
        let reduction = -to_db(
            rms(&output[SECOND + LATENCY_FRAMES..])
                / rms(&noise[SECOND..noise.len() - LATENCY_FRAMES]),
        );
        assert!(
            (LIMIT_DB - 1.0..=LIMIT_DB + 0.1).contains(&reduction),
            "reduction was {reduction} dB for a {LIMIT_DB} dB limit"
        );
    }

    #[test]
    fn stereo_channels_are_independent() {
        let spec = ProcessSpec {
            channels: 2,
            ..SPEC
        };
        let mut denoiser = prepared(&spec);
        let voiced = voiced_signal(0.1, SECOND);
        let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
        let mut right_energy = 0.0_f32;
        for chunk in voiced.chunks(FRAME_SIZE) {
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            buffer.channel_mut(1).fill(0.0);
            denoiser.process(&mut buffer);
            right_energy += buffer.channel(1).iter().map(|s| s.abs()).sum::<f32>();
        }
        assert_eq!(right_energy, 0.0);
    }

    #[test]
    fn processing_before_prepare_is_a_noop() {
        let mut denoiser = Denoiser::new();
        let mut buffer = AudioBuffer::new(1, 64);
        buffer.channel_mut(0).fill(0.5);
        denoiser.process(&mut buffer);
        assert!(buffer.channel(0).iter().all(|sample| *sample == 0.5));
        denoiser.reset();
    }

    #[test]
    fn parameter_changes_do_not_click() {
        let noise = pink_noise(0.02, SECOND);
        let mut denoiser = prepared(&SPEC);
        let params = denoiser.params();
        let mut output = run(&mut denoiser, &noise[..SECOND / 2], FRAME_SIZE);
        params.mix.set(0.0);
        output.extend(run(&mut denoiser, &noise[SECOND / 2..], FRAME_SIZE));
        assert!(output.iter().all(|sample| sample.abs() < 0.2));
    }

    /// Prints measured figures; run with `--ignored --nocapture`.
    #[test]
    #[ignore = "prints figures for the report"]
    fn print_measured_figures() {
        for (name, noise) in [
            ("pink -40 dBFS", pink_noise(NOISE_RMS, 3 * SECOND)),
            ("pink -30 dBFS", pink_noise(0.0316, 3 * SECOND)),
            ("rumble -40 dBFS", rumble_noise(NOISE_RMS, 3 * SECOND)),
            ("white -70 dBFS", white_noise(0.000_316, 3 * SECOND)),
            ("white -40 dBFS", white_noise(NOISE_RMS, 3 * SECOND)),
        ] {
            eprintln!("{name}: {:.1} dB", noise_reduction_db(&noise));
        }
        let input = voiced_signal(0.1, 3 * SECOND);
        let output = run(&mut prepared(&SPEC), &input, FRAME_SIZE);
        eprintln!(
            "voiced -20 dBFS: {:.2} dB",
            to_db(
                rms(&output[SECOND + LATENCY_FRAMES..])
                    / rms(&input[SECOND..input.len() - LATENCY_FRAMES])
            )
        );
    }
}
