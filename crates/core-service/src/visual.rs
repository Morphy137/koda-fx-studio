//! The visualiser's control-side maths: a log-spaced, smoothed spectrum and a scrolling waveform
//! envelope, computed from the samples the taps copied (see [`crate::visual_tap`]).
//!
//! All of it runs on the publisher thread and only while the UI has the visualiser enabled.

use std::sync::Arc;

use fs_audio_engine::ENGINE_SAMPLE_RATE;
use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use serde::Serialize;

use crate::visual_tap::TapReader;

/// Samples per FFT frame.
pub const FFT_SIZE: usize = 2_048;
/// Samples between two FFT frames (50 % overlap).
pub const FFT_HOP: usize = FFT_SIZE / 2;
/// Number of logarithmically spaced spectrum bands.
pub const BAND_COUNT: usize = 48;
/// Lower edge of the first band, in hertz.
pub const BAND_MIN_HZ: f32 = 40.0;
/// Upper edge of the last band, in hertz.
pub const BAND_MAX_HZ: f32 = 20_000.0;
/// Level of silence and the lowest level reported, in dBFS.
pub const SPECTRUM_FLOOR_DB: f32 = -90.0;
/// Waveform envelope buckets per second.
pub const WAVEFORM_BUCKETS_PER_SECOND: usize = 100;
/// Samples summarised by one waveform bucket.
pub const WAVEFORM_BUCKET_SAMPLES: usize =
    ENGINE_SAMPLE_RATE as usize / WAVEFORM_BUCKETS_PER_SECOND;

/// Time constant with which a band rises towards a louder reading, in seconds.
const ATTACK_SECONDS: f32 = 0.030;
/// Time constant with which a band falls towards a quieter reading, in seconds.
const DECAY_SECONDS: f32 = 0.300;
/// Spectrum levels are rounded to this step before they are sent, in dB.
const SPECTRUM_ROUNDING_DB: f32 = 0.1;
/// Waveform values are rounded to this step before they are sent.
const WAVEFORM_ROUNDING: f32 = 0.001;
/// Smallest amplitude considered when converting to dB (avoids `log10(0)`).
const MIN_AMPLITUDE: f32 = 1.0e-12;
const SAMPLE_RATE_HZ: f32 = ENGINE_SAMPLE_RATE as f32;

/// The `BAND_COUNT + 1` band edges, in hertz, logarithmically spaced from [`BAND_MIN_HZ`] to
/// [`BAND_MAX_HZ`].
pub fn band_edges_hz() -> Vec<f32> {
    let ratio = BAND_MAX_HZ / BAND_MIN_HZ;
    (0..=BAND_COUNT)
        .map(|edge| BAND_MIN_HZ * ratio.powf(edge as f32 / BAND_COUNT as f32))
        .collect()
}

/// Static description of the visualiser's data, for drawing axes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VisualLayout {
    pub sample_rate: u32,
    pub fft_size: usize,
    pub band_count: usize,
    /// `band_count + 1` edges in hertz; band `i` spans `band_edges_hz[i]..band_edges_hz[i + 1]`.
    pub band_edges_hz: Vec<f32>,
    pub floor_db: f32,
    pub waveform_buckets_per_second: usize,
}

impl VisualLayout {
    pub fn current() -> Self {
        Self {
            sample_rate: ENGINE_SAMPLE_RATE,
            fft_size: FFT_SIZE,
            band_count: BAND_COUNT,
            band_edges_hz: band_edges_hz(),
            floor_db: SPECTRUM_FLOOR_DB,
            waveform_buckets_per_second: WAVEFORM_BUCKETS_PER_SECOND,
        }
    }
}

fn round_to(value: f32, step: f32) -> f32 {
    (value / step).round() * step
}

/// Where a band's level comes from in the FFT output.
#[derive(Debug, Clone, Copy, PartialEq)]
enum BandSource {
    /// The loudest of the bins `start..end`.
    Bins { start: usize, end: usize },
    /// A band narrower than a bin: the amplitude interpolated between `index` and `index + 1`.
    Between { index: usize, fraction: f32 },
}

