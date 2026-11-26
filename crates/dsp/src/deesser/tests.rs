use super::*;
use crate::envelope::test_support::{
    MAX_BLOCK_FRAMES, Noise, SAMPLE_RATE, max_difference, run_blocks, sine, spec,
};
use std::f32::consts::TAU;

const SECOND: usize = SAMPLE_RATE as usize;
/// Frames averaged for steady-state measurements (whole cycles of every test tone).
const MEASURE_FRAMES: usize = 4_800;
const SIBILANT_HZ: f32 = 7_000.0;
const LOW_HZ: f32 = 300.0;
const TONE_AMPLITUDE: f32 = 0.1;
const TOLERANCE_DB: f32 = 0.3;

fn prepared(channels: usize, sample_rate: f32) -> DeEsser {
    let mut de_esser = DeEsser::new();
    de_esser.params().frequency_hz.set(SIBILANT_HZ);
    de_esser.prepare(&spec(channels, sample_rate));
    de_esser
}

fn mono(samples: Vec<f32>) -> Vec<Vec<f32>> {
    vec![samples]
}

fn rms(signal: &[f32]) -> f32 {
    let power: f64 = signal.iter().map(|s| f64::from(*s).powi(2)).sum();
    (power / signal.len() as f64).sqrt() as f32
}

fn to_db(ratio: f32) -> f32 {
    20.0 * ratio.max(1e-12).log10()
}

/// Amplitude of the component at `frequency_hz` over `signal` (whole cycles).
fn component_amplitude(signal: &[f32], frequency_hz: f32, sample_rate: f32) -> f32 {
    let (mut sin_sum, mut cos_sum) = (0.0_f64, 0.0_f64);
    for (n, sample) in signal.iter().enumerate() {
        let phase = f64::from(TAU) * f64::from(frequency_hz) * n as f64 / f64::from(sample_rate);
        sin_sum += f64::from(*sample) * phase.sin();
        cos_sum += f64::from(*sample) * phase.cos();
    }
    (2.0 * (sin_sum.powi(2) + cos_sum.powi(2)).sqrt() / signal.len() as f64) as f32
}

/// Level change in dB of the last [`MEASURE_FRAMES`] of `output` against `input`.
fn settled_change_db(input: &[f32], output: &[f32]) -> f32 {
    let tail = input.len() - MEASURE_FRAMES;
    to_db(rms(&output[tail..]) / rms(&input[tail..]))
}

