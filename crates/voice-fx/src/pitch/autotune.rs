//! Scale-aware pitch correction ("auto-tune") on top of the YIN detector and PSOLA.
//!
//! The detected fundamental is mapped to the nearest allowed note of the chosen
//! key and scale; the semitone distance (scaled by `amount`) is smoothed with a
//! one-pole of `speed_ms` and drives the PSOLA pitch ratio. Unvoiced or silent
//! input keeps flowing through the same PSOLA path: the correction is held for
//! a short hangover and then relaxes to a ratio of exactly 1, at which point
//! PSOLA hands over to its own latency-matched neutral path.
//!
//! * **Latency:** the PSOLA delay, 40 ms (1920 frames at 48 kHz), always.
//! * **Stereo:** the detector listens to the mid signal and one PSOLA instance
//!   with shared grain timing processes both channels.
//! * **Hysteresis:** the target note only changes when the pitch is closer to
//!   the new note than to the current one by [`HYSTERESIS_SEMITONES`].

use super::detect::{PitchDetector, PitchEstimate};
use super::psola::Psola;
use super::{period_for, sanitize};
use fs_dsp::envelope::{one_pole, time_constant_coefficient};
use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};

/// Scale ids carried by [`AutoTuneParams::scale`] (rounded to the nearest integer).
pub const SCALE_CHROMATIC: u8 = 0;
/// Major (Ionian) scale.
pub const SCALE_MAJOR: u8 = 1;
/// Natural minor (Aeolian) scale.
pub const SCALE_MINOR: u8 = 2;
/// Major pentatonic scale.
pub const SCALE_PENTATONIC_MAJOR: u8 = 3;
/// Minor pentatonic scale.
pub const SCALE_PENTATONIC_MINOR: u8 = 4;
/// Largest scale id.
pub const SCALE_MAX: u8 = SCALE_PENTATONIC_MINOR;

/// Default key (C).
pub const KEY_DEFAULT: f32 = 0.0;
/// Default scale (major).
pub const SCALE_DEFAULT: f32 = SCALE_MAJOR as f32;
/// Default retune time in milliseconds.
pub const SPEED_DEFAULT_MS: f32 = 30.0;
/// Longest retune time in milliseconds.
pub const SPEED_MAX_MS: f32 = 400.0;
/// Default correction amount.
pub const AMOUNT_DEFAULT: f32 = 1.0;
/// Largest correction applied in either direction, in semitones.
pub const MAX_CORRECTION_SEMITONES: f32 = 6.0;
/// Extra distance a new note must win by before the target note changes.
pub const HYSTERESIS_SEMITONES: f32 = 0.25;

const SEMITONES_PER_OCTAVE: f32 = 12.0;
const NOTES_PER_OCTAVE: i32 = 12;
const REFERENCE_NOTE: f32 = 69.0;
const REFERENCE_HZ: f32 = 440.0;
/// Shortest internal retune time; `speed_ms = 0` still avoids ratio steps shorter than this.
const MIN_SPEED_MS: f32 = 2.0;
const HOLD_SECONDS: f32 = 0.05;
const FORGET_NOTE_SECONDS: f32 = 0.15;
const SETTLED_SEMITONES: f32 = 1.0e-3;
const SEARCH_RADIUS_SEMITONES: i32 = 3;

const fn mask(intervals: &[u8]) -> u16 {
    let mut bits = 0_u16;
    let mut index = 0;
    while index < intervals.len() {
        bits |= 1 << intervals[index];
        index += 1;
    }
    bits
}

const SCALE_MASKS: [u16; 5] = [
    mask(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
    mask(&[0, 2, 4, 5, 7, 9, 11]),
    mask(&[0, 2, 3, 5, 7, 8, 10]),
    mask(&[0, 2, 4, 7, 9]),
    mask(&[0, 3, 5, 7, 10]),
];

/// Shared, lock-free auto-tune controls.
#[derive(Clone)]
pub struct AutoTuneParams {
    /// Tonic pitch class, `0..=11` with C = 0, rounded to an integer.
    pub key: FloatParam,
    /// Scale id `0..=4` (see the `SCALE_*` constants), rounded to an integer.
    pub scale: FloatParam,
    /// Retune time constant in milliseconds, `0..=400`; 0 is a hard snap.
    pub speed_ms: FloatParam,
    /// Fraction of the correction that is applied, `0..=1`.
    pub amount: FloatParam,
}

impl AutoTuneParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            key: FloatParam::new(KEY_DEFAULT, 0.0, 11.0),
            scale: FloatParam::new(SCALE_DEFAULT, 0.0, f32::from(SCALE_MAX)),
            speed_ms: FloatParam::new(SPEED_DEFAULT_MS, 0.0, SPEED_MAX_MS),
            amount: FloatParam::new(AMOUNT_DEFAULT, 0.0, 1.0),
        }
    }
}

