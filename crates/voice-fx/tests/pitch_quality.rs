//! Quality probes on synthetic vowels. The simple vowel is a printed baseline;
//! the challenging vowel is a regression test with limits. Neither measures
//! perceived quality. The simple probe uses nominal F0; the challenging probe
//! tracks local F0.
//! Both residuals include leakage and modulation, not just audible artifacts.
//! Run with `cargo test -p fs-voice-fx --test pitch_quality --release -- --nocapture`.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::pitch::PitchFormantShifter;
use std::f64::consts::{PI, TAU};

const RATE: usize = 48_000;
const BLOCK: usize = 480;
const FFT: usize = 4096;

// Impulse train with deterministic vibrato and faster jitter, through parallel
// damped two-pole resonators. It is vowel-like, not a physiological voice model.
fn vowel(f0: f64) -> Vec<f32> {
    let mut phase = 0.0;
    let mut states = [(0.0_f64, 0.0_f64); 3];
    let resonators = [(700.0_f64, 90.0_f64), (1200.0, 130.0), (2500.0, 200.0)];
    let mut result = Vec::with_capacity(RATE * 2);
    for n in 0..RATE * 2 {
        let t = n as f64 / RATE as f64;
        let frequency = f0
            * (1.0
                + 0.005 * (TAU * 5.0 * t).sin()
                + 0.002 * (TAU * 17.0 * t).sin()
                + 0.001 * (TAU * 31.0 * t).sin());
        phase += frequency / RATE as f64;
        let pulse = if phase >= 1.0 {
            phase -= 1.0;
            1.0
        } else {
            0.0
        };
        let mut sample = 0.0;
        for (i, &(hz, bandwidth)) in resonators.iter().enumerate() {
            let radius = (-PI * bandwidth / RATE as f64).exp();
            let y = pulse + 2.0 * radius * (TAU * hz / RATE as f64).cos() * states[i].0
                - radius * radius * states[i].1;
            states[i] = (y, states[i].0);
            sample += y * [1.0, 0.65, 0.3][i];
        }
        result.push(sample as f32);
    }
    let peak = result.iter().fold(0.0_f32, |a, &b| a.max(b.abs()));
    for x in &mut result {
        *x *= 0.5 / peak;
    }
    result
}

fn process(input: &[f32], pitch: f32, formant: f32) -> (Vec<f32>, usize) {
    let mut p = PitchFormantShifter::new();
    p.params().pitch_semitones.set(pitch);
    p.params().formant_semitones.set(formant);
    p.prepare(&ProcessSpec {
        sample_rate: RATE as f32,
        max_block_frames: BLOCK,
        channels: 1,
    });
    let latency = p.latency_frames();
    let mut buffer = AudioBuffer::new(1, BLOCK);
    let mut output = Vec::with_capacity(input.len());
    for chunk in input.chunks(BLOCK) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        p.process(&mut buffer);
        output.extend_from_slice(buffer.channel(0));
    }
    (output, latency)
}

// Iterative radix-2 FFT (diagnostic only; no production dependency).
fn fft(data: &mut [(f64, f64)]) {
    let n = data.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            data.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -TAU / len as f64;
        let (wr, wi) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(len) {
            let (mut r, mut im) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (ar, ai) = data[start + k];
                let (br, bi) = data[start + k + len / 2];
                let (tr, ti) = (r * br - im * bi, r * bi + im * br);
                data[start + k] = (ar + tr, ai + ti);
                data[start + k + len / 2] = (ar - tr, ai - ti);
                (r, im) = (r * wr - im * wi, r * wi + im * wr);
            }
        }
        len *= 2;
    }
}

