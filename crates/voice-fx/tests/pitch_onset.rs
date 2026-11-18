//! Voiced onsets must not leak the unmodified delayed voice. Unvoiced intervals
//! keep their analysis spacing (see `pitch_unvoiced.rs`) and must keep their
//! level without dropouts.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::pitch::PitchFormantShifter;
use std::f32::consts::TAU;

const RATE: usize = 48_000;
const BLOCK: usize = 113;
const F0: f32 = 160.0;

fn vowel(n: usize) -> f32 {
    let p = TAU * F0 * n as f32 / RATE as f32;
    0.4 * p.sin() + 0.12 * (2.0 * p).sin() + 0.05 * (3.0 * p).sin()
}

fn noise(len: usize) -> Vec<f32> {
    let mut state = 2_u32;
    let mut filtered = 0.0_f32;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let white = (state as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32;
            filtered += 0.2 * (white - filtered);
            0.5 * filtered
        })
        .collect()
}

fn run(input: &[Vec<f32>], pitch: f32) -> (Vec<Vec<f32>>, usize) {
    run_controls(input, pitch, 0.0)
}

fn run_controls(input: &[Vec<f32>], pitch: f32, formant: f32) -> (Vec<Vec<f32>>, usize) {
    let mut processor = PitchFormantShifter::new();
    processor.params().pitch_semitones.set(pitch);
    processor.params().formant_semitones.set(formant);
    processor.prepare(&ProcessSpec {
        sample_rate: RATE as f32,
        max_block_frames: BLOCK,
        channels: input.len(),
    });
    let latency = processor.latency_frames();
    assert_eq!(latency, 1_920, "latency must remain 40 ms at 48 kHz");
    let mut buffer = AudioBuffer::new(input.len(), BLOCK);
    let mut output = vec![Vec::with_capacity(input[0].len()); input.len()];
    for start in (0..input[0].len()).step_by(BLOCK) {
        let end = (start + BLOCK).min(input[0].len());
        buffer.set_frames(end - start);
        for (ch, samples) in input.iter().enumerate() {
            buffer.channel_mut(ch).copy_from_slice(&samples[start..end]);
        }
        processor.process(&mut buffer);
        for (ch, samples) in output.iter_mut().enumerate() {
            samples.extend_from_slice(buffer.channel(ch));
        }
    }
    assert!(
        output.iter().flatten().all(|x| x.is_finite()),
        "non-finite output"
    );
    (output, latency)
}

fn rms(signal: &[f32]) -> f64 {
    (signal.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / signal.len() as f64).sqrt()
}

// Rectangular complex projection: the 80 ms window contains 12.8 input cycles.
// Compare against the identical window of the actual input, not an ideal sine.
fn power_at(signal: &[f32], hz: f32) -> f64 {
    let (re, im) = signal
        .iter()
        .enumerate()
        .fold((0.0, 0.0), |(re, im), (n, &x)| {
            let phase = std::f64::consts::TAU * f64::from(hz) * n as f64 / RATE as f64;
            (
                re + f64::from(x) * phase.cos(),
                im + f64::from(x) * phase.sin(),
            )
        });
    re * re + im * im
}

