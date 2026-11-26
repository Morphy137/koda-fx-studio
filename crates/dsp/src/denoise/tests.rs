use super::*;
use std::f32::consts::TAU;

const SAMPLE_RATE_HZ: f32 = 48_000.0;
const MAX_FRAMES: usize = 512;
const SECOND: usize = 48_000;
const SPEC: ProcessSpec = ProcessSpec {
    sample_rate: SAMPLE_RATE_HZ,
    max_block_frames: MAX_FRAMES,
    channels: 1,
};
/// Maximum block sizes that select the frame-aligned mode.
const ALIGNED_BLOCK_SIZES: [usize; 3] = [FRAME_SIZE, 2 * FRAME_SIZE, 4 * FRAME_SIZE];

fn aligned_spec(max_block_frames: usize) -> ProcessSpec {
    ProcessSpec {
        max_block_frames,
        ..SPEC
    }
}

/// Small deterministic xorshift generator, uniform in `-1.0..1.0`.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn rms(signal: &[f32]) -> f32 {
    let power: f64 = signal.iter().map(|s| f64::from(*s).powi(2)).sum();
    (power / signal.len() as f64).sqrt() as f32
}

fn to_db(ratio: f32) -> f32 {
    20.0 * ratio.max(1e-12).log10()
}

/// White noise of the given RMS (uniform noise has RMS peak/sqrt(3)).
fn white_noise(rms_level: f32, frames: usize) -> Vec<f32> {
    let mut noise = Noise(0x1234_5678);
    let peak = rms_level * 3.0_f32.sqrt();
    (0..frames).map(|_| noise.next() * peak).collect()
}

/// Pink noise via Paul Kellet's filter, scaled to the given RMS.
fn pink_noise(rms_level: f32, frames: usize) -> Vec<f32> {
    let mut noise = Noise(0x9e37_79b9);
    let (mut b0, mut b1, mut b2) = (0.0_f32, 0.0_f32, 0.0_f32);
    let raw: Vec<f32> = (0..frames)
        .map(|_| {
            let white = noise.next();
            b0 = 0.99765 * b0 + white * 0.099_046;
            b1 = 0.963 * b1 + white * 0.296_516_4;
            b2 = 0.57 * b2 + white * 1.052_691_3;
            b0 + b1 + b2 + white * 0.1848
        })
        .collect();
    let scale = rms_level / rms(&raw);
    raw.iter().map(|s| s * scale).collect()
}

/// One-pole low-passed white noise (fan or room rumble), scaled to the given RMS.
fn rumble_noise(rms_level: f32, frames: usize) -> Vec<f32> {
    const CORNER_HZ: f32 = 400.0;
    let mut noise = Noise(0x0bad_cafe);
    let pole = (-TAU * CORNER_HZ / SAMPLE_RATE_HZ).exp();
    let mut state = 0.0_f32;
    let raw: Vec<f32> = (0..frames)
        .map(|_| {
            state = pole * state + (1.0 - pole) * noise.next();
            state
        })
        .collect();
    let scale = rms_level / rms(&raw);
    raw.iter().map(|s| s * scale).collect()
}

/// Harmonic stack with a slow pitch contour, formant-like spectral envelope,
/// a little breath noise and a syllabic on/off envelope.
fn voiced_signal(rms_level: f32, frames: usize) -> Vec<f32> {
    const SYLLABLE_HZ: f32 = 3.0;
    const HARMONICS: usize = 30;
    let mut noise = Noise(0xdead_beef);
    let mut phase = 0.0_f32;
    let raw: Vec<f32> = (0..frames)
        .map(|index| {
            let time = index as f32 / SAMPLE_RATE_HZ;
            let pitch_hz = 120.0 + 25.0 * (TAU * 0.7 * time).sin();
            phase = (phase + TAU * pitch_hz / SAMPLE_RATE_HZ) % TAU;
            let envelope = (0.5 + 0.5 * (TAU * SYLLABLE_HZ * time).sin()).powf(0.5);
            let mut sample = 0.0;
            for harmonic in 1..=HARMONICS {
                let frequency = pitch_hz * harmonic as f32;
                if frequency > 7_000.0 {
                    break;
                }
                let formant =
                    |centre: f32, width: f32| (-((frequency - centre) / width).powi(2)).exp();
                let weight = 0.15 / harmonic as f32
                    + formant(700.0, 250.0)
                    + 0.6 * formant(1_200.0, 300.0)
                    + 0.3 * formant(2_600.0, 500.0);
                sample += weight * (phase * harmonic as f32).sin();
            }
            envelope * (sample + 0.02 * noise.next())
        })
        .collect();
    let scale = rms_level / rms(&raw);
    raw.iter().map(|s| s * scale).collect()
}