// Fraction of 100-8000 Hz Hann-windowed spectral energy outside ±2 FFT
// bins around nominal shifted harmonics. Includes leakage, jitter and pitch
// error: it is an inharmonic-energy proxy, not a separation of artifacts.
fn spectral_residual(samples: &[f32], target: f64) -> f64 {
    let mut outside = 0.0;
    let mut total = 0.0;
    for chunk in samples.as_chunks::<FFT>().0 {
        let mut spectrum: Vec<_> = chunk
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                (
                    f64::from(x) * (0.5 - 0.5 * (TAU * i as f64 / FFT as f64).cos()),
                    0.0,
                )
            })
            .collect();
        fft(&mut spectrum);
        for (i, &(re, im)) in spectrum.iter().enumerate().take(FFT / 2) {
            let hz = i as f64 * RATE as f64 / FFT as f64;
            if !(100.0..=8000.0).contains(&hz) {
                continue;
            }
            let power = re * re + im * im;
            total += power;
            let nearest = (hz / target).round();
            if nearest < 1.0 || (hz - nearest * target).abs() > 2.0 * RATE as f64 / FFT as f64 {
                outside += power;
            }
        }
    }
    assert!(
        total > 1e-12 && total.is_finite(),
        "silent/nonfinite spectrum"
    );
    outside / total
}

// Two nominal pitch periods, sampled every 1 ms. The frequency is the
// requested F0, not an output F0 estimate; modulation and pitch error affect
// both this envelope and the nominal-harmonic spectral residual below.
#[derive(Debug)]
struct Envelope {
    rms: f64,
    ripple_db: f64,
    rms_deviation_db: f64,
    dips: usize,
    dropouts: usize,
}

fn envelope(samples: &[f32], nominal_f0: f64) -> Envelope {
    let size = (2.0 * RATE as f64 / nominal_f0).round() as usize;
    let values: Vec<f64> = samples
        .windows(size)
        .step_by(RATE / 1000)
        .map(|w| (w.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / w.len() as f64).sqrt())
        .collect();
    assert!(!values.is_empty() && values.iter().all(|x| x.is_finite()));
    let mut sorted = values.clone();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
    assert!(median > 1e-8, "silent envelope");
    let count_events = |threshold: f64| {
        let mut events = 0;
        let mut active = false;
        for &value in &values {
            let below = value < median * 10.0_f64.powf(threshold / 20.0);
            if below && !active {
                events += 1;
            }
            active = below;
        }
        events
    };
    Envelope {
        rms: (samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / samples.len() as f64)
            .sqrt(),
        ripple_db: 20.0 * (sorted[sorted.len() - 1] / sorted[0].max(1e-15)).log10(),
        rms_deviation_db: (values
            .iter()
            .map(|value| (20.0 * (value / median).log10()).powi(2))
            .sum::<f64>()
            / values.len() as f64)
            .sqrt(),
        dips: count_events(-3.0),
        dropouts: count_events(-6.0),
    }
}

#[test]
fn metric_oracles_reject_known_artifacts() {
    let sine: Vec<f32> = (0..FFT * 2)
        .map(|n| (TAU * 375.0 * n as f64 / RATE as f64).sin() as f32)
        .collect();
    assert!(spectral_residual(&sine, 125.0) < 1e-6);
    assert!(spectral_residual(&sine, 160.0) > 0.9);
    let mut short_dip = vec![1.0; RATE];
    short_dip[20_000..21_920].fill(0.4);
    let m = envelope(&short_dip, 160.0);
    assert!(m.ripple_db > 6.0 && m.dips == 1 && m.dropouts == 1, "{m:?}");
    let mut mild_dip = vec![1.0; RATE];
    mild_dip[20_000..21_920].fill(0.65);
    let m = envelope(&mild_dip, 160.0);
    assert_eq!((m.dips, m.dropouts), (1, 0));
    let steady = envelope(&vec![1.0; RATE], 160.0);
    assert_eq!(
        (steady.ripple_db, steady.dips, steady.dropouts),
        (0.0, 0, 0)
    );
    // Same 40 ms dip is completely visible even for the lowest tested F0.
    assert_eq!(envelope(&short_dip, 60.0).dropouts, 1);
}

