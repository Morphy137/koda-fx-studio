//! Convolution reverb that applies the user's own impulse response (roadmap task 5.6).
//!
//! [`IrReverb`] convolves each channel with a mono impulse response using a non-uniform
//! partitioned FFT: the first 128 taps run directly in the time domain and the rest in three
//! overlap-save stages with blocks of 128, 1 024 and 4 096 frames. Every stage starts at least
//! one of its own blocks into the response, so its output is ready before it is needed and the
//! effect adds **zero latency**.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬──────────────────────────────────────────┬─► (dry / wet) ─► output
//!        └─► [direct head + 3 FFT stages] ─► [pre-delay] ─┘
//! ```
//!
//! * **Loading:** [`IrKernel::build`] normalises, caps (6 s) and partitions a response off the
//!   audio thread; [`IrReverbControl::load`] hands it over through a lock-free queue and the
//!   audio thread crossfades from the old response to the new one. Nothing is allocated or
//!   freed on the audio thread: replaced kernels travel back to the control side to be dropped.
//! * **Cost:** about 1 000 flops per frame per channel for a 3 s response, with an FFT peak every
//!   4 096 frames (the three stages are phase-staggered so their peaks do not coincide).
//! * **Bypass:** without a response, or with `mix == 0`, the buffer is left untouched.

mod engine;
mod kernel;

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;
use rtrb::{Consumer, Producer, RingBuffer};

use engine::{Engine, LayerWork, make_work};
pub use kernel::{HEAD_TAPS, IrError, IrKernel, MAX_IR_FRAMES, MAX_IR_SECONDS, trim_silence};
use kernel::{LAYER_COUNT, LayerPlan, make_plans};

/// Longest pre-delay, in milliseconds.
pub const PRE_DELAY_MAX_MS: f32 = 200.0;
/// Default pre-delay, in milliseconds.
pub const PRE_DELAY_DEFAULT_MS: f32 = 0.0;
/// Default dry/wet mix.
pub const DEFAULT_MIX: f32 = 0.3;
/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;
/// Length of the crossfade between two impulse responses, in seconds.
pub const CROSSFADE_SECONDS: f32 = 0.060;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const INPUT_LIMIT: f32 = 1_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;
/// Messages the control side may have queued towards the audio thread.
const COMMAND_CAPACITY: usize = 4;
/// Kernels travelling back; at most `COMMAND_CAPACITY + 2` exist at once.
const RETURN_CAPACITY: usize = COMMAND_CAPACITY + 4;

/// Lock-free parameters for [`IrReverb`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct IrReverbParams {
    /// Delay before the reverberation starts, in milliseconds (`0..=PRE_DELAY_MAX_MS`).
    pub pre_delay_ms: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl IrReverbParams {
    /// Creates parameters with their defaults. Allocates.
    pub fn new() -> Self {
        Self {
            pre_delay_ms: FloatParam::new(PRE_DELAY_DEFAULT_MS, 0.0, PRE_DELAY_MAX_MS),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for IrReverbParams {
    fn default() -> Self {
        Self::new()
    }
}

enum Command {
    Load(Box<IrKernel>),
    Clear,
}

/// The queue towards the audio thread is full; try again shortly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueFull;

impl std::fmt::Display for QueueFull {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the impulse response queue is full")
    }
}

impl std::error::Error for QueueFull {}

/// Control-thread end of an [`IrReverb`]: parameters plus the impulse response hand-over.
pub struct IrReverbControl {
    params: IrReverbParams,
    commands: Producer<Command>,
    retired: Consumer<Box<IrKernel>>,
}

impl IrReverbControl {
    /// A clone of the parameter handle.
    pub fn params(&self) -> IrReverbParams {
        self.params.clone()
    }

    /// Hands a prepared kernel to the audio thread, which crossfades to it. When the queue is
    /// full (the audio thread is not consuming, e.g. the module is bypassed) the kernel comes
    /// back so the caller can retry later.
    pub fn load(&mut self, kernel: IrKernel) -> Result<(), IrKernel> {
        self.drop_retired();
        match self.commands.push(Command::Load(Box::new(kernel))) {
            Ok(()) => Ok(()),
            Err(rtrb::PushError::Full(Command::Load(kernel))) => Err(*kernel),
            Err(rtrb::PushError::Full(Command::Clear)) => unreachable!("a load was pushed"),
        }
    }

    /// Removes the current response (the effect becomes a bypass).
    pub fn clear(&mut self) -> Result<(), QueueFull> {
        self.drop_retired();
        self.commands.push(Command::Clear).map_err(|_| QueueFull)
    }

    /// Frees the kernels the audio thread no longer uses.
    fn drop_retired(&mut self) {
        while self.retired.pop().is_ok() {}
    }
}

impl std::fmt::Debug for IrReverbControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IrReverbControl").finish_non_exhaustive()
    }
}