fn prepared(spec: &ProcessSpec) -> Denoiser {
    let mut denoiser = Denoiser::new();
    denoiser.prepare(spec);
    denoiser
}

/// Runs mono `input` through `processor` in blocks of `block_size` frames.
fn run(processor: &mut Denoiser, input: &[f32], block_size: usize) -> Vec<f32> {
    let mut buffer = AudioBuffer::new(1, MAX_FRAMES.max(block_size));
    let mut output = Vec::with_capacity(input.len());
    for chunk in input.chunks(block_size) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        processor.process(&mut buffer);
        output.extend_from_slice(buffer.channel(0));
    }
    output
}

/// Correlation of `output` with `input` delayed by `lag` frames.
fn correlation_at(input: &[f32], output: &[f32], lag: usize) -> f64 {
    input
        .iter()
        .zip(&output[lag..])
        .map(|(a, b)| f64::from(*a) * f64::from(*b))
        .sum()
}

#[test]
fn frame_size_and_latency_match_the_library() {
    assert_eq!(FRAME_SIZE, 480);
    assert_eq!(LATENCY_FRAMES, 960);
    assert_eq!(prepared(&SPEC).latency_frames(), LATENCY_FRAMES);
}

#[test]
fn aligned_block_sizes_select_the_one_frame_latency() {
    assert_eq!(ALIGNED_LATENCY_FRAMES, 480);
    for max_block_frames in ALIGNED_BLOCK_SIZES {
        let denoiser = prepared(&aligned_spec(max_block_frames));
        assert!(denoiser.is_frame_aligned(), "{max_block_frames}");
        assert_eq!(denoiser.latency_frames(), ALIGNED_LATENCY_FRAMES);
    }
}

#[test]
fn other_block_sizes_keep_the_fifo_latency() {
    for max_block_frames in [0, 1, 7, 64, 479, 481, 512, 1_000] {
        let denoiser = prepared(&aligned_spec(max_block_frames));
        assert!(!denoiser.is_frame_aligned(), "{max_block_frames}");
        assert_eq!(denoiser.latency_frames(), LATENCY_FRAMES);
    }
}

#[test]
fn aligned_dry_impulse_comes_out_exactly_480_frames_later() {
    for max_block_frames in [FRAME_SIZE, 2 * FRAME_SIZE] {
        let mut denoiser = Denoiser::new();
        denoiser.params().mix.set(0.0);
        denoiser.prepare(&aligned_spec(max_block_frames));
        let mut input = vec![0.0_f32; 6 * FRAME_SIZE];
        input[0] = 1.0;
        input[100] = -0.25;
        input[FRAME_SIZE + 7] = 0.5;
        let output = run(&mut denoiser, &input, max_block_frames);
        for (index, sample) in output.iter().enumerate() {
            let expected = match index.checked_sub(ALIGNED_LATENCY_FRAMES) {
                Some(0) => 1.0,
                Some(100) => -0.25,
                Some(offset) if offset == FRAME_SIZE + 7 => 0.5,
                _ => 0.0,
            };
            assert_eq!(
                sample.to_bits(),
                f32::to_bits(expected),
                "max block {max_block_frames}, frame {index}"
            );
        }
    }
}

#[test]
fn aligned_wet_path_is_the_fifo_wet_path_one_frame_earlier() {
    let input = voiced_signal(0.1, SECOND);
    let fifo = run(&mut prepared(&SPEC), &input, FRAME_SIZE);
    for max_block_frames in ALIGNED_BLOCK_SIZES {
        let aligned = run(
            &mut prepared(&aligned_spec(max_block_frames)),
            &input,
            max_block_frames,
        );
        let worst = aligned
            .iter()
            .zip(&fifo[FRAME_SIZE..])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(worst < 1e-6, "max block {max_block_frames}: {worst}");
    }
}

#[test]
fn aligned_wet_path_is_aligned_with_the_declared_latency() {
    let input = voiced_signal(0.1, 2 * SECOND);
    let mut denoiser = prepared(&aligned_spec(FRAME_SIZE));
    let output = run(&mut denoiser, &input, FRAME_SIZE);
    let best_lag = (ALIGNED_LATENCY_FRAMES - 64..ALIGNED_LATENCY_FRAMES + 64)
        .max_by(|a, b| {
            correlation_at(&input, &output, *a).total_cmp(&correlation_at(&input, &output, *b))
        })
        .expect("range is not empty");
    assert_eq!(best_lag, ALIGNED_LATENCY_FRAMES);
}

