//! Black-box acceptance tests for the pitch/formant processor.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::pitch::PitchFormantShifter;
use std::f32::consts::TAU;

const RATE: f32 = 48_000.0;
const BLOCK: usize = 480;

fn run(input: &[f32], pitch: f32, formant: f32) -> (Vec<f32>, usize) {
    let mut shifter = PitchFormantShifter::new();
    let params = shifter.params();
    params.pitch_semitones.set(pitch);
    params.formant_semitones.set(formant);
    shifter.prepare(&ProcessSpec {
        sample_rate: RATE,
        max_block_frames: BLOCK,
        channels: 1,
    });
    let latency = shifter.latency_frames();
    let mut buffer = AudioBuffer::new(1, BLOCK);
    let mut output = Vec::with_capacity(input.len());
    for chunk in input.chunks(BLOCK) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        shifter.process(&mut buffer);
        output.extend_from_slice(buffer.channel(0));
    }
    (output, latency)
}

fn harmonic(frames: usize, hz: f32) -> Vec<f32> {
    (0..frames)
        .map(|n| {
            let phase = TAU * hz * n as f32 / RATE;
            0.45 * phase.sin() + 0.12 * (2.0 * phase).sin() + 0.05 * (3.0 * phase).sin()
        })
        .collect()
}

fn fundamental(samples: &[f32]) -> f32 {
    // YIN-style cumulative mean normalized difference, independently implemented
    // in the test. Search all periods, not just the expected period or crossings.
    // Decimation is safe for these band-limited synthetic pitch fixtures.
    const DECIMATION: usize = 4;
    const WINDOW: usize = 2_048;
    const MAX_LAG: usize = 420; // Includes a 60 Hz input shifted down to 30 Hz.
    assert!(samples.len() >= (WINDOW + MAX_LAG) * DECIMATION);
    assert!(samples.iter().all(|x| x.is_finite()), "non-finite output");
    let x: Vec<f64> = samples
        .iter()
        .step_by(DECIMATION)
        .map(|&x| f64::from(x))
        .collect();
    let energy = x[..WINDOW].iter().map(|v| v * v).sum::<f64>() / WINDOW as f64;
    assert!(energy > 1.0e-8, "silent output cannot have an F0");
    let mut difference = vec![0.0_f64; MAX_LAG + 1];
    let mut sum = 0.0;
    for lag in 1..=MAX_LAG {
        let d = (0..WINDOW)
            .map(|i| (x[i] - x[i + lag]).powi(2))
            .sum::<f64>();
        sum += d;
        difference[lag] = if sum > 0.0 { d * lag as f64 / sum } else { 1.0 };
    }
    let mut lag = (8..MAX_LAG)
        .find(|&i| difference[i] < 0.15 && difference[i] <= difference[i + 1])
        .expect("no reliable periodic fundamental");
    while lag + 1 < MAX_LAG && difference[lag + 1] < difference[lag] {
        lag += 1;
    }
    let (a, b, c) = (difference[lag - 1], difference[lag], difference[lag + 1]);
    let curvature = a - 2.0 * b + c;
    let offset = if curvature.abs() > 1.0e-12 {
        0.5 * (a - c) / curvature
    } else {
        0.0
    };
    RATE / DECIMATION as f32 / (lag as f32 + offset as f32)
}

#[test]
fn f0_oracle_rejects_octave_confusion_and_detects_missing_fundamental() {
    for hz in [60.0, 100.0, 160.0, 240.0, 500.0] {
        for amplitudes in [[1.0, 0.0, 0.0], [0.15, 1.0, 0.3], [0.0, 1.0, 0.7]] {
            let input: Vec<f32> = (0..12_000)
                .map(|n| {
                    let phase = TAU * hz * n as f32 / RATE;
                    amplitudes[0] * phase.sin()
                        + amplitudes[1] * (2.0 * phase).sin()
                        + amplitudes[2] * (3.0 * phase).sin()
                })
                .collect();
            let measured = fundamental(&input);
            assert!(
                (measured / hz - 1.0).abs() < 0.01,
                "input={hz}, amplitudes={amplitudes:?}, measured={measured}"
            );
            assert!(
                (measured / (2.0 * hz) - 1.0).abs() > 0.2,
                "octave error accepted"
            );
        }
    }
}