#[test]
fn synthetic_vowel_pitch_quality_baseline() {
    println!(
        "f0,pitch_st,formant_st,latency_frames,input_rms,output_rms,level_change_db,ripple_db,envelope_rms_deviation_db,dips_below_minus3db,dropouts_below_minus6db,input_nominal_residual_pct,output_nominal_residual_pct"
    );
    for f0 in [90.0_f64, 160.0, 250.0] {
        let input = vowel(f0);
        let reference = &input[RATE / 2..RATE * 3 / 2];
        let input_env = envelope(reference, f0);
        let input_residual = spectral_residual(reference, f0);
        println!("input f0={f0:.0}: {input_env:?}");
        for pitch in [-7.0_f32, -3.0, 3.0, 7.0] {
            for formant in [-3.0_f32, 0.0, 3.0] {
                let (output, latency) = process(&input, pitch, formant);
                assert!(output.iter().all(|x| x.is_finite()));
                let measured = &output[RATE / 2..RATE * 3 / 2];
                let nominal = f0 * 2.0_f64.powf(f64::from(pitch) / 12.0);
                let env = envelope(measured, nominal);
                let residual = spectral_residual(measured, nominal);
                let deviation = 20.0 * (env.rms / input_env.rms).log10();
                println!(
                    "{f0:.0},{pitch:+.0},{formant:+.0},{latency},{:.6},{:.6},{deviation:.2},{:.2},{:.2},{},{},{:.2},{:.2}",
                    input_env.rms,
                    env.rms,
                    env.ripple_db,
                    env.rms_deviation_db,
                    env.dips,
                    env.dropouts,
                    100.0 * input_residual,
                    100.0 * residual
                );
            }
        }
    }
}

// A finite-duration asymmetric glottal flow-derivative pulse, with cycle-to-cycle
// strength variation and low-level deterministic aspiration through the same
// resonators. This is a stress fixture, not a validated physiological model.
fn challenging_vowel(f0: f64) -> Vec<f32> {
    let mut phase = 0.0;
    let mut cycle = 0_u64;
    let mut random = 0x1234_5678_u32;
    let mut states = [(0.0_f64, 0.0_f64); 3];
    let mut out = Vec::with_capacity(RATE * 2);
    for n in 0..RATE * 2 {
        let t = n as f64 / RATE as f64;
        phase += f0 * (1.0 + 0.012 * (TAU * 5.1 * t).sin() + 0.003 * (TAU * 19.0 * t).sin())
            / RATE as f64;
        if phase >= 1.0 {
            phase -= 1.0;
            cycle += 1;
        }
        // Smooth open phase, sharper return; derivative removes DC.
        let excitation = if phase < 0.35 {
            (PI * phase / 0.35).sin()
        } else if phase < 0.50 {
            -2.333_333 * (PI * (phase - 0.35) / 0.15).sin()
        } else {
            0.0
        };
        let strength = 1.0 + if cycle.is_multiple_of(2) { 0.10 } else { -0.10 };
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (f64::from(random) / f64::from(u32::MAX) * 2.0 - 1.0) * 0.035;
        let mut sample = 0.0;
        for (i, &(hz, bandwidth)) in [(700.0_f64, 90.0_f64), (1200.0, 130.0), (2500.0, 200.0)]
            .iter()
            .enumerate()
        {
            let r = (-PI * bandwidth / RATE as f64).exp();
            let y = excitation * strength
                + noise
                + 2.0 * r * (TAU * hz / RATE as f64).cos() * states[i].0
                - r * r * states[i].1;
            states[i] = (y, states[i].0);
            sample += y * [1.0, 0.65, 0.3][i];
        }
        out.push(sample as f32);
    }
    let peak = out.iter().fold(0.0_f32, |a, &x| a.max(x.abs()));
    assert!(peak.is_finite() && peak > 1e-8);
    for x in &mut out {
        *x *= 0.5 / peak;
    }
    out
}

