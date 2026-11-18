//! Shared helpers for the integration tests: module factory, signals and block driving.
//!
//! Every test binary compiles this file on its own, so items that a given binary does
//! not use would trigger `dead_code`.
#![allow(dead_code)]

use fs_dsp::biquad::BiquadFilterKind;
use fs_dsp::compressor::Compressor;
use fs_dsp::deesser::DeEsser;
use fs_dsp::denoise::Denoiser;
use fs_dsp::eq::{EQ_BAND_COUNT, KindParam, ParametricEq};
use fs_dsp::gain::GainProcessor;
use fs_dsp::gate::NoiseGate;
use fs_dsp::limiter::Limiter;
use fs_dsp::param::{BoolParam, FloatParam};
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_dsp::saturation::{Character, CharacterParam, Saturator};

pub const SAMPLE_RATE_HZ: f32 = 48_000.0;
pub const MAX_FRAMES: usize = 1024;

pub fn spec(channels: usize) -> ProcessSpec {
    ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: MAX_FRAMES,
        channels,
    }
}

/// Small deterministic xorshift generator (no dependency, reproducible failures).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// Uniform in `0.0..1.0`.
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform in `-1.0..1.0`.
    pub fn bipolar(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }

    pub fn below(&mut self, bound: usize) -> usize {
        (self.next_u64() % bound as u64) as usize
    }
}

/// A control of a processor, type-erased so tests can sweep every parameter.
pub enum Knob {
    Float(FloatParam),
    Bool(BoolParam),
    Character(CharacterParam),
    Kind(KindParam),
}

impl Knob {
    /// Places the knob at `fraction` (0..=1) of its range.
    pub fn set_fraction(&self, fraction: f32) {
        match self {
            Self::Float(param) => param.set(param.min() + fraction * (param.max() - param.min())),
            Self::Bool(param) => param.set(fraction >= 0.5),
            Self::Character(param) => param.set(if fraction >= 0.5 {
                Character::Asymmetric
            } else {
                Character::Symmetric
            }),
            Self::Kind(param) => {
                let kinds = BiquadFilterKind::ALL;
                let index = ((fraction * kinds.len() as f32) as usize).min(kinds.len() - 1);
                param.set(kinds[index]);
            }
        }
    }
}

/// A processor together with all its knobs.
pub struct Module {
    pub name: &'static str,
    pub processor: Box<dyn Processor>,
    pub knobs: Knobs,
}

/// All the controls of one processor.
pub struct Knobs(pub Vec<Knob>);

impl Knobs {
    pub fn set_all(&self, fraction: f32) {
        self.0.iter().for_each(|knob| knob.set_fraction(fraction));
    }

    pub fn randomize(&self, rng: &mut Rng) {
        self.0.iter().for_each(|knob| knob.set_fraction(rng.unit()));
    }

    /// Every knob independently at one of its two limits.
    pub fn randomize_extremes(&self, rng: &mut Rng) {
        self.0
            .iter()
            .for_each(|knob| knob.set_fraction(if rng.next_u64() & 1 == 0 { 0.0 } else { 1.0 }));
    }
}

fn floats(params: &[&FloatParam]) -> Vec<Knob> {
    params
        .iter()
        .map(|param| Knob::Float((*param).clone()))
        .collect()
}