#[test]
fn onset_original_f0_is_suppressed_for_both_pitch_directions_and_channels() {
    let window = RATE * 80 / 1_000;
    let mut failures = Vec::new();
    for (onset, channels) in [
        (RATE / 100, 1),
        (RATE / 100, 2),
        (RATE / 5, 1),
        (RATE / 5, 2),
    ] {
        let input: Vec<Vec<f32>> = (0..channels)
            .map(|ch| {
                (0..RATE / 2)
                    .map(|n| {
                        if n < onset {
                            0.0
                        } else {
                            vowel(n - onset) * if ch == 0 { 1.0 } else { -0.7 }
                        }
                    })
                    .collect()
            })
            .collect();
        for pitch in [-7.0, 7.0] {
            let (output, latency) = run(&input, pitch);
            for ch in 0..channels {
                let reference = &input[ch][onset..onset + window];
                let actual = &output[ch][onset + latency..onset + latency + window];
                let ratio = power_at(actual, F0) / power_at(reference, F0);
                let level = rms(actual) / rms(reference);
                let first = RATE / 100;
                let difference: Vec<f32> = actual[..first]
                    .iter()
                    .zip(&reference[..first])
                    .map(|(a, b)| a - b)
                    .collect();
                let dry_delta = rms(&difference) / rms(&reference[..first]);
                let first_level = rms(&actual[..first]) / rms(&reference[..first]);
                for ms in [5, 10, 20, 40] {
                    let size = RATE * ms / 1000;
                    let short_ratio =
                        power_at(&actual[..size], F0) / power_at(&reference[..size], F0);
                    let delta: Vec<f32> = actual[..size]
                        .iter()
                        .zip(&reference[..size])
                        .map(|(a, b)| a - b)
                        .collect();
                    eprintln!(
                        "onset first {ms}ms pitch={pitch:+}, ch={ch}: F0 power ratio={short_ratio:.4}, dry_delta={:.4}",
                        rms(&delta) / rms(&reference[..size])
                    );
                }
                eprintln!(
                    "onset pitch={pitch:+}, channels={channels}, ch={ch}: source_f0_power_ratio={ratio:.4}, rms_ratio={level:.4}"
                );
                if ratio >= 0.10
                    || !(0.20..=2.5).contains(&level)
                    || dry_delta < 0.90
                    || !(0.20..=2.5).contains(&first_level)
                {
                    failures.push(format!("pause={onset} frames, pitch={pitch:+}, channels={channels}, ch={ch}, F0 power ratio={ratio:.4}, RMS ratio={level:.4}, first-10ms dry delta={dry_delta:.4}, first-10ms RMS={first_level:.4}"));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "onset failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn noise_burst_keeps_its_level_without_dropouts() {
    let onset = RATE / 5;
    let burst = noise(RATE / 4);
    let mut input = vec![0.0; RATE * 3 / 4];
    input[onset..onset + burst.len()].copy_from_slice(&burst);
    let mut failures = Vec::new();
    for pitch in [-7.0, 7.0] {
        let (output, latency) = run(std::slice::from_ref(&input), pitch);
        // Avoid the first/last 20 ms where a time-warped burst can straddle silence.
        let start = onset + RATE / 50;
        let end = onset + burst.len() - RATE / 50;
        let source = &input[start..end];
        let actual = &output[0][start + latency..end + latency];
        let ref_rms = rms(source);
        let level = rms(actual) / ref_rms;
        let min_window = actual
            .as_chunks::<{ RATE / 200 }>()
            .0
            .iter()
            .map(|chunk| rms(chunk))
            .fold(f64::INFINITY, f64::min)
            / ref_rms;
        eprintln!("noise pitch={pitch:+}: rms_ratio={level:.4}, min_5ms_rms_ratio={min_window:.4}");
        // +-1 dB, and no 5 ms window below half the burst's level.
        if !(0.89..=1.12).contains(&level) || min_window < 0.5 {
            failures.push(format!(
                "pitch={pitch:+}: rms_ratio={level:.4} (0.89..=1.12), min_5ms={min_window:.4} (>=0.5)"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "noise failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn returning_to_neutral_settles_on_exact_delayed_input() {
    let mut processor = PitchFormantShifter::new();
    let params = processor.params();
    params.pitch_semitones.set(7.0);
    processor.prepare(&ProcessSpec {
        sample_rate: RATE as f32,
        max_block_frames: BLOCK,
        channels: 1,
    });
    let mut buffer = AudioBuffer::new(1, BLOCK);
    let latency = processor.latency_frames();
    for block in 0..500 {
        if block == 200 {
            params.pitch_semitones.set(0.0);
        }
        for (i, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = vowel(block * BLOCK + i);
        }
        processor.process(&mut buffer);
        if block >= 250 {
            for (i, &actual) in buffer.channel(0).iter().enumerate() {
                let expected = vowel(block * BLOCK + i - latency);
                assert_eq!(actual, expected, "block={block}, sample={i}");
            }
        }
    }
}

#[test]
fn activation_during_steady_voice_has_bounded_step() {
    const ACTIVATE_BLOCK: usize = 200;
    let mut processor = PitchFormantShifter::new();
    processor.prepare(&ProcessSpec {
        sample_rate: RATE as f32,
        max_block_frames: BLOCK,
        channels: 1,
    });
    let mut buffer = AudioBuffer::new(1, BLOCK);
    let params = processor.params();
    let mut input = Vec::new();
    let mut output = Vec::new();
    for block in 0..400 {
        if block == ACTIVATE_BLOCK {
            params.pitch_semitones.set(7.0);
        }
        for (i, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = vowel(block * BLOCK + i);
        }
        input.extend_from_slice(buffer.channel(0));
        processor.process(&mut buffer);
        output.extend_from_slice(buffer.channel(0));
    }
    let start = ACTIVATE_BLOCK * BLOCK;
    let interval = &output[start - 1..start + RATE / 20];
    let max_step = interval
        .windows(2)
        .map(|x| (x[1] - x[0]).abs())
        .fold(0.0_f32, f32::max);
    let first = &output[start..start + RATE / 50];
    let reference = &input
        [start - processor.latency_frames()..start - processor.latency_frames() + first.len()];
    let ratio = power_at(first, F0) / power_at(reference, F0);
    eprintln!("activation pitch=+7: max_step={max_step}, first-20ms F0 power ratio={ratio}");
    assert!(max_step < 0.10, "activation step: {max_step}");
    assert!(rms(first) > 0.05, "activation produced silence");
}

#[test]
fn low_fundamental_onset_reports_short_and_long_window_energy() {
    let onset = RATE / 5;
    let frequency = 60.0_f32;
    let input: Vec<f32> = (0..RATE / 2)
        .map(|n| {
            if n < onset {
                0.0
            } else {
                let phase = TAU * frequency * (n - onset) as f32 / RATE as f32;
                0.4 * phase.sin() + 0.12 * (2.0 * phase).sin() + 0.05 * (3.0 * phase).sin()
            }
        })
        .collect();
    for pitch in [-7.0, 7.0] {
        let (output, latency) = run(std::slice::from_ref(&input), pitch);
        let mut ratios = [0.0; 2];
        for (slot, ms) in ratios.iter_mut().zip([10, 80]) {
            let len = RATE * ms / 1000;
            *slot = power_at(
                &output[0][onset + latency..onset + latency + len],
                frequency,
            ) / power_at(&input[onset..onset + len], frequency);
        }
        eprintln!("60 Hz pitch={pitch:+}: original-frequency power ratio at 10/80 ms = {ratios:?}");
        assert!(ratios[1] < 0.10, "pitch={pitch}, ratios={ratios:?}");
    }
}

#[test]
fn tiny_nonzero_controls_keep_unvoiced_audio_intact() {
    let input = noise(RATE / 2);
    for (pitch, formant) in [(0.001, 0.0), (0.0, 0.001), (1.0e-10, 0.0), (0.0, 1.0e-10)] {
        let (output, latency) = run_controls(std::slice::from_ref(&input), pitch, formant);
        let actual = &output[0][latency + RATE / 10..];
        let source = &input[RATE / 10..RATE / 10 + actual.len()];
        // The waveform may differ slightly (resampler pass band, one-sample
        // grain offsets); the level and continuity must not.
        let level_db = 20.0 * (rms(actual) / rms(source)).log10();
        let min_window = actual
            .as_chunks::<{ RATE / 200 }>()
            .0
            .iter()
            .map(|chunk| rms(chunk))
            .fold(f64::INFINITY, f64::min)
            / rms(source);
        assert!(
            level_db.abs() < 0.5 && min_window > 0.5,
            "pitch={pitch}, formant={formant}: level {level_db:+.2} dB, quietest 5 ms {min_window:.3}"
        );
    }
}

#[test]
fn voiced_noise_voiced_transitions_have_bounded_steps_and_no_gaps() {
    let segment = RATE / 4;
    let unvoiced = noise(segment * 3 + RATE / 10);
    let mut input = vec![0.0; segment * 3 + RATE / 10];
    let fade = RATE / 200;
    for (n, sample) in input.iter_mut().enumerate() {
        let voiced = vowel(n);
        let unvoiced = unvoiced[n];
        *sample = if n < segment - fade {
            voiced
        } else if n < segment {
            let mix = (n - (segment - fade)) as f32 / fade as f32;
            voiced * (1.0 - mix) + unvoiced * mix
        } else if n < 2 * segment - fade {
            unvoiced
        } else if n < 2 * segment {
            let mix = (n - (2 * segment - fade)) as f32 / fade as f32;
            unvoiced * (1.0 - mix) + voiced * mix
        } else {
            voiced
        };
    }
    let mut failures = Vec::new();
    for pitch in [-7.0, 7.0] {
        let (output, latency) = run(std::slice::from_ref(&input), pitch);
        for transition in [segment, 2 * segment] {
            let center = transition + latency;
            let interval = &output[0][center - RATE / 25..center + RATE / 25];
            let max_step = interval
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .fold(0.0_f32, f32::max);
            let min_window = interval
                .as_chunks::<{ RATE / 200 }>()
                .0
                .iter()
                .map(|chunk| rms(chunk))
                .fold(f64::INFINITY, f64::min);
            eprintln!(
                "transition pitch={pitch:+}, frame={transition}: max_step={max_step:.4}, min_5ms_rms={min_window:.4}"
            );
            if max_step >= 0.25 || min_window < 0.01 {
                failures.push(format!("pitch={pitch:+}, transition={transition}, max_step={max_step:.4} (<0.25), min_5ms_rms={min_window:.4} (>=0.01)"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "transition failures:\n{}",
        failures.join("\n")
    );
}
