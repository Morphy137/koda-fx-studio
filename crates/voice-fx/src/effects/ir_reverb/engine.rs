//! The convolution engine: a direct-form head plus three partitioned-FFT stages
//! (overlap-save with a frequency-domain delay line), all state pre-allocated.

use realfft::num_complex::Complex;

use super::kernel::{HEAD_TAPS, IrKernel, LAYER_COUNT, LAYERS, LayerPlan, LayerSpec};

const ZERO: Complex<f32> = Complex::new(0.0, 0.0);
const DENORMAL_FLOOR: f32 = 1.0e-20;

/// Scratch buffers one stage shares between channels and engines (they run one at a time).
pub(super) struct LayerWork {
    time: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    accumulator: Vec<Complex<f32>>,
    scratch_forward: Vec<Complex<f32>>,
    scratch_inverse: Vec<Complex<f32>>,
}

impl LayerWork {
    fn new(spec: &LayerSpec, plan: &LayerPlan) -> Self {
        Self {
            time: vec![0.0; spec.block * 2],
            spectrum: vec![ZERO; spec.bins()],
            accumulator: vec![ZERO; spec.bins()],
            scratch_forward: plan.forward.make_scratch_vec(),
            scratch_inverse: plan.inverse.make_scratch_vec(),
        }
    }
}

pub(super) fn make_work(plans: &[LayerPlan; LAYER_COUNT]) -> [LayerWork; LAYER_COUNT] {
    std::array::from_fn(|l| LayerWork::new(&LAYERS[l], &plans[l]))
}

/// One stage's state for one channel.
struct LayerState {
    /// `[previous block | block being collected]`.
    window: Vec<f32>,
    pos: usize,
    /// Ring of past input spectra, newest at `head`.
    history: Vec<Complex<f32>>,
    head: usize,
    /// Convolution output of the block that just completed, consumed during the next one.
    output: Vec<f32>,
}

impl LayerState {
    fn new(spec: &LayerSpec) -> Self {
        Self {
            window: vec![0.0; spec.block * 2],
            pos: spec.phase % spec.block,
            history: vec![ZERO; spec.fdl_entries() * spec.bins()],
            head: 0,
            output: vec![0.0; spec.block],
        }
    }

    fn reset(&mut self, spec: &LayerSpec) {
        self.window.fill(0.0);
        self.pos = spec.phase % spec.block;
        self.history.fill(ZERO);
        self.head = 0;
        self.output.fill(0.0);
    }
}

/// One channel's convolution state.
struct ChannelState {
    /// Input history of the direct head, written twice so a window is always contiguous.
    head_history: Vec<f32>,
    head_pos: usize,
    layers: [LayerState; LAYER_COUNT],
}

impl ChannelState {
    fn new() -> Self {
        Self {
            head_history: vec![0.0; HEAD_TAPS * 2],
            head_pos: 0,
            layers: std::array::from_fn(|l| LayerState::new(&LAYERS[l])),
        }
    }

    fn reset(&mut self) {
        self.head_history.fill(0.0);
        self.head_pos = 0;
        for (l, layer) in self.layers.iter_mut().enumerate() {
            layer.reset(&LAYERS[l]);
        }
    }
}

/// A kernel plus the per-channel state that convolves with it.
pub(super) struct Engine {
    pub(super) kernel: Option<Box<IrKernel>>,
    channels: Vec<ChannelState>,
}

impl Engine {
    pub(super) fn new(channels: usize) -> Self {
        Self {
            kernel: None,
            channels: (0..channels).map(|_| ChannelState::new()).collect(),
        }
    }

