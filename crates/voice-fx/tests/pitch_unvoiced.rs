//! Unvoiced sound (hiss, "s", breath) through the pitch shifter must stay
//! noise-like: no periodicity imposed at the grain rate, level preserved and
//! no gaps, and transitions to and from vowels must be continuous.
//! Run with `cargo test -p fs-voice-fx --test pitch_unvoiced --release -- --nocapture`.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::pitch::PitchFormantShifter;
use std::f64::consts::{PI, TAU};

const RATE: usize = 48_000;
const BLOCK: usize = 113;
const FFT: usize = 4096;
const PITCHES: [f32; 6] = [-12.0, -7.0, -3.0, 3.0, 7.0, 12.0];

/// Maximum level change of unvoiced sound.
const MAX_LEVEL_DB: f64 = 1.0;
/// Maximum increase of envelope-modulation energy at 100-400 Hz (buzz band).
const MAX_MODULATION_GAIN_DB: f64 = 3.0;
/// Maximum increase of any normalised autocorrelation peak.
const MAX_CORRELATION_INCREASE: f64 = 0.10;
/// Quietest 5 ms of output relative to the quietest 5 ms of input.
const MIN_GAP_RATIO: f64 = 0.5;
/// A spectral line in the envelope (a buzz) stands far above the median of
/// the 60-500 Hz modulation band; unprocessed noise measures 1.3-1.7.
const MAX_MODULATION_PEAK_TO_MEDIAN: f64 = 4.0;
/// Largest sample step around a vowel/fricative transition relative to the
/// steady parts of the same output. Noise peaks vary, so this is statistical.
const MAX_TRANSITION_STEP_RATIO: f32 = 1.5;
/// Loudest 10 ms around a transition relative to the input's (+3.5 dB).
const MAX_BUMP_RATIO: f64 = 1.5;
/// Pass band of the formant resampler's anti-alias filter, as a fraction of
/// Nyquist; white noise shifted up loses what lands above it.
const RESAMPLER_PASS_BAND: f64 = 0.94;

struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(self.0) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}

struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    state: [f64; 4],
}

impl Biquad {
    fn new(hz: f64, high_pass: bool) -> Self {
        let w = TAU * hz / RATE as f64;
        let alpha = w.sin() / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
        let cos = w.cos();
        let a0 = 1.0 + alpha;
        let b = if high_pass {
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0]
        } else {
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0]
        };
        Self {
            b: b.map(|x| x / a0),
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            state: [0.0; 4],
        }
    }

    fn tick(&mut self, x: f64) -> f64 {
        let [x1, x2, y1, y2] = self.state;
        let y = self.b[0] * x + self.b[1] * x1 + self.b[2] * x2 - self.a[0] * y1 - self.a[1] * y2;
        self.state = [x, x1, y, y1];
        y
    }
}

fn normalise(mut signal: Vec<f64>, target_rms: f64) -> Vec<f32> {
    let rms = (signal.iter().map(|x| x * x).sum::<f64>() / signal.len() as f64).sqrt();
    for x in &mut signal {
        *x *= target_rms / rms;
    }
    signal.into_iter().map(|x| x as f32).collect()
}

fn white(len: usize, seed: u32) -> Vec<f32> {
    let mut random = Lcg(seed);
    normalise((0..len).map(|_| random.next()).collect(), 0.1)
}

// Paul Kellet's economy pink filter.
fn pink(len: usize, seed: u32) -> Vec<f32> {
    let mut random = Lcg(seed);
    let mut b = [0.0_f64; 3];
    normalise(
        (0..len)
            .map(|_| {
                let white = random.next();
                b[0] = 0.99765 * b[0] + white * 0.099_046;
                b[1] = 0.96300 * b[1] + white * 0.296_516_4;
                b[2] = 0.57000 * b[2] + white * 1.052_691_3;
                b[0] + b[1] + b[2] + white * 0.1848
            })
            .collect(),
        0.1,
    )
}

