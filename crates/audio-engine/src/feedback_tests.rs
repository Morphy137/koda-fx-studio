//! Synthetic-signal tests of the feedback detector.

use super::*;

const RATE: u32 = 48_000;
const BLOCK: usize = 480;

/// Deterministic white noise in `-1..1`.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }
}

/// Runs `signal(time_seconds)` for `seconds` and returns the time of detection, if any.
fn first_detection(seconds: f32, mut signal: impl FnMut(f32) -> f32) -> Option<f32> {
    let mut detector = FeedbackDetector::new(RATE);
    let total = (seconds * RATE as f32) as usize;
    let mut block = Vec::with_capacity(BLOCK);
    for start in (0..total).step_by(BLOCK) {
        block.clear();
        block.extend((start..(start + BLOCK).min(total)).map(|n| signal(n as f32 / RATE as f32)));
        if detector.push(&block) {
            return Some((start + BLOCK) as f32 / RATE as f32);
        }
    }
    None
}

fn db(level: f32) -> f32 {
    10f32.powf(level / 20.0)
}

fn tone(hz: f32, time: f32) -> f32 {
    (std::f32::consts::TAU * hz * time).sin()
}

#[test]
fn a_growing_tone_is_detected_within_two_seconds() {
    let mut noise = Noise(1);
    // 2.5 kHz tone from -60 dBFS climbing 20 dB per second, over a faint noise floor.
    let found = first_detection(3.0, |t| {
        db(-60.0 + 20.0 * t) * tone(2_500.0, t) + db(-70.0) * noise.next()
    });
    let at = found.expect("feedback must be detected");
    assert!(at < 2.0, "detected too late: {at} s");
}

#[test]
fn a_steady_tone_is_not_feedback() {
    assert_eq!(first_detection(6.0, |t| db(-20.0) * tone(1_000.0, t)), None);
}

#[test]
fn speech_like_noise_is_not_feedback() {
    let mut noise = Noise(7);
    let mut low_passed = 0.0;
    let found = first_detection(6.0, |t| {
        // Syllable-rate amplitude modulation of low-passed noise.
        low_passed += 0.2 * (noise.next() - low_passed);
        let syllables = 0.5 + 0.5 * tone(4.0, t);
        db(-18.0) * syllables * low_passed * 3.0
    });
    assert_eq!(found, None);
}

#[test]
fn a_sung_crescendo_with_harmonics_and_vibrato_is_not_feedback() {
    let found = first_detection(4.0, |t| {
        let vibrato = 6.0 * tone(5.5, t);
        let phase = std::f32::consts::TAU * 440.0 * t + vibrato;
        let note: f32 = [1.0, 0.6, 0.4, 0.25]
            .iter()
            .enumerate()
            .map(|(index, amplitude)| amplitude * (phase * (index + 1) as f32).sin())
            .sum();
        db(-40.0 + 6.0 * t) * note
    });
    assert_eq!(found, None);
}

#[test]
fn a_whistle_that_holds_its_level_is_not_feedback() {
    let mut noise = Noise(3);
    let found = first_detection(6.0, |t| {
        db(-25.0) * tone(2_000.0 + 15.0 * tone(1.0, t), t) + db(-60.0) * noise.next()
    });
    assert_eq!(found, None);
}

#[test]
fn reset_clears_the_latched_warning() {
    let mut detector = FeedbackDetector::new(RATE);
    let samples: Vec<f32> = (0..RATE as usize * 3)
        .map(|n| {
            let t = n as f32 / RATE as f32;
            db(-60.0 + 20.0 * t) * tone(2_500.0, t)
        })
        .collect();
    assert!(detector.push(&samples));
    detector.reset();
    assert!(!detector.detected());
}

#[test]
fn the_tap_hands_samples_over_in_order_and_reports_lapping() {
    let tap = FeedbackTap::default();
    let mut cursor = 0;
    let mut out = Vec::new();
    tap.write(&[1.0, 2.0, 3.0]);
    assert!(tap.read_since(&mut cursor, &mut out));
    assert_eq!(out, [1.0, 2.0, 3.0]);
    tap.write(&vec![0.5; TAP_CAPACITY]);
    out.clear();
    assert!(!tap.read_since(&mut cursor, &mut out), "lapped reader");
    assert_eq!(out.len(), TAP_CAPACITY / 2);
}