fn steady_tone_change_db(frequency_hz: f32, amplitude: f32, de_esser: &mut DeEsser) -> f32 {
    let input = sine(SECOND / 2, amplitude, frequency_hz, SAMPLE_RATE);
    let output = run_blocks(de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
    settled_change_db(&input, &output[0])
}

#[test]
fn defaults_and_ranges_match_the_documentation() {
    let params = DeEsserParams::new();
    assert_eq!(params.frequency_hz.get(), 6_500.0);
    assert_eq!(params.threshold_db.get(), -30.0);
    assert_eq!(params.ratio.get(), 4.0);
    assert_eq!(params.range_db.get(), 12.0);
    assert_eq!(params.attack_ms.get(), 1.0);
    assert_eq!(params.release_ms.get(), 60.0);
    assert!(!params.listen.get());
    params.frequency_hz.set(100_000.0);
    params.threshold_db.set(-100.0);
    params.ratio.set(0.1);
    params.range_db.set(99.0);
    assert_eq!(params.frequency_hz.get(), 12_000.0);
    assert_eq!(params.threshold_db.get(), -60.0);
    assert_eq!(params.ratio.get(), 1.0);
    assert_eq!(params.range_db.get(), 24.0);
    assert_eq!(DeEsser::new().latency_frames(), 0);
}

#[test]
fn a_sibilant_tone_is_reduced_by_the_expected_amount() {
    // -20 dBFS peak against a -30 dB threshold at ratio 4:1: the band passes
    // the centre frequency at 0 dB, so the reduction is 10 * (1 - 1/4) = 7.5 dB.
    let mut de_esser = prepared(1, SAMPLE_RATE);
    let change = steady_tone_change_db(SIBILANT_HZ, TONE_AMPLITUDE, &mut de_esser);
    assert!(
        (change + 7.5).abs() < TOLERANCE_DB,
        "changed by {change} dB"
    );
    let published = de_esser.params().gain_reduction_db();
    assert!((published - 7.5).abs() < TOLERANCE_DB, "meter {published}");
}

#[test]
fn a_low_tone_at_the_same_level_is_left_untouched() {
    let mut de_esser = prepared(1, SAMPLE_RATE);
    let input = sine(SECOND / 2, TONE_AMPLITUDE, LOW_HZ, SAMPLE_RATE);
    let output = run_blocks(&mut de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
    assert_eq!(max_difference(&input, &output[0]), 0.0);
    assert_eq!(de_esser.params().gain_reduction_db(), 0.0);
}

#[test]
fn low_frequencies_are_unchanged_while_sibilance_is_being_reduced() {
    const LOW_AMPLITUDE: f32 = 0.3;
    let mut de_esser = prepared(1, SAMPLE_RATE);
    de_esser.params().range_db.set(RANGE_MAX_DB);
    let input: Vec<f32> = sine(SECOND / 2, LOW_AMPLITUDE, LOW_HZ, SAMPLE_RATE)
        .iter()
        .zip(sine(SECOND / 2, 0.3, SIBILANT_HZ, SAMPLE_RATE))
        .map(|(low, high)| low + high)
        .collect();
    let output = run_blocks(&mut de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
    let tail = input.len() - MEASURE_FRAMES;
    let low_change = to_db(
        component_amplitude(&output[0][tail..], LOW_HZ, SAMPLE_RATE)
            / component_amplitude(&input[tail..], LOW_HZ, SAMPLE_RATE),
    );
    let high_change = to_db(
        component_amplitude(&output[0][tail..], SIBILANT_HZ, SAMPLE_RATE)
            / component_amplitude(&input[tail..], SIBILANT_HZ, SAMPLE_RATE),
    );
    assert!(low_change.abs() < 0.01, "300 Hz changed by {low_change} dB");
    assert!(high_change < -10.0, "7 kHz changed by {high_change} dB");
}

#[test]
fn reduction_is_capped_by_the_range() {
    for range_db in [3.0, 6.0, 12.0] {
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let params = de_esser.params();
        params.threshold_db.set(THRESHOLD_MIN_DB);
        params.ratio.set(RATIO_MAX);
        params.range_db.set(range_db);
        let change = steady_tone_change_db(SIBILANT_HZ, 0.5, &mut de_esser);
        assert!(
            (change + range_db).abs() < TOLERANCE_DB,
            "range {range_db}: changed by {change} dB"
        );
        assert!(params.gain_reduction_db() <= range_db + 1.0e-3);
    }
}

#[test]
fn zero_range_or_unity_ratio_is_bit_exact() {
    let loud = sine(SECOND / 4, 0.5, SIBILANT_HZ, SAMPLE_RATE);
    for configure in [
        (|params: &DeEsserParams| params.range_db.set(0.0)) as fn(&DeEsserParams),
        |params| params.ratio.set(RATIO_MIN),
        |params| params.threshold_db.set(0.0),
    ] {
        let mut de_esser = prepared(1, SAMPLE_RATE);
        configure(&de_esser.params());
        let output = run_blocks(&mut de_esser, &mono(loud.clone()), MAX_BLOCK_FRAMES);
        assert!(
            loud.iter()
                .zip(&output[0])
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }
}

#[test]
fn idle_path_below_the_threshold_is_bit_exact() {
    let mut de_esser = prepared(2, SAMPLE_RATE);
    let mut noise = Noise::new(7);
    let input = vec![
        noise.samples(SECOND / 2, 0.01),
        noise.samples(SECOND / 2, 0.01),
    ];
    let output = run_blocks(&mut de_esser, &input, MAX_BLOCK_FRAMES);
    for (channel, samples) in input.iter().enumerate() {
        assert!(
            samples
                .iter()
                .zip(&output[channel])
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "channel {channel} changed"
        );
    }
}

#[test]
fn reconstruction_error_stays_within_two_f32_roundings() {
    let mut band_filter = Biquad::new(BiquadCoefficients::band_pass(
        SAMPLE_RATE,
        FREQUENCY_DEFAULT_HZ,
        SIBILANCE_BAND_Q,
    ));
    let input = Noise::new(11).samples(SECOND, 1.0);
    let worst = input
        .iter()
        .map(|&sample| {
            let band = band_filter.process_sample(sample);
            ((sample - band) + band - sample).abs()
        })
        .fold(0.0_f32, f32::max);
    assert!(worst < 2.0e-7, "worst reconstruction error {worst}");
}

#[test]
fn attack_follows_the_attack_time_constant() {
    const ATTACK_MS: f32 = 5.0;
    let mut de_esser = prepared(1, SAMPLE_RATE);
    let params = de_esser.params();
    params.attack_ms.set(ATTACK_MS);
    let input = sine(SECOND / 4, TONE_AMPLITUDE, SIBILANT_HZ, SAMPLE_RATE);
    let mut buffer = AudioBuffer::new(1, 1);
    let mut reduction_at_attack_time = 0.0;
    let attack_frames = (ATTACK_MS * SAMPLE_RATE / 1_000.0) as usize;
    for (index, sample) in input.iter().enumerate() {
        buffer.channel_mut(0)[0] = *sample;
        de_esser.process(&mut buffer);
        if index + 1 == attack_frames {
            reduction_at_attack_time = params.gain_reduction_db();
        }
    }
    let settled = params.gain_reduction_db();
    let fraction = reduction_at_attack_time / settled;
    assert!(
        (0.5..=0.75).contains(&fraction),
        "reached {fraction} of the final reduction after one time constant"
    );
}

#[test]
fn release_follows_the_release_time_constant() {
    const RELEASE_MS: f32 = 60.0;
    let mut de_esser = prepared(1, SAMPLE_RATE);
    let params = de_esser.params();
    params.release_ms.set(RELEASE_MS);
    let tone = sine(SECOND / 4, TONE_AMPLITUDE, SIBILANT_HZ, SAMPLE_RATE);
    run_blocks(&mut de_esser, &mono(tone), MAX_BLOCK_FRAMES);
    let settled = params.gain_reduction_db();
    let release_frames = (RELEASE_MS * SAMPLE_RATE / 1_000.0) as usize;
    let mut buffer = AudioBuffer::new(1, 1);
    let mut reduction_at_release_time = 0.0;
    for index in 0..release_frames {
        buffer.channel_mut(0)[0] = 0.0;
        de_esser.process(&mut buffer);
        if index + 1 == release_frames {
            reduction_at_release_time = params.gain_reduction_db();
        }
    }
    let fraction = reduction_at_release_time / settled;
    assert!(
        (0.25..=0.5).contains(&fraction),
        "fell to {fraction} of the reduction after one release time"
    );
}

#[test]
fn listen_outputs_only_the_sibilance_band_and_keeps_metering() {
    let mut de_esser = prepared(1, SAMPLE_RATE);
    let params = de_esser.params();
    params.listen.set(true);
    let low_change = steady_tone_change_db(LOW_HZ, 0.3, &mut de_esser);
    assert!(
        low_change < -25.0,
        "300 Hz leaked through at {low_change} dB"
    );
    let mut de_esser = self::prepared(1, SAMPLE_RATE);
    let params = de_esser.params();
    params.listen.set(true);
    let high_change = steady_tone_change_db(SIBILANT_HZ, TONE_AMPLITUDE, &mut de_esser);
    assert!(
        high_change.abs() < 0.1,
        "band changed the level by {high_change} dB"
    );
    assert!(
        params.gain_reduction_db() > 5.0,
        "meter stopped in listen mode"
    );
}

#[test]
fn band_is_centred_on_the_frequency_parameter() {
    let response = |centre: f32, probe: f32| {
        BiquadCoefficients::band_pass(SAMPLE_RATE, centre, SIBILANCE_BAND_Q)
            .magnitude_db(probe, SAMPLE_RATE)
    };
    for centre in [FREQUENCY_MIN_HZ, FREQUENCY_DEFAULT_HZ, FREQUENCY_MAX_HZ] {
        assert!(response(centre, centre).abs() < 0.01);
        assert!(response(centre, centre * 2.0) < -3.0);
        assert!(response(centre, centre / 2.0) < -3.0);
    }
}

#[test]
fn frequency_parameter_moves_the_sensitive_band() {
    let mut de_esser = prepared(1, SAMPLE_RATE);
    de_esser.params().frequency_hz.set(4_000.0);
    // Let the glide finish: the first control period after the change starts it.
    run_blocks(
        &mut de_esser,
        &mono(vec![0.0; SECOND / 4]),
        MAX_BLOCK_FRAMES,
    );
    let at_old_centre = steady_tone_change_db(SIBILANT_HZ, TONE_AMPLITUDE, &mut de_esser);
    let at_new_centre = steady_tone_change_db(4_000.0, TONE_AMPLITUDE, &mut de_esser);
    assert!(
        at_new_centre < at_old_centre - 1.0,
        "{at_new_centre} vs {at_old_centre}"
    );
    assert!(
        (at_new_centre + 7.5).abs() < TOLERANCE_DB,
        "{at_new_centre}"
    );
}

#[test]
fn frequency_sweeps_do_not_click() {
    let mut de_esser = prepared(1, SAMPLE_RATE);
    let params = de_esser.params();
    let input = sine(SECOND, 0.2, 5_000.0, SAMPLE_RATE);
    let mut buffer = AudioBuffer::new(1, MAX_BLOCK_FRAMES);
    let mut previous = 0.0_f32;
    let mut largest_step = 0.0_f32;
    for (block_index, chunk) in input.chunks(MAX_BLOCK_FRAMES).enumerate() {
        params.frequency_hz.set(if block_index % 8 < 4 {
            3_500.0
        } else {
            11_000.0
        });
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        de_esser.process(&mut buffer);
        for sample in buffer.channel(0) {
            largest_step = largest_step.max((sample - previous).abs());
            previous = *sample;
        }
    }
    // The input itself steps by at most 0.2 * 2 pi * 5 kHz / 48 kHz = 0.13.
    assert!(largest_step < 0.2, "largest step {largest_step}");
}

#[test]
fn stereo_channels_share_one_reduction() {
    let mut de_esser = prepared(2, SAMPLE_RATE);
    let loud = sine(SECOND / 2, 0.3, SIBILANT_HZ, SAMPLE_RATE);
    let quiet = sine(SECOND / 2, 0.01, SIBILANT_HZ, SAMPLE_RATE);
    let output = run_blocks(
        &mut de_esser,
        &[loud.clone(), quiet.clone()],
        MAX_BLOCK_FRAMES,
    );
    let loud_change = settled_change_db(&loud, &output[0]);
    let quiet_change = settled_change_db(&quiet, &output[1]);
    assert!(
        (loud_change - quiet_change).abs() < 0.05,
        "{loud_change} vs {quiet_change}"
    );
    assert!(quiet_change < -10.0);
}

#[test]
fn identical_channels_match_mono_exactly() {
    let mut noise = Noise::new(3);
    let signal: Vec<f32> = noise
        .samples(SECOND / 2, 0.4)
        .iter()
        .zip(sine(SECOND / 2, 0.3, SIBILANT_HZ, SAMPLE_RATE))
        .map(|(a, b)| a + b)
        .collect();
    let mono_output = run_blocks(&mut prepared(1, SAMPLE_RATE), &mono(signal.clone()), 480);
    let stereo_output = run_blocks(
        &mut prepared(2, SAMPLE_RATE),
        &[signal.clone(), signal],
        480,
    );
    assert_eq!(mono_output[0], stereo_output[0]);
    assert_eq!(mono_output[0], stereo_output[1]);
}

#[test]
fn output_is_independent_of_block_size() {
    let mut noise = Noise::new(5);
    let signal: Vec<f32> = noise
        .samples(SECOND, 0.2)
        .iter()
        .zip(sine(SECOND, 0.3, SIBILANT_HZ, SAMPLE_RATE))
        .enumerate()
        .map(|(n, (a, b))| a + if (n / 4_800) % 2 == 0 { b } else { 0.0 })
        .collect();
    let reference = run_blocks(&mut prepared(1, SAMPLE_RATE), &mono(signal.clone()), 480);
    for block in [1, 7, 33, 64, 480] {
        let output = run_blocks(&mut prepared(1, SAMPLE_RATE), &mono(signal.clone()), block);
        assert_eq!(
            max_difference(&reference[0], &output[0]),
            0.0,
            "block {block}"
        );
    }
}

#[test]
fn other_sample_rates_reduce_by_the_same_amount() {
    for sample_rate in [44_100.0_f32, 96_000.0] {
        let mut de_esser = prepared(1, sample_rate);
        let frames = (sample_rate / 2.0) as usize;
        let input = sine(frames, TONE_AMPLITUDE, SIBILANT_HZ, sample_rate);
        let output = run_blocks(&mut de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
        let tail = frames - (sample_rate / 10.0) as usize;
        let change = to_db(rms(&output[0][tail..]) / rms(&input[tail..]));
        assert!(
            (change + 7.5).abs() < TOLERANCE_DB,
            "{sample_rate} Hz: {change} dB"
        );
    }
}

#[test]
fn long_silence_leaves_no_denormals_and_exact_pass_through() {
    let mut de_esser = prepared(1, SAMPLE_RATE);
    let burst = sine(SECOND / 4, 0.8, SIBILANT_HZ, SAMPLE_RATE);
    run_blocks(&mut de_esser, &mono(burst), MAX_BLOCK_FRAMES);
    let silence = vec![0.0_f32; 5 * SECOND];
    let output = run_blocks(&mut de_esser, &mono(silence), MAX_BLOCK_FRAMES);
    assert!(output[0].iter().all(|s| *s == 0.0 || s.is_normal()));
    assert!(output[0][4 * SECOND..].iter().all(|s| *s == 0.0));
    assert_eq!(de_esser.params().gain_reduction_db(), 0.0);
}

#[test]
fn output_stays_finite_and_recovers_after_hostile_input() {
    let mut de_esser = prepared(1, SAMPLE_RATE);
    let mut input = Noise::new(9).samples(4_096, 0.5);
    input[10] = f32::NAN;
    input[500] = f32::INFINITY;
    input[900] = f32::NEG_INFINITY;
    input[1_200] = 1.0e9;
    let output = run_blocks(&mut de_esser, &mono(input), MAX_BLOCK_FRAMES);
    let calm = Noise::new(10).samples(4_096, 0.1);
    let calm_output = run_blocks(&mut de_esser, &mono(calm), MAX_BLOCK_FRAMES);
    assert!(output[0][1_300..].iter().all(|s| s.is_finite()));
    assert!(calm_output[0].iter().all(|s| s.is_finite()));
}

#[test]
fn extreme_settings_keep_the_output_finite() {
    let mut de_esser = prepared(2, SAMPLE_RATE);
    let params = de_esser.params();
    params.threshold_db.set(THRESHOLD_MIN_DB);
    params.ratio.set(RATIO_MAX);
    params.range_db.set(RANGE_MAX_DB);
    params.attack_ms.set(ATTACK_MIN_MS);
    params.release_ms.set(RELEASE_MIN_MS);
    let mut noise = Noise::new(13);
    let input = vec![
        noise.samples(SECOND / 2, 1.0),
        noise.samples(SECOND / 2, 1.0),
    ];
    let output = run_blocks(&mut de_esser, &input, MAX_BLOCK_FRAMES);
    assert!(output.iter().flatten().all(|s| s.is_finite()));
}

#[test]
fn reset_restores_the_initial_behaviour_exactly() {
    let mut de_esser = prepared(1, SAMPLE_RATE);
    let input = sine(SECOND / 4, 0.3, SIBILANT_HZ, SAMPLE_RATE);
    let first = run_blocks(&mut de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
    run_blocks(
        &mut de_esser,
        &mono(Noise::new(1).samples(SECOND / 4, 0.5)),
        100,
    );
    de_esser.reset();
    let second = run_blocks(&mut de_esser, &mono(input), MAX_BLOCK_FRAMES);
    assert_eq!(first, second);
}

#[test]
fn oversized_and_empty_blocks_never_panic() {
    let mut de_esser = prepared(2, SAMPLE_RATE);
    let mut buffer = AudioBuffer::new(2, 2_000);
    for frames in [0, 1, 31, 32, 33, 2_000] {
        buffer.set_frames(frames);
        buffer.channel_mut(0).fill(0.2);
        buffer.channel_mut(1).fill(0.2);
        de_esser.process(&mut buffer);
    }
}

/// Prints measured figures; run with `--ignored --nocapture`.
#[test]
#[ignore = "prints figures for the report"]
fn print_measured_figures() {
    let mut band_filter = Biquad::new(BiquadCoefficients::band_pass(
        SAMPLE_RATE,
        FREQUENCY_DEFAULT_HZ,
        SIBILANCE_BAND_Q,
    ));
    let input = Noise::new(11).samples(10 * SECOND, 1.0);
    let worst = input
        .iter()
        .map(|&sample| {
            let band = band_filter.process_sample(sample);
            ((sample - band) + band - sample).abs()
        })
        .fold(0.0_f32, f32::max);
    eprintln!("worst band + rest reconstruction error: {worst:e}");
    for range_db in [12.0, 24.0] {
        let mut de_esser = prepared(1, SAMPLE_RATE);
        let params = de_esser.params();
        params.range_db.set(range_db);
        params.threshold_db.set(THRESHOLD_MIN_DB);
        params.ratio.set(RATIO_MAX);
        let input: Vec<f32> = sine(SECOND / 2, 0.3, LOW_HZ, SAMPLE_RATE)
            .iter()
            .zip(sine(SECOND / 2, 0.3, SIBILANT_HZ, SAMPLE_RATE))
            .map(|(low, high)| low + high)
            .collect();
        let output = run_blocks(&mut de_esser, &mono(input.clone()), MAX_BLOCK_FRAMES);
        let tail = input.len() - MEASURE_FRAMES;
        eprintln!(
            "range {range_db} dB: 300 Hz {:+.4} dB, 7 kHz {:+.2} dB",
            to_db(
                component_amplitude(&output[0][tail..], LOW_HZ, SAMPLE_RATE)
                    / component_amplitude(&input[tail..], LOW_HZ, SAMPLE_RATE)
            ),
            to_db(
                component_amplitude(&output[0][tail..], SIBILANT_HZ, SAMPLE_RATE)
                    / component_amplitude(&input[tail..], SIBILANT_HZ, SAMPLE_RATE)
            ),
        );
    }
}