// "s"-like fricative: white noise band-limited to roughly 4-10 kHz.
fn hiss(len: usize, seed: u32) -> Vec<f32> {
    let mut random = Lcg(seed);
    let mut filters = [
        Biquad::new(4_000.0, true),
        Biquad::new(4_000.0, true),
        Biquad::new(10_000.0, false),
    ];
    normalise(
        (0..len)
            .map(|_| {
                filters
                    .iter_mut()
                    .fold(random.next(), |sample, filter| filter.tick(sample))
            })
            .collect(),
        0.1,
    )
}

// Impulse train with slight vibrato through three vowel resonators.
fn vowel(len: usize, f0: f64) -> Vec<f32> {
    let mut phase = 0.0;
    let mut states = [(0.0_f64, 0.0_f64); 3];
    let resonators = [(700.0_f64, 90.0_f64), (1_200.0, 130.0), (2_500.0, 200.0)];
    normalise(
        (0..len)
            .map(|n| {
                let t = n as f64 / RATE as f64;
                phase += f0 * (1.0 + 0.005 * (TAU * 5.0 * t).sin()) / RATE as f64;
                let pulse = if phase >= 1.0 {
                    phase -= 1.0;
                    1.0
                } else {
                    0.0
                };
                resonators
                    .iter()
                    .zip(&mut states)
                    .zip([1.0, 0.65, 0.3])
                    .map(|((&(hz, bandwidth), state), gain)| {
                        let r = (-PI * bandwidth / RATE as f64).exp();
                        let y = pulse + 2.0 * r * (TAU * hz / RATE as f64).cos() * state.0
                            - r * r * state.1;
                        *state = (y, state.0);
                        y * gain
                    })
                    .sum()
            })
            .collect(),
        0.1,
    )
}

fn process(input: &[f32], pitch: f32, formant: f32) -> (Vec<f32>, usize) {
    let mut shifter = PitchFormantShifter::new();
    shifter.params().pitch_semitones.set(pitch);
    shifter.params().formant_semitones.set(formant);
    shifter.prepare(&ProcessSpec {
        sample_rate: RATE as f32,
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
    assert!(output.iter().all(|x| x.is_finite()), "non-finite output");
    (output, latency)
}

fn rms(signal: &[f32]) -> f64 {
    (signal.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / signal.len() as f64).sqrt()
}

fn max_window_rms(signal: &[f32], frames: usize) -> f64 {
    signal.chunks_exact(frames).map(rms).fold(0.0, f64::max)
}

fn min_window_rms(signal: &[f32], frames: usize) -> f64 {
    signal
        .chunks_exact(frames)
        .map(rms)
        .fold(f64::INFINITY, f64::min)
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

/// Welch spectrum of the power envelope (x²), normalised by its squared mean
/// so it measures modulation depth independently of level.
fn modulation_spectrum(signal: &[f32]) -> Vec<f64> {
    let envelope: Vec<f64> = signal.iter().map(|&x| f64::from(x).powi(2)).collect();
    let mean = envelope.iter().sum::<f64>() / envelope.len() as f64;
    let mut spectrum = vec![0.0; FFT / 2];
    let mut frames = 0;
    for frame in envelope.windows(FFT).step_by(FFT / 2) {
        let mut data: Vec<_> = frame
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                (
                    (x - mean) * (0.5 - 0.5 * (TAU * i as f64 / FFT as f64).cos()),
                    0.0,
                )
            })
            .collect();
        fft(&mut data);
        for (slot, &(re, im)) in spectrum.iter_mut().zip(&data) {
            *slot += re * re + im * im;
        }
        frames += 1;
    }
    for slot in &mut spectrum {
        *slot /= frames as f64 * mean * mean;
    }
    spectrum
}

fn band(spectrum: &[f64], lo: f64, hi: f64) -> impl Iterator<Item = f64> + '_ {
    spectrum.iter().enumerate().filter_map(move |(i, &power)| {
        let hz = i as f64 * RATE as f64 / FFT as f64;
        (lo..=hi).contains(&hz).then_some(power)
    })
}