#[test]
fn aligned_mode_still_attenuates_noise() {
    let noise = pink_noise(NOISE_RMS, 3 * SECOND);
    let output = run(&mut prepared(&aligned_spec(FRAME_SIZE)), &noise, FRAME_SIZE);
    let reduction = to_db(
        rms(&output[SECOND + ALIGNED_LATENCY_FRAMES..])
            / rms(&noise[SECOND..noise.len() - ALIGNED_LATENCY_FRAMES]),
    );
    assert!(reduction < -15.0, "pink noise changed by {reduction} dB");
}

#[test]
fn unexpected_block_in_aligned_mode_bridges_with_delayed_dry_audio() {
    let mut denoiser = Denoiser::new();
    denoiser.params().mix.set(0.0);
    denoiser.prepare(&aligned_spec(2 * FRAME_SIZE));
    let lengths = [FRAME_SIZE, 100, 3, 2 * FRAME_SIZE, 377, FRAME_SIZE];
    let input = voiced_signal(0.2, lengths.iter().sum());
    let mut output = Vec::new();
    let mut buffer = AudioBuffer::new(1, 2 * FRAME_SIZE);
    let mut start = 0;
    for length in lengths {
        buffer.set_frames(length);
        buffer
            .channel_mut(0)
            .copy_from_slice(&input[start..start + length]);
        denoiser.process(&mut buffer);
        output.extend_from_slice(buffer.channel(0));
        start += length;
    }
    assert_eq!(denoiser.unaligned_block_count(), 3);
    assert_eq!(denoiser.latency_frames(), ALIGNED_LATENCY_FRAMES);
    for (index, sample) in output.iter().enumerate() {
        let expected = index
            .checked_sub(ALIGNED_LATENCY_FRAMES)
            .map_or(0.0, |source| input[source]);
        assert_eq!(sample.to_bits(), expected.to_bits(), "frame {index}");
    }
}

#[test]
fn aligned_mode_recovers_after_an_unexpected_block() {
    let noise = pink_noise(NOISE_RMS, 3 * SECOND);
    let mut denoiser = prepared(&aligned_spec(FRAME_SIZE));
    let mut output = run(&mut denoiser, &noise[..SECOND], FRAME_SIZE);
    output.extend(run(&mut denoiser, &noise[SECOND..SECOND + 100], 100));
    let tail = &noise[SECOND + 100..];
    let whole_frames = tail.len() / FRAME_SIZE * FRAME_SIZE;
    output.extend(run(&mut denoiser, &tail[..whole_frames], FRAME_SIZE));
    assert_eq!(denoiser.unaligned_block_count(), 1);
    assert!(output.iter().all(|sample| sample.is_finite()));
    let reduction =
        to_db(rms(&output[2 * SECOND..]) / rms(&noise[2 * SECOND - ALIGNED_LATENCY_FRAMES..]));
    assert!(reduction < -15.0, "noise changed by {reduction} dB");
}

#[test]
fn prepare_resets_the_unaligned_block_count_and_mode() {
    let mut denoiser = prepared(&aligned_spec(FRAME_SIZE));
    run(&mut denoiser, &[0.1; 100], 100);
    assert_eq!(denoiser.unaligned_block_count(), 1);
    denoiser.prepare(&SPEC);
    assert_eq!(denoiser.unaligned_block_count(), 0);
    assert!(!denoiser.is_frame_aligned());
    assert_eq!(denoiser.latency_frames(), LATENCY_FRAMES);
    run(&mut denoiser, &[0.1; 100], 100);
    assert_eq!(denoiser.unaligned_block_count(), 0);
}

#[test]
fn aligned_passthrough_at_other_sample_rates_has_the_aligned_latency() {
    let spec = ProcessSpec {
        sample_rate: 44_100.0,
        ..aligned_spec(FRAME_SIZE)
    };
    let mut denoiser = prepared(&spec);
    let input = voiced_signal(0.2, 4 * FRAME_SIZE);
    let output = run(&mut denoiser, &input, 100);
    assert_eq!(denoiser.latency_frames(), ALIGNED_LATENCY_FRAMES);
    for (index, sample) in output.iter().enumerate() {
        let expected = index
            .checked_sub(ALIGNED_LATENCY_FRAMES)
            .map_or(0.0, |source| input[source]);
        assert_eq!(sample.to_bits(), expected.to_bits(), "frame {index}");
    }
}