fn band_sources() -> Vec<BandSource> {
    let bin_hz = SAMPLE_RATE_HZ / FFT_SIZE as f32;
    let last_bin = FFT_SIZE / 2;
    let edges = band_edges_hz();
    edges
        .windows(2)
        .map(|edge| {
            let start = ((edge[0] / bin_hz).ceil() as usize).max(1);
            let end = ((edge[1] / bin_hz).ceil() as usize).min(last_bin + 1);
            if end > start {
                return BandSource::Bins { start, end };
            }
            let centre = (edge[0] * edge[1]).sqrt() / bin_hz;
            let index = (centre.floor() as usize).min(last_bin - 1);
            BandSource::Between {
                index,
                fraction: centre - index as f32,
            }
        })
        .collect()
}

/// A Hann-windowed FFT of the newest [`FFT_SIZE`] samples every [`FFT_HOP`] samples, folded into
/// [`BAND_COUNT`] bands in dBFS with attack/decay smoothing. A full-scale sine reads 0 dBFS.
pub struct SpectrumAnalyzer {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    window_sum: f32,
    /// The newest samples, as a circular buffer.
    history: Vec<f32>,
    write_index: usize,
    filled: usize,
    since_frame: usize,
    time_buffer: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    fft_scratch: Vec<Complex<f32>>,
    amplitudes: Vec<f32>,
    sources: Vec<BandSource>,
    levels_db: [f32; BAND_COUNT],
    attack: f32,
    decay: f32,
}

impl SpectrumAnalyzer {
    pub fn new() -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
        let window: Vec<f32> = (0..FFT_SIZE)
            .map(|index| 0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / FFT_SIZE as f32).cos())
            .collect();
        let hop_seconds = FFT_HOP as f32 / SAMPLE_RATE_HZ;
        Self {
            window_sum: window.iter().sum(),
            window,
            history: vec![0.0; FFT_SIZE],
            write_index: 0,
            filled: 0,
            since_frame: 0,
            time_buffer: fft.make_input_vec(),
            spectrum: fft.make_output_vec(),
            fft_scratch: fft.make_scratch_vec(),
            amplitudes: vec![0.0; FFT_SIZE / 2 + 1],
            sources: band_sources(),
            levels_db: [SPECTRUM_FLOOR_DB; BAND_COUNT],
            attack: smoothing_coefficient(hop_seconds, ATTACK_SECONDS),
            decay: smoothing_coefficient(hop_seconds, DECAY_SECONDS),
            fft,
        }
    }

    /// Forgets all audio and returns every band to the floor.
    pub fn reset(&mut self) {
        self.history.fill(0.0);
        self.write_index = 0;
        self.filled = 0;
        self.since_frame = 0;
        self.levels_db = [SPECTRUM_FLOOR_DB; BAND_COUNT];
    }

    /// Feeds samples; every [`FFT_HOP`] samples (once a full frame has arrived) the bands update.
    pub fn push(&mut self, samples: &[f32]) {
        for sample in samples {
            self.history[self.write_index] = *sample;
            self.write_index = (self.write_index + 1) % FFT_SIZE;
            self.filled = (self.filled + 1).min(FFT_SIZE);
            self.since_frame += 1;
            if self.since_frame >= FFT_HOP && self.filled >= FFT_SIZE {
                self.since_frame -= FFT_HOP;
                self.analyze();
            }
        }
    }

    /// The smoothed band levels in dBFS.
    pub fn levels_db(&self) -> &[f32; BAND_COUNT] {
        &self.levels_db
    }

    fn analyze(&mut self) {
        for (index, slot) in self.time_buffer.iter_mut().enumerate() {
            *slot = self.history[(self.write_index + index) % FFT_SIZE] * self.window[index];
        }
        let transformed = self.fft.process_with_scratch(
            &mut self.time_buffer,
            &mut self.spectrum,
            &mut self.fft_scratch,
        );
        if transformed.is_err() {
            return;
        }
        let scale = 2.0 / self.window_sum;
        for (amplitude, bin) in self.amplitudes.iter_mut().zip(&self.spectrum) {
            *amplitude = bin.norm() * scale;
        }
        for (band, source) in self.sources.iter().enumerate() {
            let amplitude = match *source {
                BandSource::Bins { start, end } => self.amplitudes[start..end]
                    .iter()
                    .fold(0.0_f32, |loudest, value| loudest.max(*value)),
                BandSource::Between { index, fraction } => {
                    let (low, high) = (self.amplitudes[index], self.amplitudes[index + 1]);
                    low + (high - low) * fraction
                }
            };
            let target = (20.0 * amplitude.max(MIN_AMPLITUDE).log10()).max(SPECTRUM_FLOOR_DB);
            let level = &mut self.levels_db[band];
            let coefficient = if target > *level {
                self.attack
            } else {
                self.decay
            };
            *level += (target - *level) * coefficient;
        }
    }
}

