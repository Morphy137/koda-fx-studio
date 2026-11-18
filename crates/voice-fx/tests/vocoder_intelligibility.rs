//! Intelligibility proxy for the vocoder on speech-like signals: vowels with
//! moving formants, fricative bursts and short stop gaps. The input and the
//! output are split into the same third-octave bands; what speech needs to
//! stay understandable is that the band envelopes move together over time and
//! that each frame's spectral shape is kept, including the high band of the
//! fricatives. This is a proxy, not a listening test.
//! Run with `cargo test -p fs-voice-fx --test vocoder_intelligibility --release -- --nocapture`.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::effects::Vocoder;
use std::f64::consts::{PI, TAU};

const RATE: usize = 48_000;
const BLOCK: usize = 480;
const FRAME: usize = 1024;
const HOP: usize = 480;
/// Frames quieter than this below the loudest input frame are ignored.
const ACTIVE_RANGE_DB: f64 = 40.0;
/// Band levels further than this below a frame's strongest band are floored.
const SHAPE_RANGE_DB: f64 = 30.0;

/// Minimum mean correlation of input and output band envelopes over time.
const MIN_ENVELOPE_CORRELATION: f64 = 0.85;
/// Maximum mean distance between input and output spectral shapes per frame.
const MAX_SPECTRAL_DISTANCE_DB: f64 = 4.0;
/// Maximum loss of the fricatives' share of energy above 3 kHz.
const MAX_FRICATIVE_HIGH_LOSS_DB: f64 = 3.0;
/// Fricatives must not carry the carrier's pitch; vowels must.
const MAX_FRICATIVE_PERIODICITY: f64 = 0.3;
const MIN_VOWEL_PERIODICITY: f64 = 0.5;
/// Largest change of a band's share of the level below 8.9 kHz (the last
/// band lies above the vocoder's range); the sawtooth carrier measured 8 dB.
const MAX_BAND_LEVEL_CHANGE_DB: i32 = 3;
/// Largest deviation of a band's static gain from the mean.
const MAX_STATIC_RIPPLE_DB: f64 = 2.0;

struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(self.0) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}

struct Resonator {
    state: (f64, f64),
}

impl Resonator {
    fn tick(&mut self, input: f64, hz: f64, bandwidth: f64) -> f64 {
        let r = (-PI * bandwidth / RATE as f64).exp();
        let y =
            input + 2.0 * r * (TAU * hz / RATE as f64).cos() * self.state.0 - r * r * self.state.1;
        self.state = (y, self.state.0);
        y * (1.0 - r)
    }
}

/// Segments of a synthetic utterance: a vowel gliding between two formant
/// targets, a fricative band of noise, or silence.
#[derive(Clone, Copy)]
enum Segment {
    Vowel {
        from: [f64; 3],
        to: [f64; 3],
        ms: usize,
    },
    Fricative {
        low_hz: f64,
        high_hz: f64,
        ms: usize,
    },
    Gap {
        ms: usize,
    },
}

const A: [f64; 3] = [750.0, 1_250.0, 2_600.0];
const I: [f64; 3] = [300.0, 2_300.0, 3_000.0];
const U: [f64; 3] = [320.0, 800.0, 2_300.0];
const E: [f64; 3] = [500.0, 1_900.0, 2_600.0];
const O: [f64; 3] = [500.0, 900.0, 2_500.0];

/// Frame ranges `[start, end)` of segments in the utterance.
type Ranges = Vec<(usize, usize)>;