/// Fresh instances of every `Processor` of the crate, not yet prepared.
pub fn all_modules() -> Vec<Module> {
    let gate = NoiseGate::new();
    let gate_params = gate.params();
    let eq = ParametricEq::new();
    let mut eq_knobs = Vec::new();
    for band in 0..EQ_BAND_COUNT {
        let params = eq.band_params(band).expect("band exists");
        eq_knobs.push(Knob::Bool(params.enabled.clone()));
        eq_knobs.push(Knob::Kind(params.kind.clone()));
        eq_knobs.extend(floats(&[&params.frequency_hz, &params.gain_db, &params.q]));
    }
    let compressor = Compressor::new();
    let compressor_params = compressor.params();
    let deesser = DeEsser::new();
    let deesser_params = deesser.params();
    let saturator = Saturator::new();
    let saturator_params = saturator.params();
    let limiter = Limiter::new();
    let limiter_params = limiter.params();
    let denoiser = Denoiser::new();
    let denoiser_params = denoiser.params();
    let gain = GainProcessor::new(0.0);
    let gain_param = gain.gain_param();

    let mut gate_knobs = floats(&[
        &gate_params.threshold_db,
        &gate_params.hysteresis_db,
        &gate_params.ratio,
        &gate_params.range_db,
        &gate_params.attack_ms,
        &gate_params.hold_ms,
        &gate_params.release_ms,
    ]);
    gate_knobs.push(Knob::Bool(gate_params.learn.clone()));
    let mut compressor_knobs = floats(&[
        &compressor_params.threshold_db,
        &compressor_params.ratio,
        &compressor_params.knee_db,
        &compressor_params.attack_ms,
        &compressor_params.release_ms,
        &compressor_params.makeup_db,
        &compressor_params.mix,
    ]);
    compressor_knobs.push(Knob::Bool(compressor_params.auto_makeup.clone()));
    let mut deesser_knobs = floats(&[
        &deesser_params.frequency_hz,
        &deesser_params.threshold_db,
        &deesser_params.ratio,
        &deesser_params.range_db,
        &deesser_params.attack_ms,
        &deesser_params.release_ms,
    ]);
    deesser_knobs.push(Knob::Bool(deesser_params.listen.clone()));
    let mut saturator_knobs = floats(&[
        &saturator_params.drive_db,
        &saturator_params.mix,
        &saturator_params.output_db,
    ]);
    saturator_knobs.push(Knob::Character(saturator_params.character.clone()));

    vec![
        Module {
            name: "gate",
            processor: Box::new(gate),
            knobs: Knobs(gate_knobs),
        },
        Module {
            name: "denoiser",
            processor: Box::new(denoiser),
            knobs: Knobs(floats(&[
                &denoiser_params.mix,
                &denoiser_params.attenuation_limit_db,
            ])),
        },
        Module {
            name: "eq",
            processor: Box::new(eq),
            knobs: Knobs(eq_knobs),
        },
        Module {
            name: "deesser",
            processor: Box::new(deesser),
            knobs: Knobs(deesser_knobs),
        },
        Module {
            name: "compressor",
            processor: Box::new(compressor),
            knobs: Knobs(compressor_knobs),
        },
        Module {
            name: "saturator",
            processor: Box::new(saturator),
            knobs: Knobs(saturator_knobs),
        },
        Module {
            name: "limiter",
            processor: Box::new(limiter),
            knobs: Knobs(floats(&[
                &limiter_params.ceiling_db,
                &limiter_params.release_ms,
            ])),
        },
        Module {
            name: "gain",
            processor: Box::new(gain),
            knobs: Knobs(floats(&[&gain_param])),
        },
    ]
}

/// Prepares `processor` and returns a matching buffer.
pub fn prepare(processor: &mut dyn Processor, channels: usize) -> AudioBuffer {
    processor.prepare(&spec(channels));
    AudioBuffer::for_spec(&spec(channels))
}

/// Runs `signal` (identical on every channel) through `processor` in blocks whose sizes
/// cycle through `block_sizes`; `between_blocks` runs before each block. Returns channel 0.
pub fn run(
    processor: &mut dyn Processor,
    buffer: &mut AudioBuffer,
    signal: &[f32],
    block_sizes: &[usize],
    mut between_blocks: impl FnMut(usize),
) -> Vec<f32> {
    let mut output = Vec::with_capacity(signal.len());
    let (mut position, mut block_index) = (0, 0);
    while position < signal.len() {
        let size = block_sizes[block_index % block_sizes.len()]
            .min(signal.len() - position)
            .min(buffer.capacity());
        between_blocks(block_index);
        buffer.set_frames(size);
        for channel in 0..buffer.channel_count() {
            buffer
                .channel_mut(channel)
                .copy_from_slice(&signal[position..position + size]);
        }
        processor.process(buffer);
        output.extend_from_slice(buffer.channel(0));
        position += size;
        block_index += 1;
    }
    output
}

pub fn sine(frequency_hz: f32, amplitude: f32, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|n| {
            let phase = f64::from(frequency_hz) * n as f64 / f64::from(SAMPLE_RATE_HZ);
            amplitude * (std::f64::consts::TAU * phase).sin() as f32
        })
        .collect()
}

pub fn white_noise(amplitude: f32, frames: usize, seed: u64) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    (0..frames).map(|_| amplitude * rng.bipolar()).collect()
}

/// Speech-like test signal: modulated harmonics plus a little noise.
pub fn voice_like(frames: usize) -> Vec<f32> {
    let mut rng = Rng::new(7);
    (0..frames)
        .map(|n| {
            let t = n as f32 / SAMPLE_RATE_HZ;
            let envelope = 0.5 + 0.5 * (std::f32::consts::TAU * 3.0 * t).sin();
            let voiced: f32 = (1..=12)
                .map(|h| (std::f32::consts::TAU * 140.0 * h as f32 * t).sin() / h as f32)
                .sum();
            0.25 * envelope * voiced + 0.01 * rng.bipolar()
        })
        .collect()
}
