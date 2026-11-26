//! [`HqDenoiser`]: DeepFilterNet 3 behind the [`Processor`] trait.
//!
//! # Latency
//!
//! The audio thread cuts the signal into 10 ms frames and queues them for the worker; the
//! enhanced frame comes back [`PIPELINE_FRAMES`] later (two hops, which leaves the worker one
//! hop = 10 ms to finish before its result is due). On top of that the model itself delays the
//! signal by [`MODEL_DELAY_FRAMES`] (10 ms STFT overlap plus two frames of look-ahead). The dry
//! path is delayed by the same [`LATENCY_FRAMES`], so dry/wet blends are phase aligned.
//!
//! # Worker overruns
//!
//! If a result is not back in time the dry signal plays for that frame (a short burst of the
//! unprocessed sound rather than a dropout) and the late result is discarded on arrival, so the
//! timeline never shifts. Switching between the model's output and that dry fallback crossfades
//! over [`FALLBACK_CROSSFADE_FRAMES`] instead of jumping (a click).
//!
//! # Session restarts
//!
//! `prepare` keeps the worker, and so the loaded model, when the channel count is unchanged and
//! the rate is still supported: the timeline is only resynchronised. A worker that must go is
//! stopped without waiting for it, so a model load in progress never blocks the caller.

use crate::worker::{HOP_FRAMES, Shared, Worker, frame_len};
use fs_dsp::denoise::{DenoiserParams, MIX_RAMP_SECONDS};
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;

/// DeepFilterNet 3's own delay at 48 kHz: 10 ms STFT overlap plus two frames of look-ahead.
pub const MODEL_DELAY_FRAMES: usize = 3 * HOP_FRAMES;

/// Delay of the frame transport: the worker's result is played two hops after its input.
pub const PIPELINE_FRAMES: usize = 2 * HOP_FRAMES;

/// Total latency of the engine in frames (50 ms at 48 kHz).
pub const LATENCY_FRAMES: usize = PIPELINE_FRAMES + MODEL_DELAY_FRAMES;

/// Output frames already "in flight" at start: one less than the pipeline depth in hops.
const PREFILL_FRAMES: usize = PIPELINE_FRAMES / HOP_FRAMES - 1;

/// Frames each ring can hold; far more than the pipeline ever has outstanding.
const RING_FRAMES: usize = 8;

const SUPPORTED_SAMPLE_RATE_HZ: f32 = 48_000.0;
const SAMPLE_RATE_TOLERANCE_HZ: f32 = 0.5;
const DENORMAL_FLOOR: f32 = 1.0e-20;

/// Length of the crossfade between the model's output and the dry fallback (2.5 ms).
pub const FALLBACK_CROSSFADE_FRAMES: usize = 120;

/// Local SNR range (dB) mapped to the 0..1 voice-activity meter.
const METER_SNR_FLOOR_DB: f32 = -5.0;
const METER_SNR_SPAN_DB: f32 = 25.0;

/// Where the worker's model is in its life cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HqStatus {
    /// Nobody asked for the engine yet; the model is not loaded.
    Idle,
    /// The model is loading in the background.
    Loading,
    /// The engine is producing results.
    Ready,
    /// The model could not be loaded or the worker could not start.
    Failed,
}

/// Cloneable control-side handle to an [`HqDenoiser`] (the engine selector hands it to the
/// parameter table, which runs on the control thread).
#[derive(Debug, Clone)]
pub struct HqHandle {
    shared: Arc<Shared>,
}

impl HqHandle {
    /// Starts loading the model in the background if it has not been requested yet.
    pub fn request(&self) {
        self.shared.request();
    }

    pub fn status(&self) -> HqStatus {
        if self.shared.has_failed() {
            HqStatus::Failed
        } else if self.shared.is_ready() {
            HqStatus::Ready
        } else if self.shared.is_requested() {
            HqStatus::Loading
        } else {
            HqStatus::Idle
        }
    }

    pub fn is_ready(&self) -> bool {
        self.shared.is_ready()
    }
}

#[derive(Debug, Clone)]
struct DelayLine {
    samples: Vec<f32>,
    position: usize,
}

impl DelayLine {
    fn new(delay_frames: usize) -> Self {
        Self {
            samples: vec![0.0; delay_frames.max(1)],
            position: 0,
        }
    }

    fn reset(&mut self) {
        self.samples.fill(0.0);
        self.position = 0;
    }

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

/// Share of the model's output against the dry fallback, moving linearly towards 1 (model) or 0
/// (fallback) by one [`FALLBACK_CROSSFADE_FRAMES`]-th per sample.
#[derive(Debug, Clone, Copy)]
struct WetShare(f32);

impl WetShare {
    const FULL: Self = Self(1.0);
    const STEP: f32 = 1.0 / FALLBACK_CROSSFADE_FRAMES as f32;