/// The utterance, its fricative and its vowel centres (middle 60 %).
fn utterance() -> (Vec<f32>, Ranges, Ranges) {
    use Segment::{Fricative, Gap, Vowel};
    let segments = [
        Gap { ms: 150 },
        Vowel {
            from: A,
            to: I,
            ms: 260,
        },
        Fricative {
            low_hz: 4_000.0,
            high_hz: 10_000.0,
            ms: 140,
        },
        Vowel {
            from: U,
            to: E,
            ms: 240,
        },
        Gap { ms: 60 },
        Vowel {
            from: O,
            to: A,
            ms: 220,
        },
        Fricative {
            low_hz: 2_000.0,
            high_hz: 6_000.0,
            ms: 150,
        },
        Vowel {
            from: I,
            to: U,
            ms: 260,
        },
        Fricative {
            low_hz: 1_200.0,
            high_hz: 9_000.0,
            ms: 120,
        },
        Vowel {
            from: E,
            to: O,
            ms: 240,
        },
        Gap { ms: 150 },
    ];
    let mut random = Lcg(17);
    let mut resonators: Vec<Resonator> = (0..3).map(|_| Resonator { state: (0.0, 0.0) }).collect();
    let mut noise_filters: Vec<Resonator> =
        (0..2).map(|_| Resonator { state: (0.0, 0.0) }).collect();
    let mut phase = 0.0;
    let mut out = Vec::new();
    let mut fricatives = Vec::new();
    let mut vowels = Vec::new();
    for segment in segments {
        match segment {
            Gap { ms } => out.extend(std::iter::repeat_n(0.0_f32, RATE * ms / 1000)),
            Vowel { from, to, ms } => {
                let len = RATE * ms / 1000;
                vowels.push((out.len() + len / 5, out.len() + len * 4 / 5));
                for n in 0..len {
                    let x = n as f64 / len as f64;
                    let fade = (x * 20.0).min(1.0) * ((1.0 - x) * 20.0).min(1.0);
                    let f0 = 120.0 * (1.0 + 0.1 * (PI * x).sin());
                    phase += f0 / RATE as f64;
                    let pulse = if phase >= 1.0 {
                        phase -= 1.0;
                        1.0
                    } else {
                        0.0
                    };
                    let sample: f64 = resonators
                        .iter_mut()
                        .enumerate()
                        .map(|(k, resonator)| {
                            let hz = from[k] + (to[k] - from[k]) * x;
                            resonator.tick(pulse, hz, 80.0 + 40.0 * k as f64) * [1.0, 0.6, 0.35][k]
                        })
                        .sum();
                    out.push((sample * 6.0 * fade) as f32);
                }
            }
            Fricative {
                low_hz,
                high_hz,
                ms,
            } => {
                let len = RATE * ms / 1000;
                let start = out.len();
                let centre = (low_hz * high_hz).sqrt();
                for n in 0..len {
                    let x = n as f64 / len as f64;
                    let fade = (x * 10.0).min(1.0) * ((1.0 - x) * 10.0).min(1.0);
                    let white = random.next();
                    let band = noise_filters[0].tick(white, centre, high_hz - low_hz);
                    let band = noise_filters[1].tick(band, centre, high_hz - low_hz);
                    out.push((band * 0.9 * fade) as f32);
                }
                fricatives.push((start + len / 5, start + len * 4 / 5));
            }
        }
    }
    let peak = out.iter().fold(0.0_f32, |a, &b| a.max(b.abs()));
    for x in &mut out {
        *x *= 0.5 / peak;
    }
    (out, fricatives, vowels)
}

fn vocode(input: &[f32], configure: impl Fn(&fs_voice_fx::effects::VocoderParams)) -> Vec<f32> {
    let mut vocoder = Vocoder::new();
    configure(&vocoder.params());
    let spec = ProcessSpec {
        sample_rate: RATE as f32,
        max_block_frames: BLOCK,
        channels: 1,
    };
    vocoder.prepare(&spec);
    let mut buffer = AudioBuffer::for_spec(&spec);
    let mut out = Vec::with_capacity(input.len());
    for chunk in input.chunks(BLOCK) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        vocoder.process(&mut buffer);
        out.extend_from_slice(buffer.channel(0));
    }
    assert!(out.iter().all(|x| x.is_finite()));
    out
}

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

/// Bands from 200 Hz to 9.5 kHz, a third of an octave wide but never
/// narrower than 300 Hz: each band then holds at least two harmonics of any
/// carrier up to 150 Hz, so the proxy follows the spectral envelope rather
/// than where single carrier harmonics happen to fall.
fn band_edges() -> Vec<(f64, f64)> {
    let mut edges = Vec::new();
    let mut low = 200.0_f64;
    while low < 9_500.0 {
        let high = (low * 2.0_f64.powf(1.0 / 3.0)).max(low + 300.0);
        edges.push((low, high.min(9_500.0)));
        low = high;
    }
    edges
}

