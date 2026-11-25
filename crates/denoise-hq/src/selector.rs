//! [`DenoiseSelector`]: the denoise module's processor, switching between RNNoise ("Standard")
//! and DeepFilterNet 3 ("High quality") without a click.
//!
//! Both engines share one [`DenoiserParams`], so mix, attenuation limit and the voice meter
//! behave the same whichever is active. Switching has three stages:
//!
//! 1. **Steady**: only the active engine runs.
//! 2. **Warming**: the incoming engine is reset and fed the live signal in parallel while the old
//!    engine is still heard, until the new one has produced real output (its latency elapsed).
//!    DeepFilterNet's model is loaded in the background on request; the switch waits for it.
//! 3. **Fading**: both outputs are cross-faded over [`FADE_SECONDS`], then only the new engine
//!    runs. The idle engine costs nothing (the worker thread just sleeps).

use crate::hq::{HqDenoiser, HqHandle, HqStatus};
use crate::worker::HOP_FRAMES;
use fs_dsp::denoise::{Denoiser, DenoiserParams};
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Length of the cross-fade between the engines.
pub const FADE_SECONDS: f32 = 0.030;

/// The selectable denoise engines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenoiseEngine {
    /// RNNoise: 10 ms latency, negligible CPU.
    Standard,
    /// DeepFilterNet 3: about 50 ms latency and a few percent of a core.
    HighQuality,
}

impl DenoiseEngine {
    pub const ALL: [Self; 2] = [Self::Standard, Self::HighQuality];

    /// Option ids, parallel to [`Self::ALL`].
    pub const IDS: [&'static str; 2] = ["standard", "high_quality"];

    pub fn index(self) -> usize {
        match self {
            Self::Standard => 0,
            Self::HighQuality => 1,
        }
    }

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    fn other(self) -> Self {
        match self {
            Self::Standard => Self::HighQuality,
            Self::HighQuality => Self::Standard,
        }
    }
}

/// Control-side handle: pick the engine and watch the high-quality model load.
#[derive(Debug, Clone)]
pub struct EngineControl {
    requested: Arc<AtomicUsize>,
    hq: HqHandle,
}

impl EngineControl {
    pub fn requested(&self) -> DenoiseEngine {
        DenoiseEngine::from_index(self.requested.load(Ordering::Relaxed))
            .unwrap_or(DenoiseEngine::Standard)
    }

    /// Selects an engine. Asking for the high-quality one starts loading its model.
    pub fn request(&self, engine: DenoiseEngine) {
        if engine == DenoiseEngine::HighQuality {
            self.hq.request();
        }
        self.requested.store(engine.index(), Ordering::Relaxed);
    }

    pub fn hq_status(&self) -> HqStatus {
        self.hq.status()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Steady(DenoiseEngine),
    Warming {
        from: DenoiseEngine,
        remaining_frames: usize,
    },
    Fading {
        from: DenoiseEngine,
        position: usize,
    },
}

pub struct DenoiseSelector {
    standard: Denoiser,
    hq: HqDenoiser,
    params: DenoiserParams,
    control: EngineControl,
    scratch: AudioBuffer,
    state: State,
    fade_frames: usize,
}

impl DenoiseSelector {
    pub fn new() -> Self {
        let standard = Denoiser::new();
        let params = standard.params();
        let hq = HqDenoiser::new(params.clone());
        let control = EngineControl {
            requested: Arc::new(AtomicUsize::new(DenoiseEngine::Standard.index())),
            hq: hq.handle(),
        };
        Self {
            standard,
            hq,
            params,
            control,
            scratch: AudioBuffer::new(1, 1),
            state: State::Steady(DenoiseEngine::Standard),
            fade_frames: 1,
        }
    }

    pub fn params(&self) -> DenoiserParams {
        self.params.clone()
    }

    pub fn control(&self) -> EngineControl {
        self.control.clone()
    }

    fn engine(&self, engine: DenoiseEngine) -> &dyn Processor {
        match engine {
            DenoiseEngine::Standard => &self.standard,
            DenoiseEngine::HighQuality => &self.hq,
        }
    }

