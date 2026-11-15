//! Offline conversion of stereo frames to the engine rate.
//!
//! Upsampling uses 4-point Catmull-Rom interpolation (like the engine drift resampler).
//! Downsampling first low-passes with a Hann-windowed sinc so nothing above the new Nyquist
//! frequency aliases. Both run on a worker thread, never in a callback.

use crate::SAMPLE_RATE;

type Frame = [f32; 2];

/// Passband edge of the anti-aliasing filter, as a fraction of the output rate.
const LOWPASS_CUTOFF: f64 = 0.45;
/// Half width of the sinc kernel, in output-rate samples.
const KERNEL_HALF_WIDTH_OUTPUT_SAMPLES: f64 = 24.0;
/// Kernel table entries per source sample (the kernel is read with linear interpolation).
const KERNEL_TABLE_RESOLUTION: usize = 256;

/// Resamples `input` from `rate` to [`SAMPLE_RATE`].
pub fn to_engine_rate(input: Vec<Frame>, rate: u32) -> Vec<Frame> {
    if rate == SAMPLE_RATE || input.is_empty() || rate == 0 {
        return input;
    }
    let output_frames = (input.len() as u64 * u64::from(SAMPLE_RATE) / u64::from(rate)) as usize;
    if rate > SAMPLE_RATE {
        downsample(&input, rate, output_frames)
    } else {
        upsample(&input, rate, output_frames)
    }
}

fn upsample(input: &[Frame], rate: u32, output_frames: usize) -> Vec<Frame> {
    let last = input.len() as i64 - 1;
    let at = |index: i64| input[index.clamp(0, last) as usize];
    (0..output_frames)
        .map(|n| {
            let position = n as u64 * u64::from(rate);
            let index = (position / u64::from(SAMPLE_RATE)) as i64;
            let fraction = (position % u64::from(SAMPLE_RATE)) as f32 / SAMPLE_RATE as f32;
            let window = [at(index - 1), at(index), at(index + 1), at(index + 2)];
            std::array::from_fn(|channel| catmull_rom(window.map(|frame| frame[channel]), fraction))
        })
        .collect()
}

fn catmull_rom([before, current, next, after]: [f32; 4], fraction: f32) -> f32 {
    let slope = 0.5 * (next - before);
    let curvature = before - 2.5 * current + 2.0 * next - 0.5 * after;
    let cubic = 0.5 * (after - before) + 1.5 * (current - next);
    ((cubic * fraction + curvature) * fraction + slope) * fraction + current
}

/// Half of a symmetric, Hann-windowed sinc low-pass sampled on a fine grid.
struct Kernel {
    half_width: f64,
    table: Vec<f32>,
}

impl Kernel {
    fn new(ratio: f64) -> Self {
        let half_width = KERNEL_HALF_WIDTH_OUTPUT_SAMPLES * ratio;
        let cutoff = LOWPASS_CUTOFF / ratio;
        let entries = (half_width * KERNEL_TABLE_RESOLUTION as f64).ceil() as usize + 2;
        let table = (0..entries)
            .map(|entry| {
                let distance = entry as f64 / KERNEL_TABLE_RESOLUTION as f64;
                if distance >= half_width {
                    return 0.0;
                }
                let x = 2.0 * cutoff * distance;
                let sinc = if x < 1e-12 {
                    1.0
                } else {
                    (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
                };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * distance / half_width).cos();
                (2.0 * cutoff * sinc * window) as f32
            })
            .collect();
        Self { half_width, table }
    }

    fn weight(&self, distance: f64) -> f32 {
        let scaled = distance.abs() * KERNEL_TABLE_RESOLUTION as f64;
        let index = scaled as usize;
        let fraction = (scaled - index as f64) as f32;
        let a = self.table.get(index).copied().unwrap_or(0.0);
        let b = self.table.get(index + 1).copied().unwrap_or(0.0);
        a + (b - a) * fraction
    }
}

fn downsample(input: &[Frame], rate: u32, output_frames: usize) -> Vec<Frame> {
    let ratio = f64::from(rate) / f64::from(SAMPLE_RATE);
    let kernel = Kernel::new(ratio);
    let last = input.len() as i64 - 1;
    (0..output_frames)
        .map(|n| {
            let center = n as f64 * ratio;
            let first = (center - kernel.half_width).ceil() as i64;
            let end = (center + kernel.half_width).floor() as i64;
            let mut sum = [0.0f64; 2];
            let mut norm = 0.0f64;
            for source in first..=end {
                let weight = f64::from(kernel.weight(center - source as f64));
                let frame = input[source.clamp(0, last) as usize];
                sum[0] += f64::from(frame[0]) * weight;
                sum[1] += f64::from(frame[1]) * weight;
                norm += weight;
            }
            if norm.abs() < 1e-12 {
                return [0.0; 2];
            }
            [(sum[0] / norm) as f32, (sum[1] / norm) as f32]
        })
        .collect()
}