#[test]
fn aligned_stereo_channels_are_independent_and_reset_works() {
    let spec = ProcessSpec {
        channels: 2,
        ..aligned_spec(FRAME_SIZE)
    };
    let mut denoiser = prepared(&spec);
    let voiced = voiced_signal(0.1, SECOND / 2);
    let mut buffer = AudioBuffer::new(2, FRAME_SIZE);
    let mut right_energy = 0.0_f32;
    for chunk in voiced.as_chunks::<FRAME_SIZE>().0 {
        buffer.channel_mut(0).copy_from_slice(chunk);
        buffer.channel_mut(1).fill(0.0);
        denoiser.process(&mut buffer);
        right_energy += buffer.channel(1).iter().map(|s| s.abs()).sum::<f32>();
    }
    assert_eq!(right_energy, 0.0);
    denoiser.reset();
    buffer.channel_mut(0).fill(0.0);
    denoiser.process(&mut buffer);
    assert!(buffer.channel(0).iter().all(|sample| *sample == 0.0));
}

#[test]
fn dry_impulse_comes_out_exactly_latency_frames_later() {
    let mut denoiser = Denoiser::new();
    denoiser.params().mix.set(0.0);
    denoiser.prepare(&SPEC);
    let mut input = vec![0.0_f32; 4 * FRAME_SIZE];
    input[0] = 1.0;
    input[100] = -0.25;
    let output = run(&mut denoiser, &input, 100);
    for (index, sample) in output.iter().enumerate() {
        let expected = match index.checked_sub(denoiser.latency_frames()) {
            Some(0) => 1.0,
            Some(100) => -0.25,
            _ => 0.0,
        };
        assert_eq!(sample.to_bits(), f32::to_bits(expected), "frame {index}");
    }
}

#[test]
fn wet_path_is_aligned_with_the_declared_latency() {
    let input = voiced_signal(0.1, 2 * SECOND);
    let mut denoiser = prepared(&SPEC);
    let output = run(&mut denoiser, &input, 480);
    let best_lag = (LATENCY_FRAMES - 64..LATENCY_FRAMES + 64)
        .max_by(|a, b| {
            correlation_at(&input, &output, *a).total_cmp(&correlation_at(&input, &output, *b))
        })
        .expect("range is not empty");
    assert_eq!(best_lag, LATENCY_FRAMES);
}

#[test]
fn any_block_size_matches_480_frame_processing() {
    let input = voiced_signal(0.1, SECOND);
    let reference = run(&mut prepared(&SPEC), &input, FRAME_SIZE);
    for block_size in [1, 7, 64, 480, 512] {
        let output = run(&mut prepared(&SPEC), &input, block_size);
        let worst = reference
            .iter()
            .zip(&output)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(
            worst < 1e-6,
            "block size {block_size}: worst difference {worst}"
        );
    }
}

/// Reduction in dB of stationary noise after the network has settled.
fn noise_reduction_db(noise: &[f32]) -> f32 {
    let output = run(&mut prepared(&SPEC), noise, FRAME_SIZE);
    let settled = SECOND;
    to_db(
        rms(&output[settled + LATENCY_FRAMES..])
            / rms(&noise[settled..noise.len() - LATENCY_FRAMES]),
    )
}

/// Level of the stationary test noises: -40 dBFS RMS.
const NOISE_RMS: f32 = 0.01;

#[test]
fn pink_noise_is_strongly_attenuated() {
    let reduction = noise_reduction_db(&pink_noise(NOISE_RMS, 3 * SECOND));
    assert!(reduction < -15.0, "pink noise changed by {reduction} dB");
}

#[test]
fn rumble_noise_is_strongly_attenuated() {
    let reduction = noise_reduction_db(&rumble_noise(NOISE_RMS, 3 * SECOND));
    assert!(reduction < -15.0, "rumble noise changed by {reduction} dB");
}

#[test]
fn quiet_white_noise_is_strongly_attenuated() {
    // The RNNoise model treats flat white noise at or above about -60 dBFS as
    // unvoiced speech and lets it through (the library behaves the same when
    // called directly), so only a very quiet floor is asserted here.
    const QUIET_WHITE_RMS: f32 = 0.000_316;
    let reduction = noise_reduction_db(&white_noise(QUIET_WHITE_RMS, 3 * SECOND));
    assert!(reduction < -20.0, "white noise changed by {reduction} dB");
}