    fn engine_mut(&mut self, engine: DenoiseEngine) -> &mut dyn Processor {
        match engine {
            DenoiseEngine::Standard => &mut self.standard,
            DenoiseEngine::HighQuality => &mut self.hq,
        }
    }

    fn update_state(&mut self) {
        let wanted = self.control.requested();
        match self.state {
            State::Steady(current) if wanted != current => {
                if wanted == DenoiseEngine::HighQuality && !self.hq.is_ready() {
                    return;
                }
                let incoming = self.engine_mut(wanted);
                incoming.reset();
                // The incoming engine's first real output appears after its latency; one more
                // hop of margin avoids fading into its start-up silence.
                let remaining_frames = incoming.latency_frames() + HOP_FRAMES;
                self.state = State::Warming {
                    from: current,
                    remaining_frames,
                };
            }
            // Changing one's mind during the warm-up costs nothing: the old engine never left.
            State::Warming { from, .. } if wanted == from => self.state = State::Steady(from),
            _ => {}
        }
    }

    /// The engine whose latency the chain currently has to account for.
    fn output_engine(&self) -> DenoiseEngine {
        match self.state {
            State::Steady(engine) | State::Warming { from: engine, .. } => engine,
            State::Fading { from, .. } => from.other(),
        }
    }

    fn copy_to_scratch(&mut self, buffer: &AudioBuffer) {
        let frames = buffer.frames();
        self.scratch.set_frames(frames);
        for channel in 0..buffer.channel_count().min(self.scratch.channel_count()) {
            self.scratch
                .channel_mut(channel)
                .copy_from_slice(buffer.channel(channel));
        }
    }

    /// Runs the outgoing engine on `buffer` and the incoming one on a copy of the input.
    fn process_both(&mut self, buffer: &mut AudioBuffer, from: DenoiseEngine) {
        self.copy_to_scratch(buffer);
        let (outgoing, incoming): (&mut dyn Processor, &mut dyn Processor) = match from {
            DenoiseEngine::Standard => (&mut self.standard, &mut self.hq),
            DenoiseEngine::HighQuality => (&mut self.hq, &mut self.standard),
        };
        outgoing.process(buffer);
        incoming.process(&mut self.scratch);
    }

    /// `buffer` holds the outgoing engine's output, `scratch` the incoming one's.
    fn crossfade(&mut self, buffer: &mut AudioBuffer, position: usize) {
        let fade = self.fade_frames as f32;
        for channel in 0..buffer.channel_count().min(self.scratch.channel_count()) {
            let incoming = self.scratch.channel(channel);
            for (index, (sample, new)) in buffer
                .channel_mut(channel)
                .iter_mut()
                .zip(incoming)
                .enumerate()
            {
                let gain = ((position + index) as f32 / fade).min(1.0);
                *sample += (new - *sample) * gain;
            }
        }
    }
}

impl Default for DenoiseSelector {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for DenoiseSelector {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.standard.prepare(spec);
        self.hq.prepare(spec);
        self.scratch = AudioBuffer::for_spec(spec);
        self.fade_frames = ((FADE_SECONDS * spec.sample_rate) as usize).max(1);
        // Start from the cheap engine; a requested high-quality one is warmed in once ready.
        self.state = State::Steady(DenoiseEngine::Standard);
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.update_state();
        let frames = buffer.frames();
        match self.state {
            State::Steady(engine) => self.engine_mut(engine).process(buffer),
            State::Warming {
                from,
                remaining_frames,
            } => {
                self.process_both(buffer, from);
                self.state = match remaining_frames.checked_sub(frames) {
                    Some(left) if left > 0 => State::Warming {
                        from,
                        remaining_frames: left,
                    },
                    _ => State::Fading { from, position: 0 },
                };
            }
            State::Fading { from, position } => {
                self.process_both(buffer, from);
                self.crossfade(buffer, position);
                let position = position + frames;
                self.state = if position >= self.fade_frames {
                    State::Steady(from.other())
                } else {
                    State::Fading { from, position }
                };
            }
        }
    }

    fn reset(&mut self) {
        let output = self.output_engine();
        self.standard.reset();
        self.hq.reset();
        self.state = State::Steady(output);
    }

    fn latency_frames(&self) -> usize {
        self.engine(self.output_engine()).latency_frames()
    }
}