/// Band energies (linear) per frame.
fn band_energies(signal: &[f32]) -> Vec<Vec<f64>> {
    let edges = band_edges();
    signal
        .windows(FRAME)
        .step_by(HOP)
        .map(|frame| {
            let mut data: Vec<_> = frame
                .iter()
                .enumerate()
                .map(|(i, &x)| {
                    (
                        f64::from(x) * (0.5 - 0.5 * (TAU * i as f64 / FRAME as f64).cos()),
                        0.0,
                    )
                })
                .collect();
            fft(&mut data);
            edges
                .iter()
                .map(|&(low, high)| {
                    data.iter()
                        .enumerate()
                        .take(FRAME / 2)
                        .filter(|(i, _)| {
                            let hz = *i as f64 * RATE as f64 / FRAME as f64;
                            hz >= low && hz < high
                        })
                        .map(|(_, &(re, im))| re * re + im * im)
                        .sum::<f64>()
                        + 1e-12
                })
                .collect()
        })
        .collect()
}

fn db(x: f64) -> f64 {
    10.0 * x.log10()
}

#[derive(Debug)]
struct Intelligibility {
    envelope_correlation: f64,
    spectral_distance_db: f64,
    fricative_high_share_change_db: f64,
    fricative_level_change_db: f64,
    /// Output minus input level per band over the active frames, rounded.
    band_level_change_db: Vec<i32>,
}

fn intelligibility(
    input: &[f32],
    output: &[f32],
    fricatives: &[(usize, usize)],
) -> Intelligibility {
    let reference = band_energies(input);
    let processed = band_energies(output);
    let frame_level = |frame: &Vec<f64>| db(frame.iter().sum());
    let loudest = reference
        .iter()
        .map(frame_level)
        .fold(f64::NEG_INFINITY, f64::max);
    let active: Vec<usize> = (0..reference.len())
        .filter(|&i| frame_level(&reference[i]) > loudest - ACTIVE_RANGE_DB)
        .collect();
    let bands = reference[0].len();
    // Correlation over time of each band's amplitude envelope (as in STOI):
    // linear and scale-invariant per band, so a band's overall level and an
    // absolute floor do not change it.
    let mut correlation = 0.0;
    for band in 0..bands {
        let x: Vec<f64> = active.iter().map(|&i| reference[i][band].sqrt()).collect();
        let y: Vec<f64> = active.iter().map(|&i| processed[i][band].sqrt()).collect();
        let (mx, my) = (
            x.iter().sum::<f64>() / x.len() as f64,
            y.iter().sum::<f64>() / y.len() as f64,
        );
        let cov: f64 = x.iter().zip(&y).map(|(a, b)| (a - mx) * (b - my)).sum();
        let vx: f64 = x.iter().map(|a| (a - mx).powi(2)).sum();
        let vy: f64 = y.iter().map(|b| (b - my).powi(2)).sum();
        correlation += cov / (vx * vy).sqrt().max(1e-30);
    }
    // Per-frame spectral shape: band levels relative to the frame's mean,
    // each floored SHAPE_RANGE_DB below that frame's strongest band.
    let mut distance = 0.0;
    for &i in &active {
        let shape = |frame: &Vec<f64>| {
            let top = frame.iter().copied().fold(0.0, f64::max);
            let levels: Vec<f64> = frame
                .iter()
                .map(|&e| db(e).max(db(top) - SHAPE_RANGE_DB))
                .collect();
            let mean = levels.iter().sum::<f64>() / levels.len() as f64;
            levels.into_iter().map(move |l| l - mean)
        };
        let squared: f64 = shape(&reference[i])
            .zip(shape(&processed[i]))
            .map(|(a, b)| (a - b).powi(2))
            .sum();
        distance += (squared / bands as f64).sqrt();
    }
    let edges = band_edges();
    let high_share = |frames: &[Vec<f64>], (start, end): (usize, usize)| {
        let (mut high, mut total) = (0.0, 0.0);
        for frame in &frames[start / HOP..(end - FRAME) / HOP] {
            for (energy, &(low, _)) in frame.iter().zip(&edges) {
                total += energy;
                if low >= 3_000.0 {
                    high += energy;
                }
            }
        }
        (high, total)
    };
    let mut share_change = 0.0;
    let mut level_change = 0.0;
    let all_in: f64 = reference.iter().flatten().sum();
    let all_out: f64 = processed.iter().flatten().sum();
    for &segment in fricatives {
        let (high_in, total_in) = high_share(&reference, segment);
        let (high_out, total_out) = high_share(&processed, segment);
        share_change += db(high_out / total_out) - db(high_in / total_in);
        // Fricative level relative to the whole utterance.
        level_change += db(total_out / all_out) - db(total_in / all_in);
    }
    let band_level_change_db = (0..bands)
        .map(|band| {
            let sum = |frames: &[Vec<f64>]| active.iter().map(|&i| frames[i][band]).sum::<f64>();
            (db(sum(&processed) / all_out) - db(sum(&reference) / all_in)).round() as i32
        })
        .collect();
    Intelligibility {
        band_level_change_db,
        envelope_correlation: correlation / bands as f64,
        spectral_distance_db: distance / active.len() as f64,
        fricative_high_share_change_db: share_change / fricatives.len() as f64,
        fricative_level_change_db: level_change / fricatives.len() as f64,
    }
}