    pub(super) fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.reset();
        }
    }

    /// Replaces the kernel, clearing the history, and returns the previous one.
    pub(super) fn install(&mut self, kernel: Option<Box<IrKernel>>) -> Option<Box<IrKernel>> {
        self.reset();
        std::mem::replace(&mut self.kernel, kernel)
    }

    /// Convolves `input` with the kernel into `output` (overwritten). Silence without a kernel.
    pub(super) fn process_channel(
        &mut self,
        channel: usize,
        work: &mut [LayerWork; LAYER_COUNT],
        plans: &[LayerPlan; LAYER_COUNT],
        input: &[f32],
        output: &mut [f32],
    ) {
        let Some(kernel) = self.kernel.as_deref() else {
            output.fill(0.0);
            return;
        };
        let state = &mut self.channels[channel];
        for (&x, out) in input.iter().zip(output.iter_mut()) {
            let mut y = state.head_step(x, &kernel.head_reversed);
            for l in 0..LAYER_COUNT {
                if kernel.parts[l] == 0 {
                    continue;
                }
                let spec = &LAYERS[l];
                let layer = &mut state.layers[l];
                y += layer.output[layer.pos];
                layer.window[spec.block + layer.pos] = x;
                layer.pos += 1;
                if layer.pos == spec.block {
                    layer.pos = 0;
                    run_block(
                        spec,
                        layer,
                        &mut work[l],
                        &plans[l],
                        &kernel.spectra[l],
                        kernel.parts[l],
                    );
                }
            }
            *out = if y.abs() < DENORMAL_FLOOR { 0.0 } else { y };
        }
    }
}

impl ChannelState {
    #[inline]
    fn head_step(&mut self, x: f32, taps_reversed: &[f32]) -> f32 {
        let pos = self.head_pos;
        self.head_history[pos] = x;
        self.head_history[pos + HEAD_TAPS] = x;
        let window = &self.head_history[pos + 1..pos + 1 + HEAD_TAPS];
        self.head_pos = if pos + 1 == HEAD_TAPS { 0 } else { pos + 1 };
        dot(taps_reversed, window)
    }
}

/// Dot product with eight independent accumulators, so the compiler can vectorise it.
#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0_f32; 8];
    for (ca, cb) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for i in 0..8 {
            lanes[i] += ca[i] * cb[i];
        }
    }
    lanes.iter().sum()
}

/// Runs one completed block of a stage: transforms the newest window, accumulates every
/// partition against its matching past spectrum and keeps the valid half of the inverse.
fn run_block(
    spec: &LayerSpec,
    state: &mut LayerState,
    work: &mut LayerWork,
    plan: &LayerPlan,
    spectra: &[Complex<f32>],
    parts: usize,
) {
    let bins = spec.bins();
    let entries = spec.fdl_entries();

    work.time.copy_from_slice(&state.window);
    // The sizes match the plans, so neither transform can fail.
    let _ = plan.forward.process_with_scratch(
        &mut work.time,
        &mut work.spectrum,
        &mut work.scratch_forward,
    );
    state.head = if state.head == 0 {
        entries - 1
    } else {
        state.head - 1
    };
    state.history[state.head * bins..(state.head + 1) * bins].copy_from_slice(&work.spectrum);
    state.window.copy_within(spec.block.., 0);

    work.accumulator.fill(ZERO);
    for (m, partition) in spectra.chunks_exact(bins).take(parts).enumerate() {
        let entry = (state.head + spec.lag + m) % entries;
        multiply_accumulate(
            &mut work.accumulator,
            &state.history[entry * bins..(entry + 1) * bins],
            partition,
        );
    }
    // DC and Nyquist stay real because every operand is real-valued there.
    let _ = plan.inverse.process_with_scratch(
        &mut work.accumulator,
        &mut work.time,
        &mut work.scratch_inverse,
    );
    state.output.copy_from_slice(&work.time[spec.block..]);
}

#[inline]
fn multiply_accumulate(acc: &mut [Complex<f32>], a: &[Complex<f32>], b: &[Complex<f32>]) {
    for ((out, x), y) in acc.iter_mut().zip(a).zip(b) {
        out.re += x.re * y.re - x.im * y.im;
        out.im += x.re * y.im + x.im * y.re;
    }
}