    #[inline]
    fn next(&mut self, fallback: bool) -> f32 {
        self.0 = if fallback {
            (self.0 - Self::STEP).max(0.0)
        } else {
            (self.0 + Self::STEP).min(1.0)
        };
        self.0
    }
}

/// Audio-thread end of the frame transport.
struct Pipeline {
    worker: Worker,
    channels: usize,
    input: Producer<f32>,
    output: Consumer<f32>,
    in_frame: Vec<f32>,
    out_frame: Vec<f32>,
    scratch: Vec<f32>,
    /// Position inside the current frame.
    position: usize,
    /// Results still to be discarded because their frame was already played from the dry path.
    owed: usize,
    /// Zero frames still to play before the first result is due.
    prefill: usize,
    /// The current output frame is the dry signal because the worker was late.
    fallback: bool,
}

impl Pipeline {
    fn new(shared: &Arc<Shared>, channels: usize) -> Option<Self> {
        let floats = frame_len(channels);
        let (input_producer, input_consumer) = RingBuffer::new(floats * RING_FRAMES);
        let (output_producer, output_consumer) = RingBuffer::new(floats * RING_FRAMES);
        let worker = Worker::spawn(
            Arc::clone(shared),
            channels,
            input_consumer,
            output_producer,
        )?;
        Some(Self {
            worker,
            channels,
            input: input_producer,
            output: output_consumer,
            in_frame: vec![0.0; floats],
            out_frame: vec![0.0; floats],
            scratch: vec![0.0; floats],
            position: 0,
            owed: 0,
            prefill: PREFILL_FRAMES,
            fallback: false,
        })
    }

    /// Forgets everything in flight and starts a fresh timeline.
    fn resync(&mut self, shared: &Shared) {
        let generation = shared.next_generation();
        while self.output.pop().is_ok() {}
        self.in_frame.fill(0.0);
        self.out_frame.fill(0.0);
        self.in_frame[0] = generation as f32;
        self.position = 0;
        self.owed = 0;
        self.prefill = PREFILL_FRAMES;
        self.fallback = false;
    }

    fn read_frame(&mut self) -> bool {
        if self.output.slots() < self.scratch.len() {
            return false;
        }
        for slot in &mut self.scratch {
            *slot = self.output.pop().unwrap_or(0.0);
        }
        true
    }

    /// Takes the next current-generation result into `out_frame`, if the worker has one.
    fn take_result(&mut self, generation: usize) -> bool {
        while self.owed > 0 {
            if !self.read_frame() {
                return false;
            }
            if self.scratch[0] as usize == generation {
                self.owed -= 1;
            }
        }
        while self.read_frame() {
            if self.scratch[0] as usize == generation {
                self.out_frame.copy_from_slice(&self.scratch);
                return true;
            }
        }
        false
    }

    /// Called whenever a whole frame of input has been collected.
    fn complete_frame(&mut self, generation: usize) {
        if self.input.slots() >= self.in_frame.len() {
            for sample in &self.in_frame {
                let _ = self.input.push(*sample);
            }
        }
        self.worker.wake();
        self.in_frame[0] = generation as f32;
        if self.prefill > 0 {
            self.prefill -= 1;
            self.out_frame[1..].fill(0.0);
            self.fallback = false;
        } else if self.take_result(generation) {
            self.fallback = false;
        } else {
            self.owed = self.owed.saturating_add(1);
            self.fallback = true;
        }
    }
}

/// DeepFilterNet 3 noise suppression, run on a worker thread.
///
/// Shares its [`DenoiserParams`] (mix, attenuation limit, voice meter) with the RNNoise
/// [`Denoiser`](fs_dsp::denoise::Denoiser) so both engines answer to the same controls.
pub struct HqDenoiser {
    params: DenoiserParams,
    shared: Arc<Shared>,
    pipeline: Option<Pipeline>,
    dry_delay: Vec<DelayLine>,
    dry_weight: SmoothedValue,
    /// The sample rate is the one the model supports.
    supported_rate: bool,
    /// The pipeline has a live timeline (the model was ready when the last frame was cut).
    synced: bool,
    wet_share: WetShare,
}

impl HqDenoiser {
    pub fn new(params: DenoiserParams) -> Self {
        let dry_weight = SmoothedValue::new(params.target_dry_weight(), MIX_RAMP_SECONDS);
        Self {
            params,
            shared: Arc::new(Shared::new()),
            pipeline: None,
            dry_delay: Vec::new(),
            dry_weight,
            supported_rate: false,
            synced: false,
            wet_share: WetShare::FULL,
        }
    }

