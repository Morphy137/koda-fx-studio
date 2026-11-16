//! Behavioural tests of the channel vocoder on synthetic vowels.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::effects::{Vocoder, VocoderParams};
use std::f32::consts::TAU;

const RATE: f32 = 48_000.0;
const BLOCK: usize = 480;

fn spec(channels: usize) -> ProcessSpec {
    ProcessSpec {
        sample_rate: RATE,
        max_block_frames: BLOCK,
        channels,
    }
}

fn prepared(channels: usize) -> (Vocoder, VocoderParams, AudioBuffer) {
    let mut vocoder = Vocoder::new();
    let params = vocoder.params();
    vocoder.prepare(&spec(channels));
    (vocoder, params, AudioBuffer::for_spec(&spec(channels)))
}

/// Harmonic series shaped by three formant peaks, like an open vowel.
fn vowel(n: usize, f0: f32) -> f32 {
    const FORMANTS: [(f32, f32); 3] = [(700.0, 1.0), (1_200.0, 0.7), (2_600.0, 0.4)];
    let t = n as f32 / RATE;
    let mut sum = 0.0;
    let mut harmonic = 1;
    while harmonic as f32 * f0 < 4_000.0 {
        let f = harmonic as f32 * f0;
        let envelope: f32 = FORMANTS
            .iter()
            .map(|&(centre, gain)| gain / (1.0 + ((f - centre) / 150.0).powi(2)))
            .sum();
        sum += envelope / (harmonic as f32).sqrt() * (TAU * f * t).sin();
        harmonic += 1;
    }
    0.2 * sum
}

fn run(vocoder: &mut Vocoder, buffer: &mut AudioBuffer, input: &[f32]) -> Vec<f32> {
    let channels = buffer.channel_count();
    let mut out = Vec::with_capacity(input.len());
    for chunk in input.chunks(BLOCK) {
        buffer.set_frames(chunk.len());
        for channel in 0..channels {
            buffer.channel_mut(channel).copy_from_slice(chunk);
        }
        vocoder.process(buffer);
        out.extend_from_slice(buffer.channel(0));
    }
    out
}

fn rms(signal: &[f32]) -> f32 {
    (signal.iter().map(|s| s * s).sum::<f32>() / signal.len() as f32).sqrt()
}

/// Hann-windowed single-bin power (Goertzel-style direct correlation).
fn bin_power(signal: &[f32], frequency: f32) -> f32 {
    let (mut re, mut im) = (0.0_f64, 0.0_f64);
    let len = signal.len() as f64;
    for (n, &s) in signal.iter().enumerate() {
        let window = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / len).cos();
        let angle = std::f64::consts::TAU * f64::from(frequency) * n as f64 / f64::from(RATE);
        re += f64::from(s) * window * angle.cos();
        im += f64::from(s) * window * angle.sin();
    }
    ((re * re + im * im) / (len * len)) as f32
}

fn vowel_signal(frames: usize, f0: f32) -> Vec<f32> {
    (0..frames).map(|n| vowel(n, f0)).collect()
}

#[test]
fn silence_in_gives_silence_out() {
    for channels in [1, 2] {
        let (mut vocoder, _, mut buffer) = prepared(channels);
        let out = run(&mut vocoder, &mut buffer, &vec![0.0; 48_000]);
        assert!(out.iter().all(|s| s.abs() < 1.0e-6), "{channels} channels");
    }
}

#[test]
fn output_is_finite_for_extreme_parameters_and_hostile_input() {
    let (mut vocoder, params, mut buffer) = prepared(2);
    let corners = [
        (16.0, 50.0, 0.0, 5.0, 1.0),
        (32.0, 500.0, 1.0, 200.0, 1.0),
        (32.0, 50.0, 0.5, 5.0, 0.5),
        (16.0, 500.0, 0.0, 200.0, 0.01),
    ];
    for (round, &(bands, carrier, noise, release, mix)) in corners.iter().enumerate() {
        params.bands.set(bands);
        params.carrier_hz.set(carrier);
        params.noise.set(noise);
        params.release_ms.set(release);
        params.mix.set(mix);
        let input: Vec<f32> = (0..24_000)
            .map(|n| match n % 997 {
                0 => f32::NAN,
                1 => f32::INFINITY,
                2 => f32::NEG_INFINITY,
                3 => 1.0e30,
                4 => -1.0e30,
                _ => vowel(n, 140.0) * 5.0,
            })
            .collect();
        let out = run(&mut vocoder, &mut buffer, &input);
        assert!(out.iter().all(|s| s.is_finite()), "round {round}");
        assert!(out.iter().all(|s| s.abs() <= 40.0), "round {round}");
    }
}

#[test]
fn parameter_sweeps_stay_finite() {
    let (mut vocoder, params, mut buffer) = prepared(1);
    let mut input_index = 0;
    for step in 0..400 {
        params.bands.set(16.0 + (step * 7 % 17) as f32);
        params.carrier_hz.set(50.0 + (step * 37 % 451) as f32);
        params.noise.set((step % 11) as f32 / 10.0);
        params.release_ms.set(5.0 + (step * 13 % 196) as f32);
        params.mix.set((step % 5) as f32 / 4.0);
        let input: Vec<f32> = (input_index..input_index + 240)
            .map(|n| vowel(n, 130.0))
            .collect();
        input_index += 240;
        let out = run(&mut vocoder, &mut buffer, &input);
        assert!(out.iter().all(|s| s.is_finite() && s.abs() < 20.0));
    }
}