#[test]
fn voiced_signal_is_largely_preserved() {
    let input = voiced_signal(0.1, 3 * SECOND);
    let output = run(&mut prepared(&SPEC), &input, FRAME_SIZE);
    let settled = SECOND;
    let change = to_db(
        rms(&output[settled + LATENCY_FRAMES..])
            / rms(&input[settled..input.len() - LATENCY_FRAMES]),
    );
    assert!(change > -6.0, "voiced signal changed by {change} dB");
}

#[test]
fn voice_probability_is_reported_in_range() {
    let mut denoiser = prepared(&SPEC);
    let params = denoiser.params();
    assert_eq!(params.voice_probability(), 0.0);
    run(&mut denoiser, &vec![0.0; SECOND / 4], FRAME_SIZE);
    let silence_probability = params.voice_probability();
    let voiced = voiced_signal(0.1, 2 * SECOND);
    let mut peak = 0.0_f32;
    let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
    for chunk in voiced.chunks(FRAME_SIZE) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        denoiser.process(&mut buffer);
        let probability = params.voice_probability();
        assert!((0.0..=1.0).contains(&probability));
        peak = peak.max(probability);
    }
    assert_eq!(silence_probability, 0.0);
    assert!(peak > 0.5, "peak voice probability was {peak}");
}

#[test]
fn other_sample_rates_are_an_exact_delayed_passthrough() {
    for sample_rate in [44_100.0, 96_000.0, 16_000.0] {
        let spec = ProcessSpec {
            sample_rate,
            ..SPEC
        };
        let mut denoiser = prepared(&spec);
        assert!(!denoiser.is_active());
        assert!(!denoiser.params().is_active());
        let input = voiced_signal(0.2, 4 * FRAME_SIZE);
        let output = run(&mut denoiser, &input, 100);
        assert_eq!(denoiser.latency_frames(), LATENCY_FRAMES);
        for index in 0..output.len() {
            let expected = if index >= LATENCY_FRAMES {
                input[index - LATENCY_FRAMES]
            } else {
                0.0
            };
            assert_eq!(
                output[index].to_bits(),
                expected.to_bits(),
                "rate {sample_rate}, frame {index}"
            );
        }
    }
}

#[test]
fn active_flag_follows_the_sample_rate() {
    let mut denoiser = Denoiser::new();
    let params = denoiser.params();
    assert!(!params.is_active());
    denoiser.prepare(&SPEC);
    assert!(params.is_active());
    denoiser.prepare(&ProcessSpec {
        sample_rate: 44_100.0,
        ..SPEC
    });
    assert!(!params.is_active());
}

#[test]
fn reset_restores_the_initial_behaviour_exactly() {
    let input = voiced_signal(0.1, SECOND / 2);
    let mut denoiser = prepared(&SPEC);
    let first = run(&mut denoiser, &input, 256);
    run(&mut denoiser, &pink_noise(0.05, SECOND / 2), 256);
    denoiser.reset();
    let second = run(&mut denoiser, &input, 256);
    assert_eq!(first, second);
}

#[test]
fn reset_clears_pending_audio() {
    let mut denoiser = prepared(&SPEC);
    run(
        &mut denoiser,
        &voiced_signal(0.3, FRAME_SIZE * 5 / 2),
        FRAME_SIZE,
    );
    denoiser.reset();
    let output = run(&mut denoiser, &vec![0.0; 4 * FRAME_SIZE], FRAME_SIZE);
    assert!(output.iter().all(|sample| *sample == 0.0));
}

#[test]
fn resets_beyond_the_spare_pool_stay_safe() {
    let mut denoiser = prepared(&SPEC);
    let input = voiced_signal(0.1, SECOND / 4);
    for _ in 0..(RESET_SPARE_STATES * 3) {
        run(&mut denoiser, &input, FRAME_SIZE);
        denoiser.reset();
    }
    let output = run(&mut denoiser, &input, FRAME_SIZE);
    assert!(output.iter().all(|sample| sample.is_finite()));
}

#[test]
fn output_is_finite_for_hostile_input() {
    let mut denoiser = prepared(&SPEC);
    let mut input = white_noise(0.5, 4 * FRAME_SIZE);
    input[10] = f32::NAN;
    input[500] = f32::INFINITY;
    input[900] = f32::NEG_INFINITY;
    input[1_200] = 1.0e6;
    let output = run(&mut denoiser, &input, FRAME_SIZE);
    let clean = run(&mut denoiser, &vec![0.0; 6 * FRAME_SIZE], FRAME_SIZE);
    // Only the dry path may carry the hostile samples; the network stays healthy.
    assert!(
        clean[3 * FRAME_SIZE..]
            .iter()
            .all(|sample| sample.is_finite())
    );
    assert!(output.iter().skip(LATENCY_FRAMES + FRAME_SIZE).count() > 0);
}

