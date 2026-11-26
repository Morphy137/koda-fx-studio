//! Streaming conversion of stereo frames to the engine rate.
//!
//! A polyphase windowed-sinc resampler (Kaiser window). One filter does both jobs: when
//! upsampling it removes the images above the source Nyquist frequency, and when downsampling
//! it removes everything that would alias below the new one. It consumes the source in chunks,
//! so a decoder never has to keep a full copy at the source rate. It allocates and runs on a
//! worker thread, never in a callback.

use crate::SAMPLE_RATE;

type Frame = [f32; 2];

/// Cutoff (the -6 dB point) as a fraction of the lower of the two sample rates. With the
/// window below, the response is flat up to about 0.42 of that rate and fully rejects 0.5.
const CUTOFF: f64 = 0.46;
/// Half width of the kernel, in samples of the lower of the two rates.
const HALF_WIDTH_SAMPLES: f64 = 32.0;
/// Shape of the Kaiser window (about 80 dB of stopband attenuation).
const KAISER_BETA: f64 = 8.0;
/// Rate pairs with up to this many distinct phases get one exact filter per phase; the others
/// interpolate between this many.
const MAX_PHASES: u64 = 1_024;
/// Frames summed side by side so the convolution can be vectorised.
const FRAME_LANES: usize = 4;
/// Consumed input is dropped once at least this many frames have piled up.
const COMPACT_FRAMES: usize = 16 * 1_024;

/// One FIR filter per sub-sample position of an output frame between two input frames.
struct PhaseTable {
    /// Taps of every filter.
    taps: usize,
    /// Intervals between the first and the last filter; there are `phases + 1` rows.
    phases: usize,
    /// `phases + 1` rows of `taps` coefficients.
    coefficients: Vec<f32>,
}

impl PhaseTable {
    fn new(source_rate: u32, phases: usize) -> Self {
        let ratio = (f64::from(source_rate) / f64::from(SAMPLE_RATE)).max(1.0);
        // In cycles per source sample.
        let cutoff = CUTOFF / ratio;
        let half = (HALF_WIDTH_SAMPLES * ratio).ceil() as usize;
        let taps = 2 * half;
        let window_scale = bessel_i0(KAISER_BETA);
        let mut coefficients = Vec::with_capacity((phases + 1) * taps);
        let mut row = vec![0.0_f64; taps];
        for phase in 0..=phases {
            let fraction = phase as f64 / phases as f64;
            for (tap, value) in row.iter_mut().enumerate() {
                // Distance from the output position to the input frame under this tap.
                let distance = tap as f64 - (half - 1) as f64 - fraction;
                let position = distance / half as f64;
                let window = bessel_i0(KAISER_BETA * (1.0 - position * position).max(0.0).sqrt())
                    / window_scale;
                *value = sinc(2.0 * cutoff * distance) * window;
            }
            // Unity gain at 0 Hz for every phase.
            let sum: f64 = row.iter().sum();
            coefficients.extend(row.iter().map(|value| (value / sum) as f32));
        }
        Self {
            taps,
            phases,
            coefficients,
        }
    }

    fn row(&self, phase: usize) -> &[f32] {
        &self.coefficients[phase * self.taps..(phase + 1) * self.taps]
    }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        return 1.0;
    }
    (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
}