impl Default for SpectrumAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

/// Fraction of the distance to the target covered in `step_seconds` by a first-order filter with
/// the given time constant.
fn smoothing_coefficient(step_seconds: f32, time_constant_seconds: f32) -> f32 {
    1.0 - (-step_seconds / time_constant_seconds).exp()
}

/// Waveform envelope buckets: the minimum and maximum sample of each bucket, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct WaveformBuckets {
    pub min: Vec<f32>,
    pub max: Vec<f32>,
}

/// Summarises a sample stream into buckets of [`WAVEFORM_BUCKET_SAMPLES`] samples.
#[derive(Debug, Clone)]
pub struct WaveformAccumulator {
    min: f32,
    max: f32,
    count: usize,
}

impl WaveformAccumulator {
    pub fn new() -> Self {
        Self {
            min: f32::INFINITY,
            max: f32::NEG_INFINITY,
            count: 0,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Adds samples; every completed bucket is appended to `out`.
    pub fn push(&mut self, samples: &[f32], out: &mut WaveformBuckets) {
        for sample in samples {
            self.min = self.min.min(*sample);
            self.max = self.max.max(*sample);
            self.count += 1;
            if self.count == WAVEFORM_BUCKET_SAMPLES {
                out.min.push(round_to(self.min, WAVEFORM_ROUNDING));
                out.max.push(round_to(self.max, WAVEFORM_ROUNDING));
                self.reset();
            }
        }
    }
}

impl Default for WaveformAccumulator {
    fn default() -> Self {
        Self::new()
    }
}

/// The waveform buckets completed since the previous frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaveformFrame {
    /// Index of the first bucket of this frame, counted from when the visualiser was enabled;
    /// `first_bucket + min.len()` is the next frame's `first_bucket`.
    pub first_bucket: u64,
    pub min: Vec<f32>,
    pub max: Vec<f32>,
}

/// One tap's data for one frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TapFrame {
    /// `BAND_COUNT` levels in dBFS, from [`BAND_MIN_HZ`] up, already smoothed.
    pub spectrum: Vec<f32>,
    pub waveform: WaveformFrame,
}

/// Turns one tap's ring into frames.
pub(crate) struct TapAnalyzer {
    reader: TapReader,
    spectrum: SpectrumAnalyzer,
    waveform: WaveformAccumulator,
    buckets_sent: u64,
}

impl TapAnalyzer {
    pub(crate) fn new(reader: TapReader) -> Self {
        Self {
            reader,
            spectrum: SpectrumAnalyzer::new(),
            waveform: WaveformAccumulator::new(),
            buckets_sent: 0,
        }
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.spectrum.reset();
        self.waveform.reset();
        self.buckets_sent = 0;
        self.reader.set_enabled(enabled);
    }

    pub(crate) fn dropped_samples(&self) -> u64 {
        self.reader.dropped_samples()
    }

