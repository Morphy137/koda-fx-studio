//! Frequency-response tests for the biquad designs and the 8-band EQ.
//!
//! The reference is the analog prototype of the RBJ cookbook, warped with the bilinear
//! transform (`s = j * tan(w / 2) / tan(w0 / 2)`). It is derived independently of the
//! coefficient formulas in `fs_dsp::biquad`. The measured value comes from running real
//! sines through the filter and demodulating the steady state.

mod common;

use common::{SAMPLE_RATE_HZ, prepare, run};
use fs_dsp::biquad::{Biquad, BiquadCoefficients, BiquadFilterKind};
use fs_dsp::eq::{EQ_BAND_COUNT, EqBandParams, ParametricEq};
use fs_dsp::processor::Processor;
use std::f64::consts::{FRAC_1_SQRT_2, TAU};

/// Measurements may differ from the analytic response by this much.
const TOLERANCE_DB: f64 = 0.05;
/// Below this the measurement is limited by rounding, not by the design.
const DEEP_NULL_DB: f64 = -50.0;
const SETTLE_FRAMES: usize = 48_000;
/// One second: an exact number of periods for every integer frequency.
const MEASURE_FRAMES: usize = 48_000;
const TEST_AMPLITUDE: f32 = 0.1;

/// `c2 s^2 + c1 s + c0` evaluated at `s = j x`, as `(re, im)`.
fn quadratic(c2: f64, c1: f64, c0: f64, x: f64) -> (f64, f64) {
    (c0 - c2 * x * x, c1 * x)
}

fn magnitude((re, im): (f64, f64)) -> f64 {
    re.hypot(im)
}

/// Analytic magnitude of an RBJ design in dB at `frequency_hz`.
fn reference_db(
    kind: BiquadFilterKind,
    design_hz: f64,
    q: f64,
    gain_db: f64,
    frequency_hz: f64,
) -> f64 {
    let sample_rate = f64::from(SAMPLE_RATE_HZ);
    let warp = |hz: f64| (std::f64::consts::PI * hz / sample_rate).tan();
    let x = warp(frequency_hz) / warp(design_hz);
    let a = 10.0_f64.powf(gain_db / 40.0);
    let shelf = a.sqrt() / q;
    let (numerator, denominator, scale) = match kind {
        BiquadFilterKind::LowPass => (
            quadratic(0.0, 0.0, 1.0, x),
            quadratic(1.0, 1.0 / q, 1.0, x),
            1.0,
        ),
        BiquadFilterKind::HighPass => (
            quadratic(1.0, 0.0, 0.0, x),
            quadratic(1.0, 1.0 / q, 1.0, x),
            1.0,
        ),
        BiquadFilterKind::BandPass => (
            quadratic(0.0, 1.0 / q, 0.0, x),
            quadratic(1.0, 1.0 / q, 1.0, x),
            1.0,
        ),
        BiquadFilterKind::Notch => (
            quadratic(1.0, 0.0, 1.0, x),
            quadratic(1.0, 1.0 / q, 1.0, x),
            1.0,
        ),
        BiquadFilterKind::Peaking => (
            quadratic(1.0, a / q, 1.0, x),
            quadratic(1.0, 1.0 / (a * q), 1.0, x),
            1.0,
        ),
        BiquadFilterKind::LowShelf => (quadratic(1.0, shelf, a, x), quadratic(a, shelf, 1.0, x), a),
        BiquadFilterKind::HighShelf => {
            (quadratic(a, shelf, 1.0, x), quadratic(1.0, shelf, a, x), a)
        }
    };
    20.0 * (scale * magnitude(numerator) / magnitude(denominator)).log10()
}

/// Amplitude of the component at `frequency_hz` in the last `MEASURE_FRAMES` samples.
fn amplitude_at(output: &[f32], frequency_hz: f64) -> f64 {
    let tail = &output[output.len() - MEASURE_FRAMES..];
    let (mut cosine, mut sine) = (0.0, 0.0);
    for (n, sample) in tail.iter().enumerate() {
        let phase = TAU * frequency_hz * n as f64 / f64::from(SAMPLE_RATE_HZ);
        cosine += f64::from(*sample) * phase.cos();
        sine += f64::from(*sample) * phase.sin();
    }
    2.0 / MEASURE_FRAMES as f64 * cosine.hypot(sine)
}

fn gain_db_between(output: &[f32], frequency_hz: f64) -> f64 {
    20.0 * (amplitude_at(output, frequency_hz) / f64::from(TEST_AMPLITUDE)).log10()
}

fn test_signal(frequency_hz: f64) -> Vec<f32> {
    common::sine(
        frequency_hz as f32,
        TEST_AMPLITUDE,
        SETTLE_FRAMES + MEASURE_FRAMES,
    )
}

