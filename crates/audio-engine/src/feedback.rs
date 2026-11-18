//! Live acoustic-feedback detection on the monitored voice.
//!
//! The capture thread only publishes raw samples into a [`FeedbackTap`] (relaxed atomic stores,
//! no allocation, no lock); everything else runs on the watcher thread (see
//! [`crate::feedback_watch`]). Feedback shows up in the microphone signal as a narrow-band tone
//! that holds one frequency and keeps getting louder. Speech is broadband, a sung note has
//! harmonics and drifts, and a whistle holds its level, so requiring *all* of "dominant single
//! peak, stable frequency, level rising" separates them.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

/// Capacity of the tap in samples (a power of two, about 340 ms at 48 kHz).
const TAP_CAPACITY: usize = 1 << 14;
const TAP_MASK: u64 = TAP_CAPACITY as u64 - 1;

/// Analysis window and hop, in samples.
const FRAME: usize = 4096;
const HOP: usize = 2048;
/// Frequency band searched for the tone, in hertz.
const BAND_LOW_HZ: f32 = 150.0;
const BAND_HIGH_HZ: f32 = 8_000.0;
/// Bins on each side of the peak that belong to its (Hann) main lobe.
const LOBE_HALF_WIDTH: usize = 2;
/// Share of the band's energy the peak lobe must hold to count as a pure tone.
const TONAL_MIN: f32 = 0.85;
/// Tones quieter than this (dBFS) are ignored.
const LEVEL_FLOOR_DB: f32 = -55.0;
/// Frame-to-frame frequency movement allowed within a run, and over the whole run, in bins.
const STEP_BINS: usize = 1;
const DRIFT_BINS: usize = 3;
/// Frames without a tone a run survives (a single noisy frame must not restart it).
const MAX_MISSES: usize = 2;
/// A run must last this long (frames, about 0.6 s) ...
const MIN_RUN_FRAMES: usize = 14;
/// ... and rise by this much (dB, last three frames against the first three) ...
const MIN_RISE_DB: f32 = 9.0;
/// ... with at least this share of the steps not falling (smoothed).
const MIN_RISING_RATIO: f32 = 0.7;
/// Consecutive frames meeting every condition before the warning latches.
const CONFIRM_FRAMES: usize = 3;
/// Frames of level history kept per run.
const HISTORY: usize = 128;

/// Lock-free hand-over of mono samples from the capture thread to the analysis thread.
#[derive(Debug)]
pub struct FeedbackTap {
    slots: Box<[AtomicU32]>,
    written: AtomicU64,
}

impl Default for FeedbackTap {
    fn default() -> Self {
        Self {
            slots: (0..TAP_CAPACITY).map(|_| AtomicU32::new(0)).collect(),
            written: AtomicU64::new(0),
        }
    }
}

impl FeedbackTap {
    /// Audio-thread side: appends a block.
    pub fn write(&self, block: &[f32]) {
        let start = self.written.load(Ordering::Relaxed);
        for (offset, sample) in block.iter().enumerate() {
            let slot = (start + offset as u64) & TAP_MASK;
            if let Some(cell) = self.slots.get(slot as usize) {
                cell.store(sample.to_bits(), Ordering::Relaxed);
            }
        }
        self.written
            .store(start + block.len() as u64, Ordering::Release);
    }

    /// Total samples written so far.
    pub fn position(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }

    /// Analysis side: appends to `out` the samples written since `cursor` and moves the cursor.
    /// Returns false when the writer lapped the reader (samples were lost; the caller should
    /// reset its analysis).
    pub fn read_since(&self, cursor: &mut u64, out: &mut Vec<f32>) -> bool {
        let end = self.position();
        let mut contiguous = true;
        if end.saturating_sub(*cursor) > TAP_CAPACITY as u64 / 2 {
            *cursor = end.saturating_sub(TAP_CAPACITY as u64 / 2);
            contiguous = false;
        }
        for index in *cursor..end {
            let bits = self
                .slots
                .get((index & TAP_MASK) as usize)
                .map_or(0, |cell| cell.load(Ordering::Relaxed));
            out.push(f32::from_bits(bits));
        }
        *cursor = end;
        contiguous
    }
}

/// One tone being followed.
#[derive(Debug, Default)]
struct Run {
    start_bin: usize,
    bin: usize,
    misses: usize,
    levels: Vec<f32>,
    confirmed: usize,
}

/// The detector. Feed it consecutive samples; it latches once feedback is recognised.
pub struct FeedbackDetector {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    pending: Vec<f32>,
    input: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    power: Vec<f32>,
    band: (usize, usize),
    run: Option<Run>,
    detected: bool,
}