#[test]
fn proxy_rates_the_dry_signal_perfect_and_a_low_pass_badly() {
    let (input, fricatives, _) = utterance();
    let perfect = intelligibility(&input, &input, &fricatives);
    assert!(perfect.envelope_correlation > 0.999, "{perfect:?}");
    assert!(perfect.spectral_distance_db < 1e-6, "{perfect:?}");
    // A four-pole 1 kHz low-pass removes the consonants and most of F2/F3.
    let coefficient = 1.0 - (-TAU * 1_000.0 / RATE as f64).exp();
    let mut states = [0.0_f64; 4];
    let muffled: Vec<f32> = input
        .iter()
        .map(|&x| {
            let mut y = f64::from(x);
            for state in &mut states {
                *state += coefficient * (y - *state);
                y = *state;
            }
            y as f32
        })
        .collect();
    let bad = intelligibility(&input, &muffled, &fricatives);
    eprintln!("low-passed: {bad:?}");
    assert!(
        bad.fricative_level_change_db < -MAX_FRICATIVE_HIGH_LOSS_DB,
        "{bad:?}"
    );
    // Band envelopes are compared scale-free over time, so a fixed filter
    // shows up in the spectral shape, not in the correlation.
    assert!(
        bad.spectral_distance_db > MAX_SPECTRAL_DISTANCE_DB,
        "{bad:?}"
    );
    assert!(
        bad.fricative_high_share_change_db < -MAX_FRICATIVE_HIGH_LOSS_DB,
        "{bad:?}"
    );
}

fn synth_voice(params: &fs_voice_fx::effects::VocoderParams) {
    params.bands.set(32.0);
    params.carrier_hz.set(130.0);
    params.noise.set(0.0);
    params.release_ms.set(15.0);
    params.mix.set(1.0);
}