    /// Drains the ring and reports the new state.
    pub(crate) fn frame(&mut self) -> TapFrame {
        let mut buckets = WaveformBuckets::default();
        let spectrum = &mut self.spectrum;
        let waveform = &mut self.waveform;
        self.reader.drain(|chunk| {
            spectrum.push(chunk);
            waveform.push(chunk, &mut buckets);
        });
        let first_bucket = self.buckets_sent;
        self.buckets_sent += buckets.min.len() as u64;
        TapFrame {
            spectrum: self
                .spectrum
                .levels_db()
                .iter()
                .map(|level| round_to(*level, SPECTRUM_ROUNDING_DB))
                .collect(),
            waveform: WaveformFrame {
                first_bucket,
                min: buckets.min,
                max: buckets.max,
            },
        }
    }
}

/// Total samples dropped by each tap because its ring was full.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DroppedSamples {
    pub input: u64,
    pub output: u64,
}

/// What `audio://visual` carries.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VisualFrame {
    pub sample_rate: u32,
    /// The microphone signal after the input gain.
    pub input: TapFrame,
    /// What is sent to the virtual cable and the monitor (silent while muted).
    pub output: TapFrame,
    pub dropped_samples: DroppedSamples,
}

/// Both taps of a running chain.
pub(crate) struct VisualPipeline {
    input: TapAnalyzer,
    output: TapAnalyzer,
}

impl VisualPipeline {
    pub(crate) fn new(input: TapReader, output: TapReader) -> Self {
        Self {
            input: TapAnalyzer::new(input),
            output: TapAnalyzer::new(output),
        }
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.input.set_enabled(enabled);
        self.output.set_enabled(enabled);
    }

