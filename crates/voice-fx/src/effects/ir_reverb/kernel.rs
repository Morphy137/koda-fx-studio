//! Impulse response preparation: normalisation, length cap and the frequency-domain partitions
//! the convolution engine multiplies with. Built off the audio thread, then handed over whole.

use std::f32::consts::PI;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// Longest impulse response that is used, in seconds. Longer files are truncated.
pub const MAX_IR_SECONDS: f32 = 6.0;
/// Frames of the longest impulse response at the 48 kHz reference rate.
pub const MAX_IR_FRAMES: usize = 288_000;
/// Taps convolved directly in the time domain, so the effect adds no latency.
pub const HEAD_TAPS: usize = 128;
/// Raised-cosine fade applied to the end of a truncated impulse response, in frames.
const TRUNCATION_FADE_FRAMES: usize = 480;
const SILENCE_ENERGY: f64 = 1.0e-20;

/// One stage of the non-uniform partitioning: a segment of the impulse response convolved with
/// FFT blocks of its own size.
///
/// A segment that starts `(lag + 1)` blocks into the response can be computed from input that is
/// already complete, so no stage adds latency.
#[derive(Debug, Clone, Copy)]
pub(super) struct LayerSpec {
    /// New input frames per FFT block (the FFT itself is twice as long).
    pub block: usize,
    /// First impulse-response frame handled by this stage (a multiple of `block`).
    pub start: usize,
    /// Most partitions the stage can hold.
    pub max_parts: usize,
    /// Extra blocks of input history skipped (`start / block - 1`).
    pub lag: usize,
    /// Frames the stage's block counter starts at, so FFT peaks do not coincide.
    pub phase: usize,
}

pub(super) const LAYER_COUNT: usize = 3;

pub(super) const LAYERS: [LayerSpec; LAYER_COUNT] = [
    LayerSpec {
        block: 128,
        start: 128,
        max_parts: 7,
        lag: 0,
        phase: 0,
    },
    LayerSpec {
        block: 1_024,
        start: 1_024,
        max_parts: 7,
        lag: 0,
        phase: 512,
    },
    LayerSpec {
        block: 4_096,
        start: 8_192,
        max_parts: (MAX_IR_FRAMES - 8_192).div_ceil(4_096),
        lag: 1,
        phase: 2_048,
    },
];

impl LayerSpec {
    pub(super) fn bins(&self) -> usize {
        self.block + 1
    }

    pub(super) fn fdl_entries(&self) -> usize {
        self.max_parts + self.lag
    }
}

/// Why an impulse response could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrError {
    /// The response has no samples.
    Empty,
    /// Every sample is (almost) zero, so there is nothing to convolve with.
    Silent,
    /// The sample rate is not a positive finite number.
    InvalidSampleRate,
}

impl std::fmt::Display for IrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "the impulse response is empty",
            Self::Silent => "the impulse response is silent",
            Self::InvalidSampleRate => "invalid sample rate",
        })
    }
}

impl std::error::Error for IrError {}

/// FFT plans shared by the kernel builder and the engine, one pair per stage.
pub(super) struct LayerPlan {
    pub forward: Arc<dyn RealToComplex<f32>>,
    pub inverse: Arc<dyn ComplexToReal<f32>>,
}

pub(super) fn make_plans() -> [LayerPlan; LAYER_COUNT] {
    let mut planner = RealFftPlanner::<f32>::new();
    std::array::from_fn(|i| {
        let size = LAYERS[i].block * 2;
        LayerPlan {
            forward: planner.plan_fft_forward(size),
            inverse: planner.plan_fft_inverse(size),
        }
    })
}

/// A prepared impulse response: normalised, length-capped and partitioned. Immutable once built,
/// so it can be handed to the audio thread and swapped without touching the old one.
pub struct IrKernel {
    sample_rate: f32,
    frames: usize,
    /// First [`HEAD_TAPS`] taps in reverse order, for the direct dot product.
    pub(super) head_reversed: Vec<f32>,
    /// Per stage: `parts` spectra of `bins` complex values, already scaled by `1 / fft_size`.
    pub(super) spectra: [Vec<Complex<f32>>; LAYER_COUNT],
    pub(super) parts: [usize; LAYER_COUNT],
}

impl std::fmt::Debug for IrKernel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IrKernel")
            .field("sample_rate", &self.sample_rate)
            .field("frames", &self.frames)
            .field("parts", &self.parts)
            .finish()
    }
}