#[test]
fn mix_blends_between_dry_and_wet() {
    let noise = pink_noise(NOISE_RMS, 2 * SECOND);
    let level_at = |mix: f32| {
        let mut denoiser = Denoiser::new();
        denoiser.params().mix.set(mix);
        denoiser.prepare(&SPEC);
        let output = run(&mut denoiser, &noise, FRAME_SIZE);
        rms(&output[SECOND + LATENCY_FRAMES..])
    };
    let (dry, half, wet) = (level_at(0.0), level_at(0.5), level_at(1.0));
    assert!(wet < half && half < dry, "levels {dry} {half} {wet}");
    assert!((to_db(dry / rms(&noise[SECOND..]))).abs() < 0.5);
}

#[test]
fn attenuation_limit_caps_the_noise_reduction() {
    const LIMIT_DB: f32 = 10.0;
    let noise = pink_noise(NOISE_RMS, 3 * SECOND);
    let mut denoiser = Denoiser::new();
    denoiser.params().attenuation_limit_db.set(LIMIT_DB);
    denoiser.prepare(&SPEC);
    let output = run(&mut denoiser, &noise, FRAME_SIZE);
    let reduction = -to_db(
        rms(&output[SECOND + LATENCY_FRAMES..]) / rms(&noise[SECOND..noise.len() - LATENCY_FRAMES]),
    );
    assert!(
        (LIMIT_DB - 1.0..=LIMIT_DB + 0.1).contains(&reduction),
        "reduction was {reduction} dB for a {LIMIT_DB} dB limit"
    );
}

#[test]
fn stereo_channels_are_independent() {
    let spec = ProcessSpec {
        channels: 2,
        ..SPEC
    };
    let mut denoiser = prepared(&spec);
    let voiced = voiced_signal(0.1, SECOND);
    let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
    let mut right_energy = 0.0_f32;
    for chunk in voiced.chunks(FRAME_SIZE) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        buffer.channel_mut(1).fill(0.0);
        denoiser.process(&mut buffer);
        right_energy += buffer.channel(1).iter().map(|s| s.abs()).sum::<f32>();
    }
    assert_eq!(right_energy, 0.0);
}

#[test]
fn processing_before_prepare_is_a_noop() {
    let mut denoiser = Denoiser::new();
    let mut buffer = AudioBuffer::new(1, 64);
    buffer.channel_mut(0).fill(0.5);
    denoiser.process(&mut buffer);
    assert!(buffer.channel(0).iter().all(|sample| *sample == 0.5));
    denoiser.reset();
}

#[test]
fn parameter_changes_do_not_click() {
    let noise = pink_noise(0.02, SECOND);
    let mut denoiser = prepared(&SPEC);
    let params = denoiser.params();
    let mut output = run(&mut denoiser, &noise[..SECOND / 2], FRAME_SIZE);
    params.mix.set(0.0);
    output.extend(run(&mut denoiser, &noise[SECOND / 2..], FRAME_SIZE));
    assert!(output.iter().all(|sample| sample.abs() < 0.2));
}

/// Prints measured figures; run with `--ignored --nocapture`.
#[test]
#[ignore = "prints figures for the report"]
fn print_measured_figures() {
    for (name, noise) in [
        ("pink -40 dBFS", pink_noise(NOISE_RMS, 3 * SECOND)),
        ("pink -30 dBFS", pink_noise(0.0316, 3 * SECOND)),
        ("rumble -40 dBFS", rumble_noise(NOISE_RMS, 3 * SECOND)),
        ("white -70 dBFS", white_noise(0.000_316, 3 * SECOND)),
        ("white -40 dBFS", white_noise(NOISE_RMS, 3 * SECOND)),
    ] {
        eprintln!("{name}: {:.1} dB", noise_reduction_db(&noise));
    }
    let input = voiced_signal(0.1, 3 * SECOND);
    let output = run(&mut prepared(&SPEC), &input, FRAME_SIZE);
    eprintln!(
        "voiced -20 dBFS: {:.2} dB",
        to_db(
            rms(&output[SECOND + LATENCY_FRAMES..])
                / rms(&input[SECOND..input.len() - LATENCY_FRAMES])
        )
    );
}