// Normalized autocorrelation, locally constrained by expected pitch (not a
// general-purpose pitch detector). The per-frame estimate tracks drift; octave
// errors outside this narrow search and rapid within-frame modulation remain.
fn local_f0(frame: &[f32], expected: f64) -> f64 {
    let lo = (RATE as f64 / (expected * 1.20)).floor() as usize;
    let hi = (RATE as f64 / (expected * 0.80)).ceil() as usize;
    assert!(hi + 1 < frame.len() && lo > 1);
    let correlation = |lag: usize| {
        let mut xy = 0.0;
        let mut xx = 0.0;
        let mut yy = 0.0;
        for i in 0..frame.len() - lag {
            let x = f64::from(frame[i]);
            let y = f64::from(frame[i + lag]);
            xy += x * y;
            xx += x * x;
            yy += y * y;
        }
        if xx * yy > 1e-20 {
            xy / (xx * yy).sqrt()
        } else {
            0.0
        }
    };
    let lag = (lo..=hi)
        .max_by(|&a, &b| correlation(a).total_cmp(&correlation(b)))
        .unwrap();
    let (a, b, c) = (correlation(lag - 1), correlation(lag), correlation(lag + 1));
    let denominator = a - 2.0 * b + c;
    let offset = if denominator.abs() > 1e-12 {
        (0.5 * (a - c) / denominator).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    RATE as f64 / (lag as f64 + offset)
}

// Hann FFT, 75% overlap, energy weighted. Bands are +/-2 bins around
// independently tracked local harmonics, 100-8000 Hz. Includes aspiration,
// leakage and modulation, and excludes distortion landing within those bands.
fn tracked_residual(samples: &[f32], expected: f64) -> (f64, f64) {
    let mut outside = 0.0;
    let mut total = 0.0;
    let mut f0_sum = 0.0;
    let mut frames = 0;
    for frame in samples.windows(FFT).step_by(FFT / 4) {
        let f0 = local_f0(frame, expected);
        f0_sum += f0;
        frames += 1;
        let mut spectrum: Vec<_> = frame
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                (
                    f64::from(x) * (0.5 - 0.5 * (TAU * i as f64 / FFT as f64).cos()),
                    0.0,
                )
            })
            .collect();
        fft(&mut spectrum);
        for (i, &(re, im)) in spectrum.iter().enumerate().take(FFT / 2) {
            let hz = i as f64 * RATE as f64 / FFT as f64;
            if !(100.0..=8000.0).contains(&hz) {
                continue;
            }
            let power = re * re + im * im;
            total += power;
            let harmonic = (hz / f0).round();
            if harmonic < 1.0 || (hz - harmonic * f0).abs() > 2.0 * RATE as f64 / FFT as f64 {
                outside += power;
            }
        }
    }
    assert!(frames > 0 && total.is_finite() && total > 1e-12);
    (outside / total, f0_sum / frames as f64)
}

#[test]
fn tracked_metric_oracle() {
    for f0 in [90.0_f64, 160.0, 250.0] {
        // Weaker fundamental prevents the dominant second harmonic from fooling
        // a peak-frequency or zero-crossing estimator.
        let clean: Vec<f32> = (0..RATE)
            .map(|n| {
                let t = n as f64 / RATE as f64;
                (0.25 * (TAU * f0 * t).sin()
                    + (TAU * 2.0 * f0 * t).sin()
                    + 0.5 * (TAU * 3.0 * f0 * t).sin()) as f32
            })
            .collect();
        let (base, measured) = tracked_residual(&clean, f0 * 1.07);
        assert!((measured / f0 - 1.0).abs() < 0.005, "{f0} {measured}");
        assert!(base < 0.01, "{f0} {base}");
        // A strong inter-harmonic line is a positive control, not a claim
        // that all metallic sound is represented by this single injection.
        let polluted: Vec<f32> = clean
            .iter()
            .enumerate()
            .map(|(n, &x)| x + (0.7 * (TAU * 5.5 * f0 * n as f64 / RATE as f64).sin()) as f32)
            .collect();
        let (bad, _) = tracked_residual(&polluted, f0 * 1.07);
        assert!(bad > base + 0.04, "{f0} {base} {bad}");
    }
}

// Regression limits for the challenging vowel. Its pulses alternate in strength
// by ±10 %, which alone is 1.7 dB between neighbours, so a shifted copy cannot
// be perfectly steady. Before the detector stopped locking onto twice the
// period, these cases measured 5.4–7.0 dB of ripple, up to six dips, 20–52 %
// residual and an output pitch several percent off.
const MAX_RIPPLE_DB: f64 = 3.5;
const MAX_TRACKED_RESIDUAL: f64 = 0.04;
const MAX_PITCH_ERROR: f64 = 0.005;