/// Modified Bessel function of the first kind and order zero (power series).
fn bessel_i0(x: f64) -> f64 {
    let quarter = x * x / 4.0;
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..64 {
        term *= quarter / f64::from(k * k);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

fn convolve(taps: &[f32], frames: &[Frame]) -> Frame {
    let (tap_chunks, tap_tail) = taps.as_chunks::<FRAME_LANES>();
    let (frame_chunks, frame_tail) = frames.as_chunks::<FRAME_LANES>();
    let mut lanes = [[0.0_f32; 2]; FRAME_LANES];
    for (weights, chunk) in tap_chunks.iter().zip(frame_chunks) {
        for ((lane, weight), frame) in lanes.iter_mut().zip(weights).zip(chunk) {
            lane[0] += weight * frame[0];
            lane[1] += weight * frame[1];
        }
    }
    let mut sum = [0.0_f32; 2];
    for lane in lanes {
        sum[0] += lane[0];
        sum[1] += lane[1];
    }
    for (weight, frame) in tap_tail.iter().zip(frame_tail) {
        sum[0] += weight * frame[0];
        sum[1] += weight * frame[1];
    }
    sum
}

/// Converts a stream of frames at one rate into frames at [`SAMPLE_RATE`].
///
/// `n` input frames always produce `n * SAMPLE_RATE / rate` (rounded down) output frames; the
/// signal is held at its first and last frame beyond both ends.
pub struct Resampler {
    /// `None` when the source already runs at the engine rate.
    filter: Option<PhaseTable>,
    /// Output positions advance by `step / scale` input frames (the reduced rate ratio).
    step: u64,
    scale: u64,
    /// Input still needed, starting `half - 1` frames before the next output position.
    pending: Vec<Frame>,
    /// Absolute source index of `pending[0]` (negative while it holds the repeated start).
    pending_start: i64,
    received: u64,
    produced: u64,
}

impl Resampler {
    /// `rate` must not be zero.
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(1);
        let divisor = greatest_common_divisor(rate, SAMPLE_RATE);
        let step = u64::from(rate / divisor);
        let scale = u64::from(SAMPLE_RATE / divisor);
        let filter =
            (rate != SAMPLE_RATE).then(|| PhaseTable::new(rate, scale.min(MAX_PHASES) as usize));
        Self {
            filter,
            step,
            scale,
            pending: Vec::new(),
            pending_start: 0,
            received: 0,
            produced: 0,
        }
    }

    /// Output frames that `input_frames` source frames turn into.
    pub fn output_frames(&self, input_frames: u64) -> u64 {
        input_frames.saturating_mul(self.scale) / self.step
    }

    /// Feeds source frames and appends every output frame that they complete.
    pub fn push(&mut self, input: &[Frame], output: &mut Vec<Frame>) {
        if self.filter.is_none() {
            output.extend_from_slice(input);
            return;
        }
        let Some(&first) = input.first() else {
            return;
        };
        if self.received == 0 {
            let lead = self.half() - 1;
            self.pending.resize(lead, first);
            self.pending_start = -(lead as i64);
        }
        self.received += input.len() as u64;
        self.pending.extend_from_slice(input);
        self.drain(u64::MAX, output);
        self.compact();
    }

    /// Appends the last output frames, those that needed input past the end.
    pub fn finish(mut self, output: &mut Vec<Frame>) {
        if self.filter.is_none() {
            return;
        }
        let Some(&last) = self.pending.last() else {
            return;
        };
        let total = self.output_frames(self.received);
        let padded = self.pending.len() + self.half() + 1;
        self.pending.resize(padded, last);
        self.drain(total, output);
    }

    fn half(&self) -> usize {
        self.filter.as_ref().map_or(1, |table| table.taps / 2)
    }

    /// Produces output while its whole filter span is buffered, up to frame `limit`.
    fn drain(&mut self, limit: u64, output: &mut Vec<Frame>) {
        let Some(table) = &self.filter else {
            return;
        };
        let half = table.taps / 2;
        while self.produced < limit {
            let position = self.produced * self.step;
            let centre = (position / self.scale) as i64;
            let first = (centre - (half as i64 - 1) - self.pending_start) as usize;
            let Some(frames) = self.pending.get(first..first + table.taps) else {
                return;
            };
            let remainder = position % self.scale;
            let phase = remainder * table.phases as u64;
            let index = (phase / self.scale) as usize;
            let blend = (phase % self.scale) as f32 / self.scale as f32;
            let mut frame = convolve(table.row(index), frames);
            if blend > 0.0 {
                let next = convolve(table.row(index + 1), frames);
                frame = std::array::from_fn(|ch| frame[ch] + (next[ch] - frame[ch]) * blend);
            }
            output.push(frame);
            self.produced += 1;
        }
    }

    fn compact(&mut self) {
        let centre = (self.produced * self.step / self.scale) as i64;
        let needed = centre - (self.half() as i64 - 1) - self.pending_start;
        let consumed = usize::try_from(needed).unwrap_or(0).min(self.pending.len());
        if consumed >= COMPACT_FRAMES {
            self.pending.drain(..consumed);
            self.pending_start += consumed as i64;
        }
    }
}

fn greatest_common_divisor(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        greatest_common_divisor(b, a % b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resample(rate: u32, input: &[Frame], chunk: usize) -> Vec<Frame> {
        let mut resampler = Resampler::new(rate);
        let mut output = Vec::new();
        for part in input.chunks(chunk) {
            resampler.push(part, &mut output);
        }
        resampler.finish(&mut output);
        output
    }

    fn tone(rate: u32, hz: f64, frames: usize) -> Vec<Frame> {
        (0..frames)
            .map(|n| {
                let value = (std::f64::consts::TAU * hz * n as f64 / f64::from(rate)).sin() as f32;
                [value, -value]
            })
            .collect()
    }

    /// Amplitude of the `hz` component, away from the edges.
    fn amplitude(frames: &[Frame], hz: f64) -> f64 {
        let body = &frames[1_000..frames.len() - 1_000];
        let (mut re, mut im, mut weight) = (0.0, 0.0, 0.0);
        for (n, frame) in body.iter().enumerate() {
            let window = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / body.len() as f64).cos();
            let angle = std::f64::consts::TAU * hz * n as f64 / f64::from(SAMPLE_RATE);
            re += f64::from(frame[0]) * window * angle.cos();
            im += f64::from(frame[0]) * window * angle.sin();
            weight += window;
        }
        2.0 * re.hypot(im) / weight
    }

    #[test]
    fn the_engine_rate_is_passed_through() {
        let input = tone(SAMPLE_RATE, 440.0, 1_000);
        assert_eq!(resample(SAMPLE_RATE, &input, 77), input);
    }

    #[test]
    fn output_length_follows_the_rate_ratio() {
        for rate in [
            8_000, 11_025, 22_050, 44_100, 48_001, 88_200, 96_000, 192_000,
        ] {
            let input = vec![[0.25, 0.25]; 10_007];
            let output = resample(rate, &input, 1_152);
            let expected = 10_007 * u64::from(SAMPLE_RATE) / u64::from(rate);
            assert_eq!(output.len() as u64, expected, "rate {rate}");
            // A constant signal stays constant, edges included.
            assert!(
                output.iter().all(|f| (f[0] - 0.25).abs() < 1.0e-5),
                "rate {rate}"
            );
        }
    }

    #[test]
    fn chunk_size_does_not_change_the_output() {
        for rate in [44_100, 48_001, 192_000] {
            let input = tone(rate, 997.0, 50_000);
            let whole = resample(rate, &input, input.len());
            for chunk in [1, 441, 4_096, 20_000] {
                assert_eq!(resample(rate, &input, chunk), whole, "{rate}/{chunk}");
            }
        }
    }

    #[test]
    fn upsampling_keeps_the_passband_and_removes_images() {
        // 18 kHz at 44.1 kHz has its first image at 26.1 kHz, folded to 21.9 kHz.
        let output = resample(44_100, &tone(44_100, 18_000.0, 44_100), 4_096);
        let kept = amplitude(&output, 18_000.0);
        assert!((kept - 1.0).abs() < 0.01, "passband {kept}");
        let image = amplitude(&output, 21_900.0);
        assert!(image < 3.0e-3, "image {image}");

        // 3 kHz at 8 kHz has its first image at 5 kHz.
        let output = resample(8_000, &tone(8_000, 3_000.0, 16_000), 512);
        assert!((amplitude(&output, 3_000.0) - 1.0).abs() < 0.01);
        assert!(amplitude(&output, 5_000.0) < 3.0e-3);
    }

    #[test]
    fn downsampling_keeps_the_passband_and_rejects_aliases() {
        let output = resample(96_000, &tone(96_000, 18_000.0, 96_000), 4_096);
        assert!((amplitude(&output, 18_000.0) - 1.0).abs() < 0.01);
        // 30 kHz would fold to 18 kHz.
        let output = resample(96_000, &tone(96_000, 30_000.0, 96_000), 4_096);
        let alias = amplitude(&output, 18_000.0);
        assert!(alias < 3.0e-3, "alias {alias}");
    }

    #[test]
    fn interpolated_phases_stay_accurate() {
        // 48 001 Hz shares no factor with the engine rate.
        let output = resample(48_001, &tone(48_001, 5_000.0, 48_001), 4_096);
        let kept = amplitude(&output, 5_000.0);
        assert!((kept - 1.0).abs() < 0.01, "passband {kept}");
    }

    #[test]
    fn both_channels_are_resampled_independently() {
        let output = resample(44_100, &tone(44_100, 1_000.0, 10_000), 1_000);
        assert!(output.iter().all(|f| (f[0] + f[1]).abs() < 1.0e-6));
    }
}