fn measure_biquad(coefficients: BiquadCoefficients, frequency_hz: f64) -> f64 {
    let mut biquad = Biquad::new(coefficients);
    let mut signal = test_signal(frequency_hz);
    biquad.process_block(&mut signal);
    gain_db_between(&signal, frequency_hz)
}

/// Frequencies around the design frequency, kept inside `20 Hz..=20 kHz`.
fn probe_frequencies(design_hz: f64) -> Vec<f64> {
    [0.1, 0.25, 0.5, 0.8, 1.0, 1.25, 2.0, 4.0]
        .iter()
        .map(|ratio| (design_hz * ratio).round())
        .filter(|hz| (20.0..=20_000.0).contains(hz))
        .collect()
}

fn assert_close(actual: f64, expected: f64, context: &str) {
    assert!(
        (actual - expected).abs() <= TOLERANCE_DB,
        "{context}: measured {actual:.3} dB, expected {expected:.3} dB"
    );
}

struct Design {
    kind: BiquadFilterKind,
    design_hz: f64,
    q: f64,
    gain_db: f64,
}

fn designs() -> Vec<Design> {
    let mut designs = Vec::new();
    for design_hz in [100.0, 1_000.0, 8_000.0] {
        for q in [FRAC_1_SQRT_2, 1.0, 3.0] {
            for kind in [
                BiquadFilterKind::LowPass,
                BiquadFilterKind::HighPass,
                BiquadFilterKind::BandPass,
                BiquadFilterKind::Notch,
            ] {
                designs.push(Design {
                    kind,
                    design_hz,
                    q,
                    gain_db: 0.0,
                });
            }
            for gain_db in [-12.0, -4.5, 6.0, 15.0] {
                for kind in [
                    BiquadFilterKind::Peaking,
                    BiquadFilterKind::LowShelf,
                    BiquadFilterKind::HighShelf,
                ] {
                    designs.push(Design {
                        kind,
                        design_hz,
                        q,
                        gain_db,
                    });
                }
            }
        }
    }
    designs
}

#[test]
fn every_biquad_design_matches_the_rbj_response_when_measured_with_sines() {
    for design in designs() {
        let coefficients = BiquadCoefficients::design(
            design.kind,
            SAMPLE_RATE_HZ,
            design.design_hz as f32,
            design.q as f32,
            design.gain_db as f32,
        );
        for frequency_hz in probe_frequencies(design.design_hz) {
            let expected = reference_db(
                design.kind,
                design.design_hz,
                design.q,
                design.gain_db,
                frequency_hz,
            );
            if expected < DEEP_NULL_DB {
                // Float rounding dominates a null; `key_points...` checks the notch depth.
                continue;
            }
            let context = format!(
                "{:?} f0={} Q={} gain={} at {} Hz",
                design.kind, design.design_hz, design.q, design.gain_db, frequency_hz
            );
            assert_close(
                measure_biquad(coefficients, frequency_hz),
                expected,
                &context,
            );
            assert_close(
                f64::from(coefficients.magnitude_db(frequency_hz as f32, SAMPLE_RATE_HZ)),
                expected,
                &format!("magnitude_db, {context}"),
            );
        }
    }
}

#[test]
fn key_points_of_each_design_hit_their_textbook_values() {
    let design =
        |kind, q, gain_db| BiquadCoefficients::design(kind, SAMPLE_RATE_HZ, 1_000.0, q, gain_db);
    let at_f0 = |coefficients: BiquadCoefficients| measure_biquad(coefficients, 1_000.0);

    // Butterworth corner: -3.01 dB for both pass filters.
    let butterworth = -10.0 * 2.0_f64.log10();
    let q = FRAC_1_SQRT_2 as f32;
    assert_close(
        at_f0(design(BiquadFilterKind::LowPass, q, 0.0)),
        butterworth,
        "LPF corner",
    );
    assert_close(
        at_f0(design(BiquadFilterKind::HighPass, q, 0.0)),
        butterworth,
        "HPF corner",
    );
    // Resonance: the gain at the corner of a pass filter equals Q.
    let resonant = 20.0 * 3.0_f64.log10();
    assert_close(
        at_f0(design(BiquadFilterKind::LowPass, 3.0, 0.0)),
        resonant,
        "LPF Q=3",
    );
    // The bell reaches its gain exactly at the centre; the shelves reach half of it.
    for gain_db in [-9.0_f32, 7.0] {
        let gain = f64::from(gain_db);
        assert_close(
            at_f0(design(BiquadFilterKind::Peaking, 1.4, gain_db)),
            gain,
            "bell centre",
        );
        assert_close(
            at_f0(design(BiquadFilterKind::LowShelf, 0.8, gain_db)),
            gain / 2.0,
            "low shelf f0",
        );
        assert_close(
            at_f0(design(BiquadFilterKind::HighShelf, 0.8, gain_db)),
            gain / 2.0,
            "high shelf f0",
        );
    }
    // Shelves settle at their gain well away from the corner and at 0 dB on the other side.
    let low_shelf = design(BiquadFilterKind::LowShelf, 0.8, 9.0);
    assert_close(measure_biquad(low_shelf, 20.0), 9.0, "low shelf plateau");
    assert_close(
        measure_biquad(low_shelf, 16_000.0),
        0.0,
        "low shelf stop side",
    );
    let high_shelf = design(BiquadFilterKind::HighShelf, 0.8, -9.0);
    assert_close(
        measure_biquad(high_shelf, 20.0),
        0.0,
        "high shelf stop side",
    );
    assert_close(
        measure_biquad(high_shelf, 16_000.0),
        -9.0,
        "high shelf plateau",
    );
    // Band-pass peaks at 0 dB; the notch is deep at the centre.
    assert_close(
        at_f0(design(BiquadFilterKind::BandPass, 2.0, 0.0)),
        0.0,
        "band-pass peak",
    );
    assert!(at_f0(design(BiquadFilterKind::Notch, 2.0, 0.0)) < -60.0);
}