impl FeedbackDetector {
    pub fn new(sample_rate: u32) -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FRAME);
        let hz_per_bin = sample_rate as f32 / FRAME as f32;
        let window = (0..FRAME)
            .map(|n| 0.5 - 0.5 * (std::f32::consts::TAU * n as f32 / FRAME as f32).cos())
            .collect();
        Self {
            input: fft.make_input_vec(),
            spectrum: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            power: vec![0.0; FRAME / 2 + 1],
            fft,
            window,
            pending: Vec::with_capacity(FRAME * 2),
            band: (
                (BAND_LOW_HZ / hz_per_bin) as usize,
                ((BAND_HIGH_HZ / hz_per_bin) as usize).min(FRAME / 2 - LOBE_HALF_WIDTH - 1),
            ),
            run: None,
            detected: false,
        }
    }

    pub fn detected(&self) -> bool {
        self.detected
    }

    /// Forgets everything (acknowledged, monitoring switched off, samples lost).
    pub fn reset(&mut self) {
        self.pending.clear();
        self.run = None;
        self.detected = false;
    }

    /// Analyses new samples; returns [`detected`](Self::detected).
    pub fn push(&mut self, samples: &[f32]) -> bool {
        self.pending.extend_from_slice(samples);
        while self.pending.len() >= FRAME {
            self.analyse_frame();
            self.pending.drain(..HOP);
        }
        self.detected
    }

    fn analyse_frame(&mut self) {
        for ((slot, &sample), &weight) in self.input.iter_mut().zip(&self.pending).zip(&self.window)
        {
            *slot = sample * weight;
        }
        if self
            .fft
            .process_with_scratch(&mut self.input, &mut self.spectrum, &mut self.scratch)
            .is_err()
        {
            return;
        }
        for (power, bin) in self.power.iter_mut().zip(&self.spectrum) {
            *power = bin.norm_sqr();
        }
        let (low, high) = self.band;
        let band = &self.power[low..=high];
        let total: f32 = band.iter().sum();
        let peak = band
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or(low, |(index, _)| low + index);
        let lobe: f32 = self.power
            [peak.saturating_sub(LOBE_HALF_WIDTH)..=(peak + LOBE_HALF_WIDTH).min(high)]
            .iter()
            .sum();
        // A sine of amplitude `a` gives a Hann-windowed bin magnitude of `a * FRAME / 4`.
        let amplitude = lobe.sqrt() * 4.0 / FRAME as f32;
        let level_db = 20.0 * amplitude.max(1e-9).log10();
        let tonal = total > 0.0 && lobe / total >= TONAL_MIN && level_db >= LEVEL_FLOOR_DB;
        self.follow(peak, level_db, tonal);
    }

    fn follow(&mut self, bin: usize, level_db: f32, tonal: bool) {
        let continues = |run: &Run| {
            bin.abs_diff(run.bin) <= STEP_BINS && bin.abs_diff(run.start_bin) <= DRIFT_BINS
        };
        match (&mut self.run, tonal) {
            (Some(run), true) if continues(run) => {
                run.bin = bin;
                run.misses = 0;
                if run.levels.len() == HISTORY {
                    run.levels.remove(0);
                }
                run.levels.push(level_db);
            }
            (Some(run), false) if run.misses < MAX_MISSES => run.misses += 1,
            (_, true) => {
                self.run = Some(Run {
                    start_bin: bin,
                    bin,
                    levels: vec![level_db],
                    ..Run::default()
                });
            }
            (_, false) => self.run = None,
        }
        if let Some(run) = &mut self.run {
            if rising_feedback(&run.levels) {
                run.confirmed += 1;
            } else {
                run.confirmed = 0;
            }
            if run.confirmed >= CONFIRM_FRAMES {
                self.detected = true;
            }
        }
    }
}

/// Whether the levels of a held tone show a steady build-up.
fn rising_feedback(levels: &[f32]) -> bool {
    if levels.len() < MIN_RUN_FRAMES {
        return false;
    }
    let mean = |slice: &[f32]| slice.iter().sum::<f32>() / slice.len() as f32;
    let rise = mean(&levels[levels.len() - 3..]) - mean(&levels[..3]);
    if rise < MIN_RISE_DB {
        return false;
    }
    let smoothed: Vec<f32> = levels.windows(3).map(mean).collect();
    let steps = smoothed.len().saturating_sub(1).max(1);
    let non_falling = smoothed
        .windows(2)
        .filter(|pair| pair[1] >= pair[0] - 0.25)
        .count();
    non_falling as f32 / steps as f32 >= MIN_RISING_RATIO
}

#[cfg(test)]
#[path = "feedback_tests.rs"]
mod tests;
