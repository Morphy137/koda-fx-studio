//! Pitch and formant shifting.
//!
//! Pitch and formant controls are separate, with bounded grain-local resampling
//! and smoothed parameter changes. Each channel has an independent detector;
//! stereo channels with matching pitch share grain timing. Neutral controls
//! use a latency-matched dry path. While either control is active, unvoiced
//! input takes a noise path that keeps its timing and level (only the formant
//! control changes it), so no pitch-rate buzz is imposed on hiss or breath.
//! The reported 40 ms at 48 kHz is the exact neutral-path delay and the
//! nominal voiced-grain alignment: individual active-path events can move in
//! time as a consequence of pitch-synchronous overlap-add.

pub mod autotune;
pub mod detect;
mod formant;
mod psola;

pub use autotune::{AutoTune, AutoTuneParams};
use detect::{PitchDetector, PitchEstimate};
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;
use psola::Psola;

/// Shared, lock-free pitch and formant controls in semitones (`-12..=12`).
#[derive(Clone)]
pub struct PitchParams {
    /// Requested change in fundamental frequency, default zero.
    pub pitch_semitones: FloatParam,
    /// Requested spectral-envelope change, default zero.
    pub formant_semitones: FloatParam,
}

/// Experimental time-domain pitch/formant processor; prepare off the audio thread.
pub struct PitchFormantShifter {
    params: PitchParams,
    detectors: Option<[PitchDetector; 2]>,
    psola: Option<[Psola; 2]>,
    linked_stereo: Option<Psola>,
    rate: f32,
    pitch_ratio: SmoothedValue,
    formant_ratio: SmoothedValue,
    stereo_link: SmoothedValue,
}
impl Default for PitchFormantShifter {
    fn default() -> Self {
        Self::new()
    }
}
impl PitchFormantShifter {
    /// Creates a processor with neutral pitch and formant controls.
    pub fn new() -> Self {
        Self {
            params: PitchParams {
                pitch_semitones: FloatParam::new(0.0, -12.0, 12.0),
                formant_semitones: FloatParam::new(0.0, -12.0, 12.0),
            },
            detectors: None,
            psola: None,
            linked_stereo: None,
            rate: 48_000.0,
            pitch_ratio: SmoothedValue::new(1.0, 0.025),
            formant_ratio: SmoothedValue::new(1.0, 0.025),
            stereo_link: SmoothedValue::new(0.0, 0.015),
        }
    }
    /// Returns an owned handle to the shared lock-free controls.
    pub fn params(&self) -> PitchParams {
        self.params.clone()
    }
}
impl Processor for PitchFormantShifter {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.rate =
            if spec.sample_rate.is_finite() && (8_000.0..=192_000.0).contains(&spec.sample_rate) {
                spec.sample_rate
            } else {
                48_000.0
            };
        self.detectors = Some(std::array::from_fn(|_| PitchDetector::new(self.rate)));
        self.psola = Some(std::array::from_fn(|_| Psola::new(self.rate, 1)));
        self.linked_stereo = (spec.channels == 2).then(|| Psola::new(self.rate, 2));
        self.stereo_link.set_target(0.0);
        self.stereo_link.prepare(self.rate);
        self.pitch_ratio
            .set_target(2.0_f32.powf(self.params.pitch_semitones.get() / 12.0));
        self.pitch_ratio.prepare(self.rate);
        self.formant_ratio
            .set_target(2.0_f32.powf(self.params.formant_semitones.get() / 12.0));
        self.formant_ratio.prepare(self.rate);
    }
    fn process(&mut self, buffer: &mut AudioBuffer) {
        let (Some(detectors), Some(psola)) = (&mut self.detectors, &mut self.psola) else {
            return;
        };
        let semitones = self.params.pitch_semitones.get();
        let formant_semitones = self.params.formant_semitones.get();
        let requested_active = semitones != 0.0 || formant_semitones != 0.0;
        self.pitch_ratio.set_target(2.0_f32.powf(semitones / 12.0));
        self.formant_ratio
            .set_target(2.0_f32.powf(formant_semitones / 12.0));
        let (left, right) = buffer.split_stereo_mut();
        for (n, left_sample) in left.iter_mut().enumerate() {
            let ratio = self.pitch_ratio.next();
            let formant = self.formant_ratio.next();
            let active = requested_active || effect_active(ratio, formant);
            let left_input = sanitize(*left_sample);
            let left_estimate = detect_if(&mut detectors[0], left_input, active);
            let left_output = shift_sample(
                left_input,
                left_estimate,
                &mut psola[0],
                self.rate,
                ratio,
                formant,
                active,
            );
            if let Some(right_sample) = right.get_mut(n) {
                let right_input = sanitize(*right_sample);
                let right_estimate = detect_if(&mut detectors[1], right_input, active);
                let right_output = shift_sample(
                    right_input,
                    right_estimate,
                    &mut psola[1],
                    self.rate,
                    ratio,
                    formant,
                    active,
                );
                if let Some(linked) = &mut self.linked_stereo {
                    let matched = left_estimate.voiced
                        && right_estimate.voiced
                        && (left_estimate.frequency_hz / right_estimate.frequency_hz - 1.0).abs()
                            < 0.02;
                    self.stereo_link.set_target(if matched { 1.0 } else { 0.0 });
                    let blend = self.stereo_link.next();
                    linked.set_formant_ratio(formant);
                    let shared = linked.tick(
                        [left_input, right_input],
                        period_for(left_estimate, self.rate),
                        ratio,
                        active,
                    );
                    *left_sample = sanitize(left_output + (shared[0] - left_output) * blend);
                    *right_sample = sanitize(right_output + (shared[1] - right_output) * blend);
                } else {
                    *left_sample = left_output;
                    *right_sample = right_output;
                }
            } else {
                *left_sample = left_output;
            }
        }
    }
    fn reset(&mut self) {
        if let Some(detectors) = &mut self.detectors {
            for detector in detectors {
                detector.reset();
            }
        }
        if let Some(psola) = &mut self.psola {
            for channel in psola {
                channel.reset();
            }
        }
        if let Some(linked) = &mut self.linked_stereo {
            linked.reset();
        }
        self.stereo_link.set_target(0.0);
        self.stereo_link.snap_to_target();
        self.pitch_ratio
            .set_target(2.0_f32.powf(self.params.pitch_semitones.get() / 12.0));
        self.pitch_ratio.snap_to_target();
        self.formant_ratio
            .set_target(2.0_f32.powf(self.params.formant_semitones.get() / 12.0));
        self.formant_ratio.snap_to_target();
    }
    fn latency_frames(&self) -> usize {
        self.psola
            .as_ref()
            .map_or(0, |channels| channels[0].latency())
    }
}