#[test]
fn vocoded_speech_keeps_its_band_envelopes_and_fricatives() {
    let (input, fricatives, _) = utterance();
    let mut failures = Vec::new();
    for (name, bands, carrier, noise, release) in [
        ("synth", 0.0, 0.0, 0.0, 0.0),
        ("default", 24.0, 110.0, 0.2, 30.0),
        ("16 bands", 16.0, 110.0, 0.2, 30.0),
        ("32 bands", 32.0, 110.0, 0.2, 30.0),
        ("high carrier", 24.0, 300.0, 0.0, 30.0),
    ] {
        let output = vocode(&input, |params| {
            if name == "synth" {
                synth_voice(params);
            } else {
                params.bands.set(bands);
                params.carrier_hz.set(carrier);
                params.noise.set(noise);
                params.release_ms.set(release);
            }
        });
        let result = intelligibility(&input, &output, &fricatives);
        let level = 20.0
            * ((output.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>()
                / input.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>())
            .sqrt())
            .log10();
        eprintln!("{name}: {result:?}, level {level:+.2} dB");
        let worst_band = result
            .band_level_change_db
            .iter()
            .take(result.band_level_change_db.len() - 1)
            .map(|change| change.abs())
            .max()
            .unwrap_or(0);
        if worst_band > MAX_BAND_LEVEL_CHANGE_DB
            || result.envelope_correlation < MIN_ENVELOPE_CORRELATION
            || result.spectral_distance_db > MAX_SPECTRAL_DISTANCE_DB
            || result.fricative_high_share_change_db < -MAX_FRICATIVE_HIGH_LOSS_DB
        {
            failures.push(format!("{name}: {result:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Largest normalised autocorrelation at lags around `period` frames.
fn periodicity(signal: &[f32], period: usize) -> f64 {
    let energy: f64 = signal.iter().map(|&x| f64::from(x).powi(2)).sum();
    (period - 3..=period + 3)
        .map(|lag| {
            signal
                .iter()
                .zip(&signal[lag..])
                .map(|(&a, &b)| f64::from(a) * f64::from(b))
                .sum::<f64>()
                / energy.max(1e-30)
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

#[test]
fn fricatives_are_hiss_while_vowels_keep_the_robotic_carrier() {
    let (input, fricatives, vowels) = utterance();
    let output = vocode(&input, synth_voice);
    let period = (RATE as f64 / 130.0).round() as usize;
    let mut failures = Vec::new();
    for &(start, end) in &fricatives {
        let value = periodicity(&output[start..end], period);
        eprintln!("fricative {start}..{end}: carrier periodicity {value:.3}");
        if value >= MAX_FRICATIVE_PERIODICITY {
            failures.push(format!("fricative {start}..{end} buzzes: {value:.3}"));
        }
    }
    for &(start, end) in &vowels {
        let value = periodicity(&output[start..end], period);
        eprintln!("vowel {start}..{end}: carrier periodicity {value:.3}");
        if value <= MIN_VOWEL_PERIODICITY {
            failures.push(format!("vowel {start}..{end} lost the carrier: {value:.3}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{}",
        failures.join(
            "
"
        )
    );
}

/// Stationary white noise and a flat 120 Hz pulse train must come out with
/// the same spectral balance they went in with, up to the top band (8 kHz).
#[test]
fn static_response_is_flat_for_noise_and_harmonic_input() {
    let mut random = Lcg(3);
    let noise: Vec<f32> = (0..RATE * 2)
        .map(|_| (random.next() * 0.2) as f32)
        .collect();
    let mut phase = 0.0;
    let pulses: Vec<f32> = (0..RATE * 2)
        .map(|_| {
            phase += 120.0 / RATE as f64;
            if phase >= 1.0 {
                phase -= 1.0;
                0.5
            } else {
                0.0
            }
        })
        .collect();
    let edges = band_edges();
    for (name, input) in [("noise", noise), ("pulses", pulses)] {
        let output = vocode(&input, synth_voice);
        let a = band_energies(&input[RATE / 2..]);
        let b = band_energies(&output[RATE / 2..]);
        let gains: Vec<f64> = (0..edges.len())
            .filter(|&k| edges[k].1 <= 8_900.0)
            .map(|k| {
                let ea: f64 = a.iter().map(|f| f[k]).sum();
                let eb: f64 = b.iter().map(|f| f[k]).sum();
                db(eb) - db(ea)
            })
            .collect();
        let mean = gains.iter().sum::<f64>() / gains.len() as f64;
        let spread: Vec<i32> = gains.iter().map(|g| (g - mean).round() as i32).collect();
        eprintln!("{name}: band gain around {mean:+.1} dB: {spread:?}");
        assert!(
            gains
                .iter()
                .all(|g| (g - mean).abs() <= MAX_STATIC_RIPPLE_DB),
            "{name}: {spread:?}"
        );
    }
}

/// Candidate settings for the built-in `synth` voice.
#[test]
#[ignore = "measurement; run explicitly in release mode"]
fn print_synth_candidates() {
    let (input, fricatives, _) = utterance();
    for (bands, carrier, noise, release) in [
        (24.0, 130.0, 0.1, 25.0),
        (24.0, 130.0, 0.0, 15.0),
        (32.0, 130.0, 0.0, 15.0),
        (32.0, 110.0, 0.0, 15.0),
        (32.0, 110.0, 0.05, 10.0),
        (32.0, 150.0, 0.0, 15.0),
    ] {
        let output = vocode(&input, |params| {
            params.bands.set(bands);
            params.carrier_hz.set(carrier);
            params.noise.set(noise);
            params.release_ms.set(release);
        });
        let result = intelligibility(&input, &output, &fricatives);
        eprintln!(
            "bands {bands}, carrier {carrier}, noise {noise}, release {release}: correlation {:.3}, distance {:.2} dB, fricative high {:+.2} dB, fricative level {:+.2} dB",
            result.envelope_correlation,
            result.spectral_distance_db,
            result.fricative_high_share_change_db,
            result.fricative_level_change_db
        );
    }
}