    /// Control-side handle: request the model and watch its status.
    pub fn handle(&self) -> HqHandle {
        HqHandle {
            shared: Arc::clone(&self.shared),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.pipeline.is_some() && self.supported_rate && self.shared.is_ready()
    }

    fn delay_only(&mut self, buffer: &mut AudioBuffer) {
        for (index, delay) in self.dry_delay.iter_mut().enumerate() {
            for sample in buffer.channel_mut(index) {
                *sample = delay.process(*sample);
            }
        }
    }
}

impl Processor for HqDenoiser {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.supported_rate =
            (spec.sample_rate - SUPPORTED_SAMPLE_RATE_HZ).abs() <= SAMPLE_RATE_TOLERANCE_HZ;
        let channels = spec.channels.clamp(1, MAX_CHANNELS);
        self.dry_delay = (0..channels)
            .map(|_| DelayLine::new(LATENCY_FRAMES))
            .collect();
        self.synced = false;
        self.wet_share = WetShare::FULL;
        let reusable = self
            .pipeline
            .as_ref()
            .is_some_and(|pipeline| pipeline.channels == channels);
        if !self.supported_rate {
            self.pipeline = None;
        } else if !reusable {
            // Dropping the old pipeline stops its worker without waiting for it.
            self.pipeline = None;
            self.pipeline = Pipeline::new(&self.shared, channels);
        }
        self.dry_weight.set_target(self.params.target_dry_weight());
        self.dry_weight.prepare(spec.sample_rate);
        self.dry_weight.snap_to_target();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        let channels = buffer.channel_count().min(self.dry_delay.len());
        let frames = buffer.frames();
        let ready = self.shared.is_ready();
        let Some(pipeline) = self.pipeline.as_mut().filter(|_| ready) else {
            self.synced = false;
            self.delay_only(buffer);
            return;
        };
        if !self.synced {
            pipeline.resync(&self.shared);
            self.synced = true;
        }
        self.dry_weight.set_target(self.params.target_dry_weight());
        let generation = self.shared.generation();
        let start_weight = self.dry_weight;
        let mut wet_share = self.wet_share;
        let mut done = 0;
        while done < frames {
            let span = (frames - done).min(HOP_FRAMES - pipeline.position);
            let span_share = wet_share;
            for (channel, delay) in self.dry_delay.iter_mut().enumerate().take(channels) {
                let mut ramp = start_weight;
                ramp.skip(done);
                let mut share = span_share;
                let offset = 1 + channel * HOP_FRAMES + pipeline.position;
                let range = offset..offset + span;
                let (Some(collected), Some(results)) = (
                    pipeline.in_frame.get_mut(range.clone()),
                    pipeline.out_frame.get(range),
                ) else {
                    continue;
                };
                let samples = &mut buffer.channel_mut(channel)[done..done + span];
                for ((sample, slot), result) in samples.iter_mut().zip(collected).zip(results) {
                    let input = finite_or_zero(*sample);
                    let dry = delay.process(input);
                    *slot = input;
                    let model_share = share.next(pipeline.fallback);
                    let wet = *result * model_share + dry * (1.0 - model_share);
                    let dry_share = ramp.next();
                    *sample = flush_denormal(dry * dry_share + wet * (1.0 - dry_share));
                }
                wet_share = share;
            }
            pipeline.position += span;
            done += span;
            if pipeline.position >= HOP_FRAMES {
                pipeline.position = 0;
                pipeline.complete_frame(generation);
            }
        }
        self.dry_weight.skip(frames);
        self.wet_share = wet_share;
        let snr = self.shared.local_snr_db.load();
        self.params
            .report_voice_probability((snr - METER_SNR_FLOOR_DB) / METER_SNR_SPAN_DB);
    }

    fn reset(&mut self) {
        self.dry_delay.iter_mut().for_each(DelayLine::reset);
        self.wet_share = WetShare::FULL;
        if self.synced
            && let Some(pipeline) = self.pipeline.as_mut()
        {
            pipeline.resync(&self.shared);
        }
        self.dry_weight.snap_to_target();
    }

    fn latency_frames(&self) -> usize {
        LATENCY_FRAMES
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fallback_crossfade_is_linear_and_bounded() {
        let mut share = WetShare::FULL;
        let down: Vec<f32> = (0..FALLBACK_CROSSFADE_FRAMES + 10)
            .map(|_| share.next(true))
            .collect();
        assert!(
            down.windows(2)
                .all(|pair| pair[0] - pair[1] <= WetShare::STEP + 1e-6)
        );
        assert!(down[0] > 0.99, "no jump at the start: {}", down[0]);
        assert_eq!(down.last().copied(), Some(0.0));
        let up: Vec<f32> = (0..FALLBACK_CROSSFADE_FRAMES + 10)
            .map(|_| share.next(false))
            .collect();
        assert!(up[0] < 0.01, "no jump back: {}", up[0]);
        assert_eq!(up.last().copied(), Some(1.0));
    }
}