#[test]
fn pitch_shifts_fundamental_within_tolerance() {
    for hz in [60.0_f32, 100.0, 160.0, 240.0, 500.0] {
        let input = harmonic(96_000, hz);
        for semitones in [-12.0_f32, -5.0, 0.0, 5.0, 12.0] {
            let (output, _) = run(&input, semitones, 0.0);
            let expected = hz * 2.0_f32.powf(semitones / 12.0);
            for window in output[48_000..].as_chunks::<12_000>().0 {
                let measured = fundamental(window);
                let error = (measured / expected - 1.0).abs();
                assert!(
                    error <= 0.015,
                    "input={hz}, pitch={semitones}: got {measured} Hz, expected {expected} Hz (error {error})"
                );
            }
        }
    }
}

// A voiced harmonic comb with a known broad, independently measurable
// spectral-envelope peak near 1200 Hz. A strong first harmonic supports F0.
fn formant_fixture() -> Vec<f32> {
    (0..96_000)
        .map(|n| {
            let phase = TAU * 120.0 * n as f32 / RATE;
            0.1 * phase.sin()
                + (2..=30)
                    .map(|h| {
                        let frequency = 120.0 * h as f32;
                        let envelope = (-0.5 * ((frequency - 1_200.0) / 180.0).powi(2)).exp();
                        0.08 * envelope * (phase * h as f32).sin()
                    })
                    .sum::<f32>()
        })
        .collect()
}