/// Convolution reverb implementing [`Processor`].
pub struct IrReverb {
    params: IrReverbParams,
    sample_rate: f32,
    channels: usize,
    max_block: usize,
    commands: Consumer<Command>,
    retired: Producer<Box<IrKernel>>,
    plans: [LayerPlan; LAYER_COUNT],
    work: [LayerWork; LAYER_COUNT],
    engines: [Engine; 2],
    /// Engine whose response is audible (the one being faded out while `fade_pos` is set).
    active: usize,
    /// Frames into the crossfade, `None` when no crossfade is running.
    fade_pos: Option<usize>,
    fade_frames: usize,
    dry: Vec<Vec<f32>>,
    wet_active: Vec<Vec<f32>>,
    wet_other: Vec<Vec<f32>>,
    pre_delay_lines: Vec<Vec<f32>>,
    pre_delay_pos: usize,
    pre_delay_ms: SmoothedValue,
    mix: SmoothedValue,
}

impl std::fmt::Debug for IrReverb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IrReverb")
            .field("sample_rate", &self.sample_rate)
            .field("active", &self.active)
            .finish_non_exhaustive()
    }
}

impl IrReverb {
    /// Creates the processor with its control handle. Allocates.
    pub fn with_control() -> (Self, IrReverbControl) {
        let params = IrReverbParams::new();
        let (command_tx, command_rx) = RingBuffer::new(COMMAND_CAPACITY);
        let (retired_tx, retired_rx) = RingBuffer::new(RETURN_CAPACITY);
        let plans = make_plans();
        let work = make_work(&plans);
        let mut reverb = Self {
            params: params.clone(),
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            channels: 0,
            max_block: 0,
            commands: command_rx,
            retired: retired_tx,
            plans,
            work,
            engines: [Engine::new(0), Engine::new(0)],
            active: 0,
            fade_pos: None,
            fade_frames: 1,
            dry: Vec::new(),
            wet_active: Vec::new(),
            wet_other: Vec::new(),
            pre_delay_lines: Vec::new(),
            pre_delay_pos: 0,
            pre_delay_ms: SmoothedValue::new(params.pre_delay_ms.get(), SMOOTHING_SECONDS),
            mix: SmoothedValue::new(params.mix.get(), SMOOTHING_SECONDS),
        };
        reverb.prepare(&ProcessSpec {
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            max_block_frames: 480,
            channels: 1,
        });
        let control = IrReverbControl {
            params,
            commands: command_tx,
            retired: retired_rx,
        };
        (reverb, control)
    }

    fn pre_delay_capacity(sample_rate: f32) -> usize {
        ((PRE_DELAY_MAX_MS * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize + 4)
            .next_power_of_two()
    }

    /// Sends a kernel back for the control side to drop. The ring is sized so it never fills; if
    /// it somehow did, leaking the kernel beats freeing it on the audio thread.
    fn retire(&mut self, kernel: Option<Box<IrKernel>>) {
        if let Some(kernel) = kernel
            && let Err(rtrb::PushError::Full(kernel)) = self.retired.push(kernel)
        {
            std::mem::forget(kernel);
        }
    }

    fn poll_commands(&mut self) {
        if self.fade_pos.is_some() {
            return;
        }
        let Ok(command) = self.commands.pop() else {
            return;
        };
        let incoming = match command {
            Command::Load(kernel) if kernel.sample_rate() == self.sample_rate => Some(kernel),
            Command::Load(kernel) => {
                self.retire(Some(kernel));
                return;
            }
            Command::Clear => None,
        };
        let spare = 1 - self.active;
        let stale = self.engines[spare].install(incoming);
        self.retire(stale);
        self.fade_pos = Some(0);
    }

    fn finish_fade(&mut self) {
        let outgoing = self.active;
        self.active = 1 - self.active;
        let old = self.engines[outgoing].install(None);
        self.retire(old);
        self.fade_pos = None;
    }
}

impl Processor for IrReverb {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = if spec.sample_rate.is_finite() && spec.sample_rate > 0.0 {
            spec.sample_rate
        } else {
            DEFAULT_SAMPLE_RATE_HZ
        };
        self.channels = spec.channels.clamp(1, MAX_CHANNELS);
        self.max_block = spec.max_block_frames.max(1);
        self.fade_frames = ((CROSSFADE_SECONDS * self.sample_rate) as usize).max(1);