impl Default for AutoTuneParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Experimental pitch corrector; prepare off the audio thread.
pub struct AutoTune {
    params: AutoTuneParams,
    detector: Option<PitchDetector>,
    psola: Option<Psola>,
    rate: f32,
    channels: usize,
    scale_mask: u16,
    key: i32,
    current_note: Option<i32>,
    last_estimate: PitchEstimate,
    unvoiced_frames: usize,
    hold_frames: usize,
    forget_frames: usize,
    amount: f32,
    target_offset: f32,
    offset: f32,
    smoothing: f32,
}

impl Default for AutoTune {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoTune {
    /// Creates a corrector with default controls.
    pub fn new() -> Self {
        let mut tuner = Self {
            params: AutoTuneParams::new(),
            detector: None,
            psola: None,
            rate: 48_000.0,
            channels: 1,
            scale_mask: SCALE_MASKS[usize::from(SCALE_MAJOR)],
            key: 0,
            current_note: None,
            last_estimate: PitchEstimate::default(),
            unvoiced_frames: 0,
            hold_frames: 0,
            forget_frames: 0,
            amount: AMOUNT_DEFAULT,
            target_offset: 0.0,
            offset: 0.0,
            smoothing: 0.0,
        };
        tuner.set_rate(48_000.0);
        tuner
    }

    /// Returns an owned handle to the shared lock-free controls.
    pub fn params(&self) -> AutoTuneParams {
        self.params.clone()
    }

    fn set_rate(&mut self, rate: f32) {
        self.rate = rate;
        self.hold_frames = (HOLD_SECONDS * rate) as usize;
        self.forget_frames = (FORGET_NOTE_SECONDS * rate) as usize;
    }

    fn follow_parameters(&mut self) {
        let key = self.params.key.get().round() as i32;
        let scale = self
            .params
            .scale
            .get()
            .round()
            .clamp(0.0, f32::from(SCALE_MAX)) as usize;
        let scale_mask = SCALE_MASKS.get(scale).copied().unwrap_or(SCALE_MASKS[0]);
        if key != self.key || scale_mask != self.scale_mask {
            self.key = key;
            self.scale_mask = scale_mask;
            self.current_note = None;
        }
        self.amount = self.params.amount.get();
        let speed_ms = self.params.speed_ms.get().max(MIN_SPEED_MS);
        self.smoothing = time_constant_coefficient(speed_ms, self.rate);
    }

    fn is_allowed(&self, note: i32) -> bool {
        let degree = (note - self.key).rem_euclid(NOTES_PER_OCTAVE);
        self.scale_mask & (1 << degree) != 0
    }

    /// Nearest allowed note to `pitch` (MIDI), with hysteresis on the previous choice.
    fn choose_note(&mut self, pitch: f32) -> i32 {
        let centre = pitch.round() as i32;
        let mut candidate = centre;
        let mut best = f32::INFINITY;
        for note in centre - SEARCH_RADIUS_SEMITONES..=centre + SEARCH_RADIUS_SEMITONES {
            let distance = (pitch - note as f32).abs();
            if self.is_allowed(note) && distance < best {
                best = distance;
                candidate = note;
            }
        }
        let chosen = match self.current_note {
            Some(current)
                if self.is_allowed(current)
                    && (pitch - current as f32).abs() <= best + HYSTERESIS_SEMITONES =>
            {
                current
            }
            _ => candidate,
        };
        self.current_note = Some(chosen);
        chosen
    }

    fn update_target(&mut self, estimate: PitchEstimate) {
        if estimate == self.last_estimate {
            return;
        }
        self.last_estimate = estimate;
        if estimate.voiced && estimate.frequency_hz > 0.0 {
            self.unvoiced_frames = 0;
            let pitch = REFERENCE_NOTE
                + SEMITONES_PER_OCTAVE * (estimate.frequency_hz / REFERENCE_HZ).log2();
            let note = self.choose_note(pitch);
            self.target_offset = ((note as f32 - pitch) * self.amount)
                .clamp(-MAX_CORRECTION_SEMITONES, MAX_CORRECTION_SEMITONES);
        }
    }

    fn tick_unvoiced(&mut self, estimate: PitchEstimate) {
        if estimate.voiced {
            return;
        }
        self.unvoiced_frames = self.unvoiced_frames.saturating_add(1);
        if self.unvoiced_frames > self.hold_frames {
            self.target_offset = 0.0;
        }
        if self.unvoiced_frames > self.forget_frames {
            self.current_note = None;
        }
    }