/// Pitch analysis is only paid for while the pitch or formant control is in use.
fn detect_if(detector: &mut PitchDetector, sample: f32, active: bool) -> PitchEstimate {
    if active {
        detector.process_sample(sample)
    } else {
        detector.track_sample(sample);
        detector.estimate()
    }
}

fn shift_sample(
    sample: f32,
    estimate: PitchEstimate,
    psola: &mut Psola,
    rate: f32,
    ratio: f32,
    formant: f32,
    active: bool,
) -> f32 {
    psola.set_formant_ratio(formant);
    let output = psola.tick([sample, 0.0], period_for(estimate, rate), ratio, active)[0];
    sanitize(output)
}

fn sanitize(sample: f32) -> f32 {
    if sample.is_finite() && sample.abs() >= 1.0e-15 {
        sample.clamp(-16.0, 16.0)
    } else {
        0.0
    }
}

fn effect_active(ratio: f32, formant: f32) -> bool {
    ratio != 1.0 || formant != 1.0
}

fn period_for(estimate: PitchEstimate, rate: f32) -> f32 {
    if estimate.voiced {
        rate / estimate.frequency_hz
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};

    #[test]
    fn octave_up_doubles_a_voiced_sine_frequency() {
        let mut shifter = PitchFormantShifter::new();
        shifter.params().pitch_semitones.set(12.0);
        let spec = ProcessSpec {
            sample_rate: 48_000.0,
            max_block_frames: 128,
            channels: 1,
        };
        shifter.prepare(&spec);
        let mut buffer = AudioBuffer::for_spec(&spec);
        let mut positive_crossings = 0;
        let mut prev = 0.0;
        for block in 0..200 {
            for (i, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
                *sample =
                    (std::f32::consts::TAU * 200.0 * (block * 128 + i) as f32 / 48_000.0).sin();
            }
            shifter.process(&mut buffer);
            if block > 50 {
                for &sample in buffer.channel(0) {
                    if prev <= 0.0 && sample > 0.0 {
                        positive_crossings += 1;
                    }
                    prev = sample;
                }
            }
        }
        let frequency = positive_crossings as f32 * 48_000.0 / (149.0 * 128.0);
        assert!((frequency - 400.0).abs() < 20.0, "measured {frequency} Hz");
    }
}