fn envelope_peak(signal: &[f32], f0: f32) -> f32 {
    // Measure spectral amplitudes at the *measured output* harmonics, rather
    // than at the input's F0. Exclude the specially boosted first harmonic.
    let (peak, energy) = (2..=80)
        .map(|h| h as f32 * f0)
        .filter(|hz| (400.0..=3_000.0).contains(hz))
        .map(|hz| {
            let (real, imag) =
                signal
                    .iter()
                    .enumerate()
                    .fold((0.0_f64, 0.0_f64), |(real, imag), (n, &sample)| {
                        let phase =
                            std::f64::consts::TAU * f64::from(hz) * n as f64 / f64::from(RATE);
                        let window = 0.5
                            - 0.5 * (std::f64::consts::TAU * n as f64 / signal.len() as f64).cos();
                        (
                            real + window * f64::from(sample) * phase.cos(),
                            imag + window * f64::from(sample) * phase.sin(),
                        )
                    });
            (hz, real * real + imag * imag)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .expect("nonempty spectrum");
    assert!(energy > 1.0, "spectral envelope has insufficient energy");
    peak
}

#[test]
fn formant_fixture_has_known_f0_and_envelope() {
    let input = formant_fixture();
    let f0 = fundamental(&input[48_000..60_000]);
    let peak = envelope_peak(&input[48_000..60_000], f0);
    assert!((f0 / 120.0 - 1.0).abs() < 0.01, "fixture f0={f0}");
    assert!((peak / 1_200.0 - 1.0).abs() < 0.05, "fixture peak={peak}");
}

#[test]
fn pitch_and_formant_controls_are_independent() {
    let input = formant_fixture();
    for pitch in [-12.0_f32, -5.0, 0.0, 5.0, 12.0] {
        for formant in [-12.0_f32, -6.0, 0.0, 6.0, 12.0] {
            let (output, _) = run(&input, pitch, formant);
            let tail = &output[48_000..60_000];
            let f0 = fundamental(tail);
            let expected_f0 = 120.0 * 2.0_f32.powf(pitch / 12.0);
            assert!(
                (f0 / expected_f0 - 1.0).abs() < 0.015,
                "pitch={pitch}, formant={formant}, f0={f0}, expected={expected_f0}"
            );
            let peak = envelope_peak(tail, f0);
            let expected_peak = 1_200.0 * 2.0_f32.powf(formant / 12.0);
            // The voiced spectrum has energy only at integer F0 harmonics;
            // its nearest measurable bin can be half an F0 from the envelope
            // center even when the envelope is exact.
            let resolution = (expected_peak * 0.18).max(0.55 * f0);
            assert!(
                (peak - expected_peak).abs() < resolution,
                "pitch={pitch}, formant={formant}, peak={peak}, expected={expected_peak}"
            );
        }
    }
}

/// Prints how far pitch and the spectral envelope actually move across the
/// whole control range, in semitones, for the fixture's 1200 Hz envelope peak.
/// The envelope is sampled at output harmonics, so its resolution is about
/// half an output F0.
#[test]
#[ignore = "measurement; run explicitly in release mode"]
fn print_pitch_and_formant_reach() {
    let input = formant_fixture();
    for pitch in [-12.0_f32, -7.0, 0.0, 7.0, 12.0] {
        let mut row = String::new();
        for formant in [-12.0_f32, -9.0, -6.0, -3.0, 0.0, 3.0, 6.0, 9.0, 12.0] {
            let (output, _) = run(&input, pitch, formant);
            let tail = &output[48_000..60_000];
            let f0 = fundamental(tail);
            let peak = envelope_peak(tail, f0);
            row.push_str(&format!(
                " f{formant:+}: F0 {:+.2} st, envelope {:+.2} st;",
                12.0 * (f0 / 120.0).log2(),
                12.0 * (peak / 1_200.0).log2()
            ));
        }
        eprintln!("pitch {pitch:+}:{row}");
    }
}

#[test]
fn formant_extremes_preserve_pure_tone_fundamental() {
    for hz in [80.0_f32, 120.0, 220.0] {
        let input: Vec<f32> = (0..96_000)
            .map(|n| 0.5 * (TAU * hz * n as f32 / RATE).sin())
            .collect();
        for formant in [-12.0_f32, 12.0] {
            let (output, _) = run(&input, 0.0, formant);
            let f0 = fundamental(&output[48_000..60_000]);
            assert!(
                (f0 / hz - 1.0).abs() < 0.015,
                "input={hz}, formant={formant}, f0={f0}"
            );
        }
    }
}

#[test]
fn low_voice_and_opposite_extreme_controls_keep_requested_pitch() {
    let input = harmonic(96_000, 60.0);
    let (output, _) = run(&input, -12.0, 12.0);
    for window in output[48_000..].as_chunks::<12_000>().0 {
        let f0 = fundamental(window);
        assert!((f0 / 30.0 - 1.0).abs() < 0.015, "f0={f0}");
    }
    let mut current = 0_usize;
    let mut longest = 0_usize;
    for &sample in &output[48_000..] {
        if sample.abs() < 1.0e-6 {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    assert!(longest < 100, "silent run {longest} frames");
}

#[test]
fn zero_shift_is_transparent_and_impulse_matches_latency() {
    let input = harmonic(12_000, 173.0);
    let (output, latency) = run(&input, 0.0, 0.0);
    assert!(latency <= 1_920, "latency {latency} exceeds 40ms");
    let error = output[latency..]
        .iter()
        .zip(&input)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    eprintln!("zero-shift max absolute error: {error}");
    assert!(error < 1.0e-5, "max error {error}");
    let mut impulse = vec![0.0; 8_000];
    impulse[0] = 1.0;
    let (out, impulse_latency) = run(&impulse, 0.0, 0.0);
    assert_eq!(out.iter().position(|&x| x != 0.0), Some(impulse_latency));
    assert_eq!(out[impulse_latency], 1.0);
}

#[test]
fn stereo_zero_shift_preserves_both_distinct_channels() {
    let left = harmonic(8_000, 173.0);
    let right = harmonic(8_000, 257.0);
    let mut shifter = PitchFormantShifter::new();
    shifter.prepare(&ProcessSpec {
        sample_rate: RATE,
        max_block_frames: BLOCK,
        channels: 2,
    });
    let latency = shifter.latency_frames();
    let mut buffer = AudioBuffer::new(2, BLOCK);
    let mut output = [Vec::new(), Vec::new()];
    for start in (0..left.len()).step_by(BLOCK) {
        let end = (start + BLOCK).min(left.len());
        buffer.set_frames(end - start);
        buffer.channel_mut(0).copy_from_slice(&left[start..end]);
        buffer.channel_mut(1).copy_from_slice(&right[start..end]);
        shifter.process(&mut buffer);
        output[0].extend_from_slice(buffer.channel(0));
        output[1].extend_from_slice(buffer.channel(1));
    }
    for (actual, expected) in output.iter().zip([&left, &right]) {
        let error = actual[latency..]
            .iter()
            .zip(expected.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(error < 1.0e-5, "stereo error {error}");
    }
}

#[test]
fn active_stereo_preserves_distinct_nonzero_channels() {
    let left = harmonic(96_000, 160.0);
    // Different gain and polarity make channel swaps or silent output observable.
    let right: Vec<f32> = left.iter().map(|x| -0.5 * x).collect();
    let mut shifter = PitchFormantShifter::new();
    shifter.params().pitch_semitones.set(5.0);
    shifter.prepare(&ProcessSpec {
        sample_rate: RATE,
        max_block_frames: BLOCK,
        channels: 2,
    });
    let mut buffer = AudioBuffer::new(2, BLOCK);
    let mut output = [Vec::new(), Vec::new()];
    for start in (0..left.len()).step_by(BLOCK) {
        let end = (start + BLOCK).min(left.len());
        buffer.set_frames(end - start);
        buffer.channel_mut(0).copy_from_slice(&left[start..end]);
        buffer.channel_mut(1).copy_from_slice(&right[start..end]);
        shifter.process(&mut buffer);
        for (ch, dst) in output.iter_mut().enumerate() {
            dst.extend_from_slice(buffer.channel(ch));
        }
    }
    let expected = 160.0 * 2.0_f32.powf(5.0 / 12.0);
    for (ch, signal) in output.iter().enumerate() {
        let f0 = fundamental(&signal[48_000..60_000]);
        assert!(
            (f0 / expected - 1.0).abs() < 0.015,
            "channel={ch}, f0={f0}, expected={expected}"
        );
    }
    let error = output[0][48_000..]
        .iter()
        .zip(&output[1][48_000..])
        .map(|(l, r)| (r + 0.5 * l).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        error < 1.0e-4,
        "active stereo polarity/gain mismatch: {error}"
    );
}

#[test]
fn changing_pitch_and_voiced_unvoiced_transitions_recover() {
    let voiced = harmonic(48_000, 160.0);
    let mut state = 2_u32;
    let noise: Vec<f32> = (0..48_000)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32 * 0.2
        })
        .collect();
    let mut shifter = PitchFormantShifter::new();
    shifter.prepare(&ProcessSpec {
        sample_rate: RATE,
        max_block_frames: BLOCK,
        channels: 1,
    });
    let latency = shifter.latency_frames();
    let mut buffer = AudioBuffer::new(1, BLOCK);
    let mut output = Vec::new();
    // Change controls on the same instance; no reset between voiced/noise segments.
    for (signal, semitones) in [
        (&voiced, 5.0),
        (&voiced, -5.0),
        (&noise, -5.0),
        (&voiced, 5.0),
    ] {
        shifter.params().pitch_semitones.set(semitones);
        for chunk in signal.chunks(BLOCK) {
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            shifter.process(&mut buffer);
            output.extend_from_slice(buffer.channel(0));
        }
    }
    for (segment, semitones) in [(0, 5.0_f32), (1, -5.0), (3, 5.0)] {
        let start = segment * 48_000 + 30_000;
        let f0 = fundamental(&output[start..start + 12_000]);
        let expected = 160.0 * 2.0_f32.powf(semitones / 12.0);
        assert!(
            (f0 / expected - 1.0).abs() < 0.015,
            "segment={segment}, f0={f0}, expected={expected}"
        );
    }
    // Unvoiced sound keeps the analysis spacing (see `pitch_unvoiced.rs`),
    // so after the transition the noise must come back at its own level.
    let start = 2 * 48_000 + 24_000;
    let actual = &output[start + latency..3 * 48_000];
    let source = &noise[24_000..24_000 + actual.len()];
    let power: f64 = source.iter().map(|&x| f64::from(x).powi(2)).sum();
    let output_power: f64 = actual.iter().map(|&x| f64::from(x).powi(2)).sum();
    let level_db = 10.0 * (output_power / power).log10();
    assert!(
        level_db.abs() < 1.0,
        "unvoiced level after a voiced segment: {level_db:+.2} dB"
    );
}

// Noise is not pitch-shifted (no periodicity may be imposed on it), but it must
// pass through the active path at its own level, without dropouts.
#[test]
fn unvoiced_noise_keeps_its_level_at_extreme_pitch() {
    let mut state = 2_u32;
    let input: Vec<f32> = (0..48_000)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32 * 0.2
        })
        .collect();
    for pitch in [-12.0, 12.0] {
        let (output, latency) = run(&input, pitch, 0.0);
        let actual = &output[latency + 12_000..];
        let source = &input[12_000..12_000 + actual.len()];
        let source_power: f64 = source.iter().map(|&x| f64::from(x).powi(2)).sum();
        let output_power: f64 = actual.iter().map(|&x| f64::from(x).powi(2)).sum();
        let level_db = 10.0 * (output_power / source_power).log10();
        assert!(
            level_db.abs() < 1.0,
            "pitch {pitch}, noise level {level_db:+.2} dB"
        );
    }
}

#[test]
#[ignore = "synthetic metrics; run explicitly in release mode"]
fn print_synthetic_artifact_metrics() {
    let input = harmonic(96_000, 160.0);
    for pitch in [-12.0, -8.0, -5.0, -2.0, 0.0, 2.0, 5.0, 8.0, 12.0] {
        let (output, _) = run(&input, pitch, 0.0);
        let tail = &output[48_000..];
        let mean = tail.iter().map(|&x| f64::from(x)).sum::<f64>() / tail.len() as f64;
        let rms =
            (tail.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / tail.len() as f64).sqrt();
        let max_step = tail
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0_f32, f32::max);
        let mut longest = 0_usize;
        let mut current = 0_usize;
        for &sample in tail {
            if sample.abs() < 1.0e-6 {
                current += 1;
                longest = longest.max(current);
            } else {
                current = 0;
            }
        }
        eprintln!(
            "pitch={pitch:+}: mean={mean:.6}, rms={rms:.6}, max_step={max_step:.6}, longest_near_zero={longest} frames"
        );
    }
}

#[test]
fn extreme_controls_and_inputs_are_finite() {
    for pitch in [-12.0, 12.0] {
        for formant in [-12.0, 12.0] {
            let mut state = 1_u32;
            let noise: Vec<f32> = (0..12_000)
                .map(|_| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (state as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32
                })
                .collect();
            let signals = [vec![0.0; 12_000], vec![1.0; 12_000], noise, {
                let mut impulse = vec![0.0; 12_000];
                impulse[100] = 1.0;
                impulse
            }];
            for signal in signals {
                let (output, _) = run(&signal, pitch, formant);
                assert!(
                    output
                        .iter()
                        .all(|x| x.is_finite() && (*x == 0.0 || x.is_normal())),
                    "pitch={pitch}, formant={formant}"
                );
            }
        }
    }
}