    fn next_ratio(&mut self) -> f32 {
        self.offset = one_pole(self.offset, self.target_offset, self.smoothing);
        if (self.offset - self.target_offset).abs() < SETTLED_SEMITONES && self.target_offset == 0.0
        {
            self.offset = 0.0;
        }
        if self.offset == 0.0 {
            1.0
        } else {
            (self.offset / SEMITONES_PER_OCTAVE).exp2()
        }
    }
}

impl Processor for AutoTune {
    fn prepare(&mut self, spec: &ProcessSpec) {
        let rate =
            if spec.sample_rate.is_finite() && (8_000.0..=192_000.0).contains(&spec.sample_rate) {
                spec.sample_rate
            } else {
                48_000.0
            };
        self.set_rate(rate);
        self.channels = spec.channels.clamp(1, 2);
        self.detector = Some(PitchDetector::new(rate));
        self.psola = Some(Psola::new(rate, self.channels));
        self.follow_parameters();
        self.reset_state();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        let (Some(mut detector), Some(mut psola)) = (self.detector.take(), self.psola.take())
        else {
            return;
        };
        self.follow_parameters();
        let (left, right) = buffer.split_stereo_mut();
        for (n, left_sample) in left.iter_mut().enumerate() {
            let left_input = sanitize(*left_sample);
            let right_input = right.get(n).copied().map_or(0.0, sanitize);
            let detector_input = if self.channels == 2 {
                0.5 * (left_input + right_input)
            } else {
                left_input
            };
            let estimate = detector.process_sample(detector_input);
            self.update_target(estimate);
            self.tick_unvoiced(estimate);
            let ratio = self.next_ratio();
            let output = psola.tick(
                [left_input, right_input],
                period_for(estimate, self.rate),
                ratio,
                ratio != 1.0,
            );
            *left_sample = sanitize(output[0]);
            if let Some(right_sample) = right.get_mut(n) {
                *right_sample = sanitize(output[1]);
            }
        }
        self.detector = Some(detector);
        self.psola = Some(psola);
    }

    fn reset(&mut self) {
        if let Some(detector) = &mut self.detector {
            detector.reset();
        }
        if let Some(psola) = &mut self.psola {
            psola.reset();
        }
        self.reset_state();
    }

    fn latency_frames(&self) -> usize {
        self.psola.as_ref().map_or(0, Psola::latency)
    }
}

impl AutoTune {
    fn reset_state(&mut self) {
        self.current_note = None;
        self.last_estimate = PitchEstimate::default();
        self.unvoiced_frames = 0;
        self.target_offset = 0.0;
        self.offset = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tuner(key: f32, scale: u8) -> AutoTune {
        let mut tuner = AutoTune::new();
        tuner.params().key.set(key);
        tuner.params().scale.set(f32::from(scale));
        tuner.follow_parameters();
        tuner
    }

    #[test]
    fn chromatic_picks_the_nearest_semitone() {
        let mut tuner = tuner(0.0, SCALE_CHROMATIC);
        assert_eq!(tuner.choose_note(57.3), 57);
        tuner.current_note = None;
        assert_eq!(tuner.choose_note(57.7), 58);
    }

    #[test]
    fn major_skips_notes_outside_the_scale() {
        let mut tuner = tuner(0.0, SCALE_MAJOR);
        // C#4 (61.0) is out of C major: equidistant neighbours C and D, closer to C at 60.9.
        assert_eq!(tuner.choose_note(60.9), 60);
        tuner.current_note = None;
        assert_eq!(tuner.choose_note(61.2), 62);
    }

    #[test]
    fn key_shifts_the_scale() {
        let mut tuner = tuner(2.0, SCALE_MAJOR);
        // D major contains C# (61) but not C (60).
        assert!(tuner.is_allowed(61));
        assert!(!tuner.is_allowed(60));
        assert_eq!(tuner.choose_note(61.1), 61);
    }

    #[test]
    fn hysteresis_prevents_fluttering_between_neighbours() {
        let mut tuner = tuner(0.0, SCALE_CHROMATIC);
        assert_eq!(tuner.choose_note(57.45), 57);
        assert_eq!(tuner.choose_note(57.55), 57);
        assert_eq!(tuner.choose_note(57.60), 57);
        assert_eq!(tuner.choose_note(57.70), 58);
        assert_eq!(tuner.choose_note(57.45), 58);
    }

    #[test]
    fn pentatonic_scales_have_five_notes() {
        for scale in [SCALE_PENTATONIC_MAJOR, SCALE_PENTATONIC_MINOR] {
            assert_eq!(SCALE_MASKS[usize::from(scale)].count_ones(), 5);
        }
        assert_eq!(SCALE_MASKS[usize::from(SCALE_CHROMATIC)].count_ones(), 12);
    }

    #[test]
    fn correction_is_clamped_and_scaled_by_amount() {
        let mut tuner = tuner(0.0, SCALE_PENTATONIC_MAJOR);
        tuner.params().amount.set(0.5);
        tuner.follow_parameters();
        let estimate = PitchEstimate {
            frequency_hz: 440.0 * 2.0_f32.powf(0.3 / 12.0),
            confidence: 1.0,
            voiced: true,
        };
        tuner.update_target(estimate);
        // A4 is in C pentatonic major; 0.3 semitones sharp, half corrected.
        assert!((tuner.target_offset + 0.15).abs() < 1.0e-3);
    }
}