#[test]
fn challenging_vowel_keeps_pitch_and_a_steady_envelope() {
    println!(
        "challenging_f0,pitch_st,formant_st,latency,input_rms,output_rms,level_db,ripple_db,rms_deviation_db,dips,dropouts,input_tracked_residual_pct,output_tracked_residual_pct,output_f0_hz"
    );
    for f0 in [90.0_f64, 160.0, 250.0] {
        let input = challenging_vowel(f0);
        let reference = &input[RATE / 2..RATE * 3 / 2];
        let input_env = envelope(reference, f0);
        let (input_residual, _) = tracked_residual(reference, f0);
        for pitch in [-7.0_f32, -3.0, 3.0, 7.0] {
            for formant in [-3.0_f32, 0.0, 3.0] {
                let (output, latency) = process(&input, pitch, formant);
                assert!(output.iter().all(|x| x.is_finite()));
                let measured = &output[RATE / 2..RATE * 3 / 2];
                let nominal = f0 * 2.0_f64.powf(f64::from(pitch) / 12.0);
                let env = envelope(measured, nominal);
                let (residual, measured_f0) = tracked_residual(measured, nominal);
                println!(
                    "{f0:.0},{pitch:+.0},{formant:+.0},{latency},{:.6},{:.6},{:.2},{:.2},{:.2},{},{},{:.2},{:.2},{:.2}",
                    input_env.rms,
                    env.rms,
                    20.0 * (env.rms / input_env.rms).log10(),
                    env.ripple_db,
                    env.rms_deviation_db,
                    env.dips,
                    env.dropouts,
                    input_residual * 100.0,
                    residual * 100.0,
                    measured_f0
                );
                let case = format!("f0 {f0}, pitch {pitch}, formant {formant}");
                assert!(env.ripple_db <= MAX_RIPPLE_DB, "{case}: {env:?}");
                assert_eq!(env.dips, 0, "{case}: {env:?}");
                assert!(residual <= MAX_TRACKED_RESIDUAL, "{case}: {residual}");
                assert!(
                    (measured_f0 / nominal - 1.0).abs() <= MAX_PITCH_ERROR,
                    "{case}: measured {measured_f0}, expected {nominal}"
                );
            }
        }
    }
}

/// The pitch/formant pairs of the built-in character voices (and earlier
/// candidates) on the challenging vowel at a low and a high speaking F0.
/// Prints the same metrics as the regression test; limits are not asserted
/// because extreme shifts are expected to exceed them.
#[test]
#[ignore = "measurement; run explicitly in release mode"]
fn print_character_voice_quality() {
    println!(
        "voice,f0,pitch_st,formant_st,level_db,ripple_db,dips,dropouts,residual_pct,f0_error_pct"
    );
    let cases: &[(&str, f32, f32)] = &[
        ("high-old", 3.0, 2.0),
        ("high", 5.0, 2.5),
        ("deep-old", -3.0, -2.0),
        ("deep", -5.0, -2.5),
        ("chipmunk-old", 7.0, 6.0),
        ("chipmunk", 12.0, 9.0),
        ("chipmunk-alt", 10.0, 8.0),
        ("giant-old", -6.0, -5.5),
        ("giant", -5.0, -9.0),
        ("giant-alt", -6.0, -8.0),
        ("demon-old", -5.5, -4.5),
        ("demon", -12.0, -6.0),
        ("demon-alt1", -10.0, -6.0),
        ("demon-alt2", -9.0, -5.0),
        ("child-old", 4.5, 5.0),
        ("child", 7.0, 6.0),
        ("elder-old", -2.5, -1.5),
        ("elder", 1.0, -3.0),
        ("ghost", 0.0, 3.0),
    ];
    for f0 in [110.0_f64, 200.0] {
        let input = challenging_vowel(f0);
        let reference = &input[RATE / 2..RATE * 3 / 2];
        let input_env = envelope(reference, f0);
        for &(name, pitch, formant) in cases {
            let (output, _) = process(&input, pitch, formant);
            let measured = &output[RATE / 2..RATE * 3 / 2];
            let nominal = f0 * 2.0_f64.powf(f64::from(pitch) / 12.0);
            let env = envelope(measured, nominal);
            let (residual, measured_f0) = tracked_residual(measured, nominal);
            println!(
                "{name},{f0:.0},{pitch:+},{formant:+},{:.2},{:.2},{},{},{:.2},{:.3}",
                20.0 * (env.rms / input_env.rms).log10(),
                env.ripple_db,
                env.dips,
                env.dropouts,
                residual * 100.0,
                100.0 * (measured_f0 / nominal - 1.0)
            );
        }
    }
}