#[test]
fn zero_db_bell_and_shelves_are_bit_exact_identities() {
    for kind in [
        BiquadFilterKind::Peaking,
        BiquadFilterKind::LowShelf,
        BiquadFilterKind::HighShelf,
    ] {
        let coefficients = BiquadCoefficients::design(kind, SAMPLE_RATE_HZ, 1_000.0, 1.0, 0.0);
        assert!(coefficients.is_identity(), "{kind:?}");
    }
}

// -- 8-band equaliser ----------------------------------------------------------------

#[derive(Clone, Copy)]
struct BandSpec {
    enabled: bool,
    kind: BiquadFilterKind,
    frequency_hz: f64,
    gain_db: f64,
    q: f64,
}

const fn band(
    enabled: bool,
    kind: BiquadFilterKind,
    frequency_hz: f64,
    gain_db: f64,
    q: f64,
) -> BandSpec {
    BandSpec {
        enabled,
        kind,
        frequency_hz,
        gain_db,
        q,
    }
}

fn apply_band(params: &EqBandParams, spec: &BandSpec) {
    params.enabled.set(spec.enabled);
    params.kind.set(spec.kind);
    params.frequency_hz.set(spec.frequency_hz as f32);
    params.gain_db.set(spec.gain_db as f32);
    params.q.set(spec.q as f32);
}

/// Expected total response of the enabled bands, in dB.
fn expected_eq_db(bands: &[BandSpec], frequency_hz: f64) -> f64 {
    bands
        .iter()
        .filter(|spec| spec.enabled)
        .map(|spec| {
            reference_db(
                spec.kind,
                spec.frequency_hz,
                spec.q,
                spec.gain_db,
                frequency_hz,
            )
        })
        .sum()
}

fn measure_eq(eq: &mut ParametricEq, frequency_hz: f64) -> f64 {
    eq.reset();
    let signal = test_signal(frequency_hz);
    let mut buffer = prepare(eq, 1);
    let output = run(eq, &mut buffer, &signal, &[480], |_| {});
    gain_db_between(&output, frequency_hz)
}

fn configured_eq(bands: &[BandSpec]) -> ParametricEq {
    assert_eq!(bands.len(), EQ_BAND_COUNT);
    let eq = ParametricEq::new();
    for (index, spec) in bands.iter().enumerate() {
        apply_band(&eq.band_params(index).expect("band exists"), spec);
    }
    eq
}

const EQ_PROBES_HZ: [f64; 17] = [
    20.0, 40.0, 80.0, 150.0, 300.0, 600.0, 1_000.0, 1_500.0, 2_500.0, 3_800.0, 5_000.0, 7_000.0,
    8_000.0, 10_000.0, 14_000.0, 18_000.0, 20_000.0,
];

fn assert_eq_matches_reference(bands: [BandSpec; EQ_BAND_COUNT], label: &str) {
    let mut eq = configured_eq(&bands);
    let settings = eq.settings();
    let frequencies: Vec<f32> = EQ_PROBES_HZ.iter().map(|hz| *hz as f32).collect();
    let mut curve = vec![0.0_f32; frequencies.len()];
    ParametricEq::response_db(&settings, &frequencies, SAMPLE_RATE_HZ, &mut curve);

    for (frequency_hz, curve_db) in EQ_PROBES_HZ.iter().zip(&curve) {
        let expected = expected_eq_db(&bands, *frequency_hz);
        let context = format!("{label} at {frequency_hz} Hz");
        assert_close(measure_eq(&mut eq, *frequency_hz), expected, &context);
        assert_close(
            f64::from(*curve_db),
            expected,
            &format!("response_db, {context}"),
        );
    }
}