    pub(crate) fn frame(&mut self) -> VisualFrame {
        VisualFrame {
            sample_rate: ENGINE_SAMPLE_RATE,
            input: self.input.frame(),
            output: self.output.frame(),
            dropped_samples: DroppedSamples {
                input: self.input.dropped_samples(),
                output: self.output.dropped_samples(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use fs_dsp::processor::{AudioBuffer, Processor};

    use super::*;
    use crate::visual_tap::tap_pair;

    const SINE_HZ: f32 = 1_000.0;
    const SINE_DBFS: f32 = -12.0;
    /// Hann scalloping loss is at most 1.42 dB; allow a little more for the smoothing tail.
    const LEVEL_TOLERANCE_DB: f32 = 1.6;
    const SETTLE_SECONDS: usize = 1;

    fn sine(frequency_hz: f32, amplitude: f32, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|index| {
                amplitude
                    * (std::f32::consts::TAU * frequency_hz * index as f32 / SAMPLE_RATE_HZ).sin()
            })
            .collect()
    }

    fn dbfs_to_amplitude(db: f32) -> f32 {
        10.0_f32.powf(db / 20.0)
    }

    fn analyze(samples: &[f32]) -> [f32; BAND_COUNT] {
        let mut analyzer = SpectrumAnalyzer::new();
        analyzer.push(samples);
        *analyzer.levels_db()
    }

    fn loudest_band(levels: &[f32; BAND_COUNT]) -> usize {
        levels
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(index, _)| index)
            .unwrap()
    }

    #[test]
    fn band_edges_are_monotonic_and_cover_the_audible_range() {
        let edges = band_edges_hz();
        assert_eq!(edges.len(), BAND_COUNT + 1);
        assert!((edges[0] - 40.0).abs() < 1e-3);
        assert!((edges[BAND_COUNT] - 20_000.0).abs() < 0.05);
        assert!(edges.windows(2).all(|pair| pair[1] > pair[0]));
        let ratios: Vec<f32> = edges.windows(2).map(|pair| pair[1] / pair[0]).collect();
        assert!(ratios.iter().all(|ratio| (ratio - ratios[0]).abs() < 1e-3));
    }

    #[test]
    fn every_band_reads_from_a_valid_source() {
        for source in band_sources() {
            match source {
                BandSource::Bins { start, end } => {
                    assert!(start >= 1 && end > start && end <= FFT_SIZE / 2 + 1)
                }
                BandSource::Between { index, fraction } => {
                    assert!(index < FFT_SIZE / 2 && (0.0..=1.0).contains(&fraction))
                }
            }
        }
    }

    #[test]
    fn a_one_kilohertz_sine_lands_in_its_band_at_its_level() {
        let samples = sine(
            SINE_HZ,
            dbfs_to_amplitude(SINE_DBFS),
            SETTLE_SECONDS * ENGINE_SAMPLE_RATE as usize,
        );
        let levels = analyze(&samples);
        let edges = band_edges_hz();
        let band = loudest_band(&levels);
        assert!(
            edges[band] <= SINE_HZ && SINE_HZ < edges[band + 1],
            "band {band} spans {}..{}",
            edges[band],
            edges[band + 1]
        );
        assert!(
            (levels[band] - SINE_DBFS).abs() < LEVEL_TOLERANCE_DB,
            "{} dBFS",
            levels[band]
        );
        // Far-away bands are essentially empty.
        assert!(levels[2] < SINE_DBFS - 40.0);
        assert!(levels[BAND_COUNT - 2] < SINE_DBFS - 40.0);
    }

    #[test]
    fn a_bin_centred_sine_reads_its_exact_level() {
        let bin_hz = SAMPLE_RATE_HZ / FFT_SIZE as f32;
        let frequency = 42.0 * bin_hz;
        let levels = analyze(&sine(
            frequency,
            dbfs_to_amplitude(SINE_DBFS),
            ENGINE_SAMPLE_RATE as usize,
        ));
        let band = loudest_band(&levels);
        assert!((levels[band] - SINE_DBFS).abs() < 0.2, "{}", levels[band]);
    }

    #[test]
    fn sines_across_the_range_land_in_their_own_bands() {
        let edges = band_edges_hz();
        for frequency in [60.0, 120.0, 440.0, 3_000.0, 8_000.0, 16_000.0] {
            let levels = analyze(&sine(frequency, 0.5, ENGINE_SAMPLE_RATE as usize));
            let band = loudest_band(&levels);
            assert!(
                edges[band] * 0.85 <= frequency && frequency < edges[band + 1] * 1.15,
                "{frequency} Hz peaked in band {band} ({}..{})",
                edges[band],
                edges[band + 1]
            );
            assert!(levels[band] > -12.0, "{frequency} Hz read {}", levels[band]);
        }
    }

    #[test]
    fn silence_reads_the_floor() {
        let levels = analyze(&vec![0.0; FFT_SIZE * 4]);
        assert!(levels.iter().all(|level| *level == SPECTRUM_FLOOR_DB));
        // Nothing has been computed before a whole frame arrived.
        let early = analyze(&sine(SINE_HZ, 0.5, FFT_SIZE - 1));
        assert!(early.iter().all(|level| *level == SPECTRUM_FLOOR_DB));
    }

    #[test]
    fn levels_decay_back_towards_the_floor() {
        let mut analyzer = SpectrumAnalyzer::new();
        analyzer.push(&sine(SINE_HZ, 0.5, ENGINE_SAMPLE_RATE as usize));
        let loud = *analyzer
            .levels_db()
            .iter()
            .max_by(|a, b| a.total_cmp(b))
            .unwrap();
        analyzer.push(&vec![0.0; FFT_SIZE * 3]);
        let after = *analyzer
            .levels_db()
            .iter()
            .max_by(|a, b| a.total_cmp(b))
            .unwrap();
        assert!(after < loud - 3.0, "it decays, but not instantly");
        assert!(after > SPECTRUM_FLOOR_DB, "the decay is smoothed");
        analyzer.push(&vec![0.0; ENGINE_SAMPLE_RATE as usize * 5]);
        let gone = *analyzer
            .levels_db()
            .iter()
            .max_by(|a, b| a.total_cmp(b))
            .unwrap();
        assert!(gone < SPECTRUM_FLOOR_DB + 3.0);
    }

    #[test]
    fn the_waveform_envelope_of_a_known_signal_is_exact() {
        let mut accumulator = WaveformAccumulator::new();
        let mut buckets = WaveformBuckets::default();
        // Bucket 0 holds 0..479 scaled; bucket 1 a constant -0.25.
        let first: Vec<f32> = (0..WAVEFORM_BUCKET_SAMPLES)
            .map(|index| index as f32 / WAVEFORM_BUCKET_SAMPLES as f32 - 0.5)
            .collect();
        let second = vec![-0.25; WAVEFORM_BUCKET_SAMPLES];
        // Feed in awkward slices that straddle the bucket boundary.
        let stream: Vec<f32> = first.iter().chain(&second).copied().collect();
        for chunk in stream.chunks(170) {
            accumulator.push(chunk, &mut buckets);
        }
        assert_eq!(buckets.min.len(), 2);
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(close(buckets.min[0], -0.5));
        assert!(close(buckets.max[0], 0.498), "{}", buckets.max[0]);
        assert!(close(buckets.min[1], -0.25) && close(buckets.max[1], -0.25));
        // A partial bucket stays pending.
        accumulator.push(&[0.9; 10], &mut buckets);
        assert_eq!(buckets.min.len(), 2);
    }

    #[test]
    fn the_bucket_rate_is_one_hundred_per_second() {
        assert_eq!(
            WAVEFORM_BUCKET_SAMPLES * WAVEFORM_BUCKETS_PER_SECOND,
            ENGINE_SAMPLE_RATE as usize
        );
        let mut accumulator = WaveformAccumulator::new();
        let mut buckets = WaveformBuckets::default();
        accumulator.push(&sine(100.0, 0.5, ENGINE_SAMPLE_RATE as usize), &mut buckets);
        assert_eq!(buckets.min.len(), WAVEFORM_BUCKETS_PER_SECOND);
    }

    #[test]
    fn a_pipeline_reports_both_taps_and_counts_new_buckets_once() {
        let (mut input_tap, input_reader) = tap_pair();
        let (mut output_tap, output_reader) = tap_pair();
        let mut pipeline = VisualPipeline::new(input_reader, output_reader);
        let mut buffer = AudioBuffer::new(1, WAVEFORM_BUCKET_SAMPLES * 3);

        // Disabled: nothing is captured.
        buffer.channel_mut(0).fill(0.5);
        input_tap.process(&mut buffer);
        output_tap.process(&mut buffer);
        assert!(pipeline.frame().input.waveform.min.is_empty());

        pipeline.set_enabled(true);
        buffer.channel_mut(0).fill(0.5);
        input_tap.process(&mut buffer);
        buffer.channel_mut(0).fill(0.0);
        output_tap.process(&mut buffer);
        let first = pipeline.frame();
        assert_eq!(first.sample_rate, ENGINE_SAMPLE_RATE);
        assert_eq!(first.input.waveform.first_bucket, 0);
        assert_eq!(first.input.waveform.max, vec![0.5; 3]);
        assert_eq!(first.output.waveform.max, vec![0.0; 3]);
        assert_eq!(first.input.spectrum.len(), BAND_COUNT);

        buffer.channel_mut(0).fill(0.25);
        input_tap.process(&mut buffer);
        let second = pipeline.frame();
        assert_eq!(second.input.waveform.first_bucket, 3);
        assert_eq!(second.input.waveform.min, vec![0.25; 3]);
        assert_eq!(
            second.dropped_samples,
            DroppedSamples {
                input: 0,
                output: 0
            }
        );
    }

    #[test]
    fn the_layout_describes_the_bands() {
        let layout = VisualLayout::current();
        assert_eq!(layout.band_edges_hz.len(), layout.band_count + 1);
        assert_eq!(layout.sample_rate, 48_000);
        let json = serde_json::to_value(&layout).unwrap();
        assert_eq!(json["band_count"], BAND_COUNT);
        assert_eq!(json["floor_db"], -90.0);
    }
}