        let kept = self.engines[self.active].kernel.take();
        self.engines = [Engine::new(self.channels), Engine::new(self.channels)];
        self.active = 0;
        self.fade_pos = None;
        self.engines[0].kernel = kept.filter(|k| k.sample_rate() == self.sample_rate);

        let block = vec![0.0; self.max_block];
        self.dry = vec![block.clone(); self.channels];
        self.wet_active = vec![block.clone(); self.channels];
        self.wet_other = vec![block; self.channels];
        self.pre_delay_lines =
            vec![vec![0.0; Self::pre_delay_capacity(self.sample_rate)]; self.channels];
        self.pre_delay_pos = 0;

        self.pre_delay_ms.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);
        self.pre_delay_ms.set_target(self.params.pre_delay_ms.get());
        self.mix.set_target(self.params.mix.get());
        self.pre_delay_ms.snap_to_target();
        self.mix.snap_to_target();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.poll_commands();
        self.pre_delay_ms.set_target(self.params.pre_delay_ms.get());
        self.mix.set_target(self.params.mix.get());

        let frames = buffer.frames().min(self.max_block);
        let channels = buffer.channel_count().min(self.channels);
        let fading = self.fade_pos.is_some();
        if channels == 0
            || (!fading && self.engines[self.active].kernel.is_none())
            || (!fading && !self.mix.is_smoothing() && self.mix.current() <= 0.0)
        {
            self.mix.skip(frames);
            self.pre_delay_ms.skip(frames);
            return;
        }

        for ch in 0..channels {
            for (dst, &src) in self.dry[ch][..frames].iter_mut().zip(buffer.channel(ch)) {
                *dst = if src.is_finite() {
                    src.clamp(-INPUT_LIMIT, INPUT_LIMIT)
                } else {
                    0.0
                };
            }
            let active = self.active;
            self.engines[active].process_channel(
                ch,
                &mut self.work,
                &self.plans,
                &self.dry[ch][..frames],
                &mut self.wet_active[ch][..frames],
            );
            if fading {
                self.engines[1 - active].process_channel(
                    ch,
                    &mut self.work,
                    &self.plans,
                    &self.dry[ch][..frames],
                    &mut self.wet_other[ch][..frames],
                );
            }
        }

        let capacity = self.pre_delay_lines[0].len();
        let mask = capacity - 1;
        let frames_per_ms = self.sample_rate / MILLISECONDS_PER_SECOND;
        for frame in 0..frames {
            // Equal-power crossfade from the active engine to the other one.
            let (active_weight, other_weight) = match self.fade_pos {
                Some(pos) => {
                    let t = pos as f32 / self.fade_frames as f32;
                    let (sin, cos) = (t * std::f32::consts::FRAC_PI_2).sin_cos();
                    self.fade_pos = Some(pos + 1);
                    (cos, sin)
                }
                None => (1.0, 0.0),
            };
            let delay =
                (self.pre_delay_ms.next() * frames_per_ms).clamp(0.0, (capacity - 2) as f32 - 1.0);
            let mix = self.mix.next();
            let whole = delay.floor() as usize;
            let fraction = delay - whole as f32;
            let write = self.pre_delay_pos;
            for ch in 0..channels {
                let mut wet = self.wet_active[ch][frame] * active_weight;
                if fading {
                    wet += self.wet_other[ch][frame] * other_weight;
                }
                // The tap sits `delay` frames behind this frame's write position.
                let line = &mut self.pre_delay_lines[ch];
                line[write] = wet;
                let near = line[write.wrapping_sub(whole) & mask];
                let far = line[write.wrapping_sub(whole + 1) & mask];
                let delayed = near + fraction * (far - near);
                let dry = self.dry[ch][frame];
                buffer.channel_mut(ch)[frame] = dry * (1.0 - mix) + delayed * mix;
            }
            self.pre_delay_pos = (write + 1) & mask;
            if self.fade_pos.is_some_and(|pos| pos >= self.fade_frames) {
                self.finish_fade();
            }
        }
    }

    fn reset(&mut self) {
        for engine in &mut self.engines {
            engine.reset();
        }
        for line in &mut self.pre_delay_lines {
            line.fill(0.0);
        }
        self.pre_delay_pos = 0;
        self.mix.snap_to_target();
        self.pre_delay_ms.snap_to_target();
    }

    fn latency_frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests;