/// Largest normalised autocorrelation in `lags`.
fn max_autocorrelation(signal: &[f64], lags: std::ops::RangeInclusive<usize>) -> f64 {
    let mean = signal.iter().sum::<f64>() / signal.len() as f64;
    let centred: Vec<f64> = signal.iter().map(|x| x - mean).collect();
    let energy = centred.iter().map(|x| x * x).sum::<f64>();
    lags.map(|lag| {
        centred
            .iter()
            .zip(&centred[lag..])
            .map(|(a, b)| a * b)
            .sum::<f64>()
            / energy
    })
    .fold(f64::NEG_INFINITY, f64::max)
}

#[derive(Debug)]
struct NoiseMetrics {
    level_db: f64,
    modulation_gain_db: f64,
    modulation_peak_to_median: f64,
    signal_correlation: f64,
    envelope_correlation: f64,
    gap_ratio: f64,
}

/// Fraction of the signal's power below `hz` (Welch, Hann windows).
fn power_fraction_below(signal: &[f32], hz: f64) -> f64 {
    let (mut below, mut total) = (0.0, 0.0);
    for frame in signal.windows(FFT).step_by(FFT / 2) {
        let mut data: Vec<_> = frame
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                (
                    f64::from(x) * (0.5 - 0.5 * (TAU * i as f64 / FFT as f64).cos()),
                    0.0,
                )
            })
            .collect();
        fft(&mut data);
        for (i, &(re, im)) in data.iter().enumerate().take(FFT / 2) {
            let power = re * re + im * im;
            total += power;
            if (i as f64 * RATE as f64 / FFT as f64) < hz {
                below += power;
            }
        }
    }
    below / total
}

/// `formant_ratio` scales the input's time axis: the autocorrelation of the
/// output at lag L is compared with the input's at lag L * ratio.
fn noise_metrics(input: &[f32], output: &[f32], formant_ratio: f64) -> NoiseMetrics {
    let input_spectrum = modulation_spectrum(input);
    let output_spectrum = modulation_spectrum(output);
    let buzz_in: f64 = band(&input_spectrum, 100.0, 400.0).sum();
    let buzz_out: f64 = band(&output_spectrum, 100.0, 400.0).sum();
    let mut sorted: Vec<f64> = band(&output_spectrum, 60.0, 500.0).collect();
    sorted.sort_by(f64::total_cmp);
    let peak_to_median = sorted[sorted.len() - 1] / sorted[sorted.len() / 2];
    let samples = |s: &[f32]| s.iter().map(|&x| f64::from(x)).collect::<Vec<_>>();
    let envelope = |s: &[f32]| s.iter().map(|&x| f64::from(x).powi(2)).collect::<Vec<_>>();
    // Lags of 60-480 Hz periods: where a pitch-like buzz would appear.
    let lags = RATE / 480..=RATE / 60;
    let scale = |lag: usize| ((lag as f64 * formant_ratio).round() as usize).max(1);
    let input_lags = scale(*lags.start())..=scale(*lags.end());
    let signal_correlation = max_autocorrelation(&samples(&output[..RATE / 2]), lags.clone())
        - max_autocorrelation(&samples(&input[..RATE / 2]), input_lags.clone());
    let envelope_correlation = max_autocorrelation(&envelope(&output[..RATE / 2]), lags)
        - max_autocorrelation(&envelope(&input[..RATE / 2]), input_lags);
    let gap_frames = RATE / 200;
    NoiseMetrics {
        level_db: 20.0 * (rms(output) / rms(input)).log10(),
        modulation_gain_db: 10.0 * (buzz_out / buzz_in).log10(),
        modulation_peak_to_median: peak_to_median,
        signal_correlation,
        envelope_correlation,
        gap_ratio: min_window_rms(output, gap_frames) / min_window_rms(input, gap_frames),
    }
}