#[test]
fn eq_with_a_typical_voice_curve_matches_the_sum_of_its_bands() {
    use BiquadFilterKind::{HighPass, HighShelf, LowPass, LowShelf, Peaking};
    assert_eq_matches_reference(
        [
            band(true, HighPass, 80.0, 0.0, FRAC_1_SQRT_2),
            band(true, LowShelf, 150.0, 4.0, 0.8),
            band(true, Peaking, 300.0, -3.0, 1.4),
            band(true, Peaking, 1_000.0, 6.0, 2.0),
            band(true, Peaking, 3_000.0, -5.0, 0.8),
            band(true, Peaking, 5_000.0, 3.0, 3.0),
            band(true, HighShelf, 8_000.0, 5.0, 0.7),
            band(true, LowPass, 16_000.0, 0.0, FRAC_1_SQRT_2),
        ],
        "voice curve",
    );
}

#[test]
fn eq_with_extreme_gains_matches_the_sum_of_its_bands() {
    use BiquadFilterKind::{HighShelf, LowShelf, Peaking};
    assert_eq_matches_reference(
        [
            band(true, LowShelf, 100.0, 24.0, 0.7),
            band(true, Peaking, 250.0, -24.0, 0.5),
            band(true, Peaking, 800.0, 12.0, 8.0),
            band(true, Peaking, 1_800.0, -12.0, 8.0),
            band(true, Peaking, 3_800.0, 24.0, 1.0),
            band(true, Peaking, 7_000.0, -24.0, 2.0),
            band(true, Peaking, 12_000.0, 10.0, 4.0),
            band(true, HighShelf, 10_000.0, -24.0, 0.7),
        ],
        "extreme gains",
    );
}

#[test]
fn eq_ignores_disabled_bands_and_defaults_to_a_gentle_high_pass() {
    use BiquadFilterKind::{HighPass, Peaking};
    // Only band 1 (high-pass) and band 4 (bell) enabled.
    let mut bands = [band(false, Peaking, 1_000.0, 12.0, 1.0); EQ_BAND_COUNT];
    bands[0] = band(true, HighPass, 120.0, 0.0, 1.0);
    bands[3] = band(true, Peaking, 2_000.0, -8.0, 1.0);
    assert_eq_matches_reference(bands, "two bands enabled");

    // Factory defaults: 80 Hz high-pass, all gains 0 dB.
    let mut eq = ParametricEq::new();
    assert_close(measure_eq(&mut eq, 1_000.0), 0.0, "default mid band");
    assert_close(
        measure_eq(&mut eq, 20.0),
        expected_default_high_pass_db(20.0),
        "default 20 Hz",
    );
    assert!(measure_eq(&mut eq, 20.0) < -10.0);
}

fn expected_default_high_pass_db(frequency_hz: f64) -> f64 {
    reference_db(
        BiquadFilterKind::HighPass,
        80.0,
        FRAC_1_SQRT_2,
        0.0,
        frequency_hz,
    )
}

#[test]
fn eq_response_does_not_depend_on_the_block_size() {
    use BiquadFilterKind::{HighShelf, Peaking};
    let bands = [
        band(true, Peaking, 500.0, 6.0, 1.0),
        band(true, HighShelf, 6_000.0, -6.0, 0.7),
        band(false, Peaking, 1_000.0, 0.0, 1.0),
        band(false, Peaking, 1_000.0, 0.0, 1.0),
        band(false, Peaking, 1_000.0, 0.0, 1.0),
        band(false, Peaking, 1_000.0, 0.0, 1.0),
        band(false, Peaking, 1_000.0, 0.0, 1.0),
        band(false, Peaking, 1_000.0, 0.0, 1.0),
    ];
    let signal = test_signal(700.0);
    let mut reference = None;
    for block_sizes in [&[480][..], &[1][..], &[1024][..], &[7, 33, 500, 1][..]] {
        let mut eq = configured_eq(&bands);
        let mut buffer = prepare(&mut eq, 1);
        let output = run(&mut eq, &mut buffer, &signal, block_sizes, |_| {});
        match &reference {
            None => reference = Some(output),
            Some(expected) => {
                let worst = expected
                    .iter()
                    .zip(&output)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0_f32, f32::max);
                assert!(worst < 1e-5, "block sizes {block_sizes:?}: {worst}");
            }
        }
    }
    let output = reference.expect("at least one run");
    assert_close(
        gain_db_between(&output, 700.0),
        expected_eq_db(&bands, 700.0),
        "700 Hz",
    );
}