impl IrKernel {
    /// Builds a kernel from mono `samples` recorded at `sample_rate`. Allocates: call it off the
    /// audio thread.
    ///
    /// The response is truncated to [`MAX_IR_SECONDS`] (with a short fade when it is cut) and
    /// scaled to unit energy, so a unit impulse is the identity and a diffuse tail is about as
    /// loud as the dry signal.
    pub fn build(samples: &[f32], sample_rate: f32) -> Result<Self, IrError> {
        if !(sample_rate.is_finite() && sample_rate > 0.0) {
            return Err(IrError::InvalidSampleRate);
        }
        if samples.is_empty() {
            return Err(IrError::Empty);
        }
        let cap = ((MAX_IR_SECONDS * sample_rate) as usize).clamp(1, MAX_IR_FRAMES);
        let frames = samples.len().min(cap);
        let mut response: Vec<f32> = samples[..frames]
            .iter()
            .map(|&s| if s.is_finite() { s } else { 0.0 })
            .collect();
        if samples.len() > cap {
            let fade = TRUNCATION_FADE_FRAMES.min(frames);
            for (i, sample) in response[frames - fade..].iter_mut().enumerate() {
                let t = (i + 1) as f32 / fade as f32;
                *sample *= 0.5 * (1.0 + (PI * t).cos());
            }
        }
        let energy: f64 = response.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        if energy < SILENCE_ENERGY {
            return Err(IrError::Silent);
        }
        let scale = (1.0 / energy.sqrt()) as f32;
        for sample in &mut response {
            *sample *= scale;
        }

        let mut head_reversed = vec![0.0; HEAD_TAPS];
        for (i, &tap) in response.iter().take(HEAD_TAPS).enumerate() {
            head_reversed[HEAD_TAPS - 1 - i] = tap;
        }

        let plans = make_plans();
        let mut parts = [0; LAYER_COUNT];
        let spectra = std::array::from_fn(|l| {
            let spec = LAYERS[l];
            let available = frames.saturating_sub(spec.start);
            parts[l] = available.div_ceil(spec.block).min(spec.max_parts);
            let fft_size = spec.block * 2;
            let norm = 1.0 / fft_size as f32;
            let mut out = vec![Complex::new(0.0, 0.0); parts[l] * spec.bins()];
            let mut time = vec![0.0_f32; fft_size];
            for (m, chunk) in out.chunks_exact_mut(spec.bins()).enumerate() {
                let from = spec.start + m * spec.block;
                let to = (from + spec.block).min(frames);
                time.fill(0.0);
                time[..to - from].copy_from_slice(&response[from..to]);
                // The buffer sizes match the plan, so this cannot fail.
                let _ = plans[l].forward.process(&mut time, chunk);
                for bin in chunk.iter_mut() {
                    *bin *= norm;
                }
            }
            out
        });

        Ok(Self {
            sample_rate,
            frames,
            head_reversed,
            spectra,
            parts,
        })
    }

    /// Sample rate the response was built for.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Frames used after truncation.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Duration used after truncation, in seconds.
    pub fn duration_s(&self) -> f32 {
        self.frames as f32 / self.sample_rate
    }
}

/// Trims digital silence and inaudible noise off both ends of a decoded response.
///
/// The start is cut where the signal first reaches `-60 dB` below the peak (keeping a few frames
/// of lead-in); the tail is cut where it last exceeds `-70 dB`. Returns `samples` unchanged when
/// it holds no signal.
pub fn trim_silence(samples: &[f32]) -> &[f32] {
    const LEAD_IN_FRAMES: usize = 16;
    const START_THRESHOLD: f32 = 1.0e-3;
    const END_THRESHOLD: f32 = 3.2e-4;
    let peak = samples
        .iter()
        .filter(|s| s.is_finite())
        .fold(0.0_f32, |m, s| m.max(s.abs()));
    if peak <= 0.0 {
        return samples;
    }
    let first = samples
        .iter()
        .position(|s| s.is_finite() && s.abs() >= peak * START_THRESHOLD)
        .unwrap_or(0);
    let last = samples
        .iter()
        .rposition(|s| s.is_finite() && s.abs() >= peak * END_THRESHOLD)
        .unwrap_or(samples.len() - 1);
    &samples[first.saturating_sub(LEAD_IN_FRAMES)..=last.max(first)]
}