/// `expected_level_db` and `extra_modulation_db` account for what a formant
/// shift legitimately does to a test fixture: white noise shifted up loses
/// the part pushed past Nyquist, and noise squeezed into a narrower band has
/// a slower envelope with more modulation energy below 400 Hz.
fn noise_failures(
    case: &str,
    metrics: &NoiseMetrics,
    expected_level_db: f64,
    extra_modulation_db: f64,
) -> Option<String> {
    let ok = (metrics.level_db - expected_level_db).abs() <= MAX_LEVEL_DB
        && metrics.modulation_gain_db <= MAX_MODULATION_GAIN_DB + extra_modulation_db
        && metrics.modulation_peak_to_median <= MAX_MODULATION_PEAK_TO_MEDIAN
        && metrics.signal_correlation <= MAX_CORRELATION_INCREASE
        && metrics.envelope_correlation <= MAX_CORRELATION_INCREASE
        && metrics.gap_ratio >= MIN_GAP_RATIO;
    (!ok).then(|| format!("{case}: {metrics:?}"))
}

fn noise_fixtures() -> [(&'static str, Vec<f32>); 3] {
    let len = RATE * 5 / 2;
    [
        ("white", white(len, 7)),
        ("pink", pink(len, 11)),
        ("hiss", hiss(len, 13)),
    ]
}

#[test]
fn unvoiced_noise_stays_noise_like_at_every_pitch() {
    let mut failures = Vec::new();
    for (name, input) in noise_fixtures() {
        for pitch in PITCHES {
            let (output, latency) = process(&input, pitch, 0.0);
            let start = RATE / 4;
            let actual = &output[start + latency..];
            let source = &input[start..start + actual.len()];
            let metrics = noise_metrics(source, actual, 1.0);
            eprintln!("{name} pitch={pitch:+}: {metrics:?}");
            failures.extend(noise_failures(
                &format!("{name} pitch={pitch:+}"),
                &metrics,
                0.0,
                0.0,
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn formant_shifted_unvoiced_noise_stays_noise_like() {
    let mut failures = Vec::new();
    for (name, input) in noise_fixtures() {
        for (pitch, formant) in [
            (0.0, 4.0),
            (5.0, 3.0),
            (-5.0, -4.0),
            (12.0, 12.0),
            (-12.0, -12.0),
        ] {
            let (output, latency) = process(&input, pitch, formant);
            let start = RATE / 4;
            let actual = &output[start + latency..];
            let source = &input[start..start + actual.len()];
            let ratio = 2.0_f64.powf(f64::from(formant) / 12.0);
            let metrics = noise_metrics(source, actual, ratio);
            eprintln!("{name} pitch={pitch:+} formant={formant:+}: {metrics:?}");
            let nyquist = RATE as f64 / 2.0;
            let expected_level = if ratio > 1.0 {
                10.0 * power_fraction_below(source, RESAMPLER_PASS_BAND * nyquist / ratio).log10()
            } else {
                0.0
            };
            failures.extend(noise_failures(
                &format!("{name} pitch={pitch:+} formant={formant:+}"),
                &metrics,
                expected_level,
                10.0 * (1.0 / ratio.min(1.0)).log10(),
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// Normalised-autocorrelation F0 search in a band around the expected value.
fn local_f0(frame: &[f32], expected: f64) -> f64 {
    let lo = (RATE as f64 / (expected * 1.25)).floor() as usize;
    let hi = (RATE as f64 / (expected * 0.80)).ceil() as usize;
    let correlation = |lag: usize| {
        let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
        for i in 0..frame.len() - lag {
            let (x, y) = (f64::from(frame[i]), f64::from(frame[i + lag]));
            xy += x * y;
            xx += x * x;
            yy += y * y;
        }
        xy / (xx * yy).sqrt().max(1e-20)
    };
    let lag = (lo..=hi)
        .max_by(|&a, &b| correlation(a).total_cmp(&correlation(b)))
        .expect("non-empty lag range");
    RATE as f64 / lag as f64
}

#[test]
fn vowel_fricative_vowel_is_continuous_and_keeps_the_vowels_shifted() {
    const F0: f64 = 160.0;
    let segment = RATE * 3 / 10;
    let fade = RATE / 200;
    let voiced = vowel(3 * segment, F0);
    let fricative = hiss(3 * segment, 5);
    let input: Vec<f32> = (0..3 * segment)
        .map(|n| {
            let edge = |at: usize| ((n as f64 - (at - fade) as f64) / fade as f64).clamp(0.0, 1.0);
            let mix = (edge(segment) - edge(2 * segment)) as f32;
            voiced[n] * (1.0 - mix) + fricative[n] * mix
        })
        .collect();
    let mut failures = Vec::new();
    for pitch in [-12.0_f32, -7.0, 7.0, 12.0] {
        for formant in [0.0_f32, 3.0, -3.0] {
            let (output, latency) = process(&input, pitch, formant);
            let case = format!("pitch={pitch:+} formant={formant:+}");
            let expected = F0 * 2.0_f64.powf(f64::from(pitch) / 12.0);
            for vowel_start in [segment / 3, 2 * segment + segment / 3] {
                let frame = &output[vowel_start + latency..vowel_start + latency + FFT];
                let f0 = local_f0(frame, expected);
                if (f0 / expected - 1.0).abs() > 0.02 {
                    failures.push(format!("{case}: vowel at {vowel_start} has F0 {f0:.1}"));
                }
            }
            let max_step = |s: &[f32]| {
                s.windows(2)
                    .map(|pair| (pair[1] - pair[0]).abs())
                    .fold(0.0_f32, f32::max)
            };
            // Reference: the largest step of the same output in its steady
            // vowel and fricative, so a discontinuity stands out from the
            // sharper pulses a formant shift legitimately produces.
            let steady_step = max_step(&output[latency + segment / 4..latency + segment * 3 / 4])
                .max(max_step(
                    &output[latency + segment * 5 / 4..latency + segment * 7 / 4],
                ));
            for transition in [segment, 2 * segment] {
                let range = transition + latency - RATE / 25..transition + latency + RATE / 25;
                let source = &input[range.start - latency..range.end - latency];
                let actual = &output[range];
                let step = max_step(actual);
                // 20 ms windows: one shifted-down period can be 12.5 ms long.
                let gap = min_window_rms(actual, RATE / 50) / min_window_rms(source, RATE / 50);
                let bump = max_window_rms(actual, RATE / 100) / max_window_rms(source, RATE / 100);
                eprintln!(
                    "{case}, transition {transition}: max_step={step:.4} (steady {steady_step:.4}), gap_ratio={gap:.3}, bump_ratio={bump:.3}"
                );
                if step > MAX_TRANSITION_STEP_RATIO * steady_step
                    || gap < MIN_GAP_RATIO
                    || bump > MAX_BUMP_RATIO
                {
                    failures.push(format!(
                        "{case}, transition {transition}: step {step:.4} vs steady {steady_step:.4}, gap ratio {gap:.3}, bump ratio {bump:.3}"
                    ));
                }
            }
            // The fricative after the first 40 ms must be noise-like: no
            // modulation at the stale vowel period.
            let start = segment + RATE / 25;
            let fric_in = &input[start..2 * segment - fade];
            let fric_out = &output[start + latency..2 * segment - fade + latency];
            let envelope = |s: &[f32]| s.iter().map(|&x| f64::from(x).powi(2)).collect::<Vec<_>>();
            let lags = RATE / 480..=RATE / 60;
            let periodicity = max_autocorrelation(&envelope(fric_out), lags.clone())
                - max_autocorrelation(&envelope(fric_in), lags);
            let level = 20.0 * (rms(fric_out) / rms(fric_in)).log10();
            eprintln!(
                "{case}: fricative envelope periodicity +{periodicity:.3}, level {level:+.2} dB"
            );
            if periodicity > MAX_CORRELATION_INCREASE || level.abs() > 1.5 {
                failures.push(format!(
                    "{case}: fricative periodicity +{periodicity:.3}, level {level:+.2} dB"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