#[test]
fn energy_sits_at_carrier_harmonics_not_at_the_input_fundamental() {
    const INPUT_F0: f32 = 137.0;
    const CARRIER: f32 = 200.0;
    let (mut vocoder, params, mut buffer) = prepared(1);
    params.carrier_hz.set(CARRIER);
    params.noise.set(0.0);
    let input = vowel_signal(48_000 * 2, INPUT_F0);
    let out = run(&mut vocoder, &mut buffer, &input);
    let analysed = &out[48_000..];
    let carrier_power: f32 = (1..=8)
        .map(|k| bin_power(analysed, CARRIER * k as f32))
        .sum();
    let input_power: f32 = (1..=5)
        .map(|k| bin_power(analysed, INPUT_F0 * k as f32))
        .sum();
    let dry_fundamental = bin_power(&input[48_000..], INPUT_F0);
    let wet_fundamental = bin_power(analysed, INPUT_F0);
    assert!(
        carrier_power > 20.0 * input_power,
        "carrier {carrier_power}, input {input_power}"
    );
    assert!(
        wet_fundamental < dry_fundamental * 0.02,
        "fundamental leaked: wet {wet_fundamental}, dry {dry_fundamental}"
    );
}

#[test]
fn mix_zero_is_the_bit_exact_dry_signal() {
    for channels in [1, 2] {
        let (mut vocoder, params, mut buffer) = prepared(channels);
        params.mix.set(0.0);
        vocoder.prepare(&spec(channels));
        let input = vowel_signal(9_600, 120.0);
        let out = run(&mut vocoder, &mut buffer, &input);
        assert_eq!(out, input, "{channels} channels");
    }
}

#[test]
fn level_is_roughly_matched_to_the_input() {
    for (bands, noise) in [
        (16.0, 0.2),
        (24.0, 0.2),
        (32.0, 0.2),
        (24.0, 0.0),
        (24.0, 1.0),
    ] {
        let (mut vocoder, params, mut buffer) = prepared(1);
        params.bands.set(bands);
        params.noise.set(noise);
        vocoder.prepare(&spec(1));
        let input = vowel_signal(48_000 * 2, 137.0);
        let out = run(&mut vocoder, &mut buffer, &input);
        let ratio = rms(&out[48_000..]) / rms(&input[48_000..]);
        eprintln!("bands={bands} noise={noise} output/input rms = {ratio:.3}");
        assert!((0.4..=2.5).contains(&ratio), "bands={bands}: ratio {ratio}");
    }
}

fn max_step(signal: &[f32]) -> f32 {
    signal
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn changing_bands_and_carrier_mid_stream_does_not_jump() {
    let (mut vocoder, params, mut buffer) = prepared(1);
    params.noise.set(0.0);
    let input = vowel_signal(48_000 * 6, 137.0);
    let mut out = Vec::new();
    for (second, (bands, carrier)) in [(24.0, 110.0), (16.0, 110.0), (32.0, 400.0), (20.0, 60.0)]
        .iter()
        .enumerate()
    {
        params.bands.set(*bands);
        params.carrier_hz.set(*carrier);
        out.extend(run(
            &mut vocoder,
            &mut buffer,
            &input[second * 48_000..(second + 1) * 48_000],
        ));
    }
    // A pulse carrier's peaks grow as its frequency falls, so compare each
    // change with the settled output of the setting it changes to.
    for second in 1..4 {
        let change = second * 48_000;
        let around = max_step(&out[change - 480..change + 4_800]);
        let settled = max_step(&out[change + 24_000..change + 48_000])
            .max(max_step(&out[change - 24_000..change]));
        eprintln!("change {second}: max step {around:.4}, settled {settled:.4}");
        assert!(
            around < settled * 2.0,
            "change {second}: around {around}, settled {settled}"
        );
    }
}

#[test]
fn stereo_matches_mono_and_channels_are_independent() {
    let input = vowel_signal(24_000, 150.0);
    let (mut mono, _, mut mono_buffer) = prepared(1);
    let mono_out = run(&mut mono, &mut mono_buffer, &input);
    let (mut stereo, _, mut stereo_buffer) = prepared(2);
    let mut left = Vec::new();
    let mut right = Vec::new();
    for chunk in input.chunks(BLOCK) {
        stereo_buffer.set_frames(chunk.len());
        stereo_buffer.channel_mut(0).copy_from_slice(chunk);
        stereo_buffer.channel_mut(1).fill(0.0);
        stereo.process(&mut stereo_buffer);
        left.extend_from_slice(stereo_buffer.channel(0));
        right.extend_from_slice(stereo_buffer.channel(1));
    }
    assert_eq!(left, mono_out);
    assert!(right.iter().all(|s| s.abs() < 1.0e-6), "silent side leaked");
}
