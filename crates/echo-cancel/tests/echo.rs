//! End-to-end behaviour of the echo canceller on synthetic signals: a far end played through a
//! simulated room (known delay, gain and reverberant tail) and picked up by the microphone.
//!
//! The reference goes through the real ring and aligner, as the loopback thread would feed it.
//! Run with `--nocapture` to see the measured figures.

use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_echo_cancel::{
    AEC3_LATENCY_FRAMES, EchoCancelState, EchoCanceller, ReferenceProducer, Strength,
};

const SAMPLE_RATE: usize = 48_000;
const BLOCK: usize = 480;
/// Playback-to-microphone delay of the simulated echo path (50 ms).
const ECHO_DELAY: usize = 2_400;
/// Direct-path gain of the echo (−8 dB): loud speakers close to the microphone.
const ECHO_GAIN: f32 = 0.4;
const TAIL_TAPS: usize = 480;
const NOISE_FLOOR: f32 = 1.0e-4;

/// Deterministic white noise.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

/// Speech-like test signal: low-passed noise with a syllabic envelope and short pauses.
fn speech_like(seed: u64, seconds: usize, syllable_hz: f32, level: f32) -> Vec<f32> {
    let mut noise = Lcg(seed);
    let mut low = 0.0_f32;
    (0..seconds * SAMPLE_RATE)
        .map(|index| {
            let t = index as f32 / SAMPLE_RATE as f32;
            low += 0.3 * (noise.next() - low);
            let envelope = (0.5 + 0.5 * (std::f32::consts::TAU * syllable_hz * t).sin()).powi(2);
            let pause = if (t * 0.7).fract() > 0.85 { 0.0 } else { 1.0 };
            level * low * envelope * pause
        })
        .collect()
}

/// Room impulse response: the direct path plus a decaying diffuse tail.
fn room_response() -> Vec<f32> {
    let mut noise = Lcg(99);
    let mut response = vec![0.0_f32; TAIL_TAPS];
    response[0] = ECHO_GAIN;
    for (index, tap) in response.iter_mut().enumerate().skip(1) {
        let decay = (-(index as f32) / 80.0).exp();
        *tap = ECHO_GAIN * 0.3 * decay * noise.next();
    }
    response
}

/// The echo the microphone picks up from `far`.
fn echo_of(far: &[f32]) -> Vec<f32> {
    let response = room_response();
    let mut echo = vec![0.0_f32; far.len()];
    for (index, sample) in echo.iter_mut().enumerate().skip(ECHO_DELAY) {
        let source = index - ECHO_DELAY;
        *sample = response
            .iter()
            .enumerate()
            .take(source + 1)
            .map(|(tap, gain)| gain * far[source - tap])
            .sum();
    }
    echo
}

fn prepared_canceller() -> (EchoCanceller, ReferenceProducer) {
    let mut canceller = EchoCanceller::new();
    let producer = canceller
        .take_reference_producer()
        .expect("first call returns the producer");
    producer.set_stream_open(true);
    canceller.prepare(&ProcessSpec {
        sample_rate: SAMPLE_RATE as f32,
        max_block_frames: BLOCK,
        channels: 1,
    });
    (canceller, producer)
}

/// Plays `far` through the loopback ring and `mic` through the canceller, block by block.
fn run(
    canceller: &mut EchoCanceller,
    producer: &mut ReferenceProducer,
    far: &[f32],
    mic: &[f32],
) -> Vec<f32> {
    let mut buffer = AudioBuffer::new(1, BLOCK);
    let mut out = Vec::with_capacity(mic.len());
    for (far_block, mic_block) in far
        .as_chunks::<BLOCK>()
        .0
        .iter()
        .zip(mic.as_chunks::<BLOCK>().0)
    {
        producer.push_interleaved(far_block, 1);
        buffer.channel_mut(0).copy_from_slice(mic_block);
        canceller.process(&mut buffer);
        out.extend_from_slice(buffer.channel(0));
    }
    out
}

fn power(samples: &[f32]) -> f64 {
    samples
        .iter()
        .map(|sample| f64::from(*sample).powi(2))
        .sum::<f64>()
        / samples.len().max(1) as f64
}

fn db(ratio: f64) -> f64 {
    10.0 * ratio.max(1e-20).log10()
}

fn microphone(echo: &[f32], near: Option<&[f32]>) -> Vec<f32> {
    let mut noise = Lcg(7);
    echo.iter()
        .enumerate()
        .map(|(index, sample)| {
            sample + near.map_or(0.0, |near| near[index]) + NOISE_FLOOR * noise.next()
        })
        .collect()
}

fn last_seconds(samples: &[f32], seconds: usize) -> &[f32] {
    &samples[samples.len() - seconds * SAMPLE_RATE..]
}

#[test]
fn far_end_echo_is_removed() {
    let (mut canceller, mut producer) = prepared_canceller();
    let far = speech_like(1, 10, 4.0, 0.5);
    let echo = echo_of(&far);
    let mic = microphone(&echo, None);
    let out = run(&mut canceller, &mut producer, &far, &mic);

    let erle = db(power(last_seconds(&echo, 4)) / power(last_seconds(&out, 4)));
    println!("single talk ERLE over the last 4 s: {erle:.1} dB");
    assert!(erle > 25.0, "ERLE {erle:.1} dB");
    assert_eq!(canceller.params().state(), EchoCancelState::Cancelling);
}

/// Frequencies of the near-end "voice" in the double-talk test, above the far end's band.
const NEAR_TONES_HZ: [f32; 3] = [2_500.0, 3_100.0, 3_700.0];

/// Far end confined to low frequencies (four one-pole low-passes, ~500 Hz).
fn low_band(signal: &[f32]) -> Vec<f32> {
    let coefficient = 1.0 - (-std::f32::consts::TAU * 500.0 / SAMPLE_RATE as f32).exp();
    let mut stages = [0.0_f32; 4];
    signal
        .iter()
        .map(|sample| {
            let mut value = *sample;
            for stage in &mut stages {
                *stage += coefficient * (value - *stage);
                value = *stage;
            }
            value
        })
        .collect()
}

/// Near-end "voice": three tones above the far end's band with a syllabic envelope.
fn near_tones(seconds: usize) -> Vec<f32> {
    (0..seconds * SAMPLE_RATE)
        .map(|index| {
            let t = index as f32 / SAMPLE_RATE as f32;
            let envelope = 0.5 + 0.5 * (std::f32::consts::TAU * 3.1 * t).sin();
            NEAR_TONES_HZ
                .iter()
                .map(|hz| 0.03 * envelope * (std::f32::consts::TAU * hz * t).sin())
                .sum()
        })
        .collect()
}

/// Magnitude of `signal` at `hz` (single DFT bin), independent of delay and phase.
fn magnitude_at(signal: &[f32], hz: f32) -> f64 {
    let step = std::f64::consts::TAU * f64::from(hz) / SAMPLE_RATE as f64;
    let (re, im) =
        signal
            .iter()
            .enumerate()
            .fold((0.0_f64, 0.0_f64), |(re, im), (index, sample)| {
                let phase = step * index as f64;
                let sample = f64::from(*sample);
                (re + sample * phase.cos(), im - sample * phase.sin())
            });
    (re * re + im * im).sqrt()
}

#[test]
fn near_end_voice_survives_double_talk() {
    let (mut canceller, mut producer) = prepared_canceller();
    let seconds = 12;
    // Echo about 7 dB below the voice, as with headphones leaking or speakers at moderate volume.
    // (With the echo 5 dB above the voice, AEC3 ducks the voice by about 7 dB while both talk.)
    let far = low_band(&speech_like(1, seconds, 4.0, 0.5));
    let echo = echo_of(&far);
    // The user starts talking after 6 s of far-end-only audio (time to converge).
    let mut near = near_tones(seconds);
    near[..6 * SAMPLE_RATE].fill(0.0);
    let mic = microphone(&echo, Some(&near));
    let out = run(&mut canceller, &mut producer, &far, &mic);

    let window = 5;
    let out_dt = last_seconds(&out, window);
    let near_dt = last_seconds(&near, window);
    let echo_dt = last_seconds(&echo, window);
    let worst_tone_db = NEAR_TONES_HZ
        .iter()
        .map(|hz| 20.0 * (magnitude_at(out_dt, *hz) / magnitude_at(near_dt, *hz)).log10())
        .fold(f64::INFINITY, f64::min);
    let echo_reduction_db = db(power(&low_band(echo_dt)) / power(&low_band(out_dt)));
    println!(
        "double talk: near-end voice kept within {worst_tone_db:.1} dB, echo band reduced by {echo_reduction_db:.1} dB"
    );
    assert!(worst_tone_db > -3.0, "near end lost: {worst_tone_db:.1} dB");
    assert!(
        echo_reduction_db > 20.0,
        "echo not reduced during double talk: {echo_reduction_db:.1} dB"
    );
}

#[test]
fn without_a_reference_stream_nothing_is_removed() {
    let (mut canceller, mut producer) = prepared_canceller();
    producer.set_stream_open(false);
    let far = speech_like(1, 3, 4.0, 0.5);
    let near = speech_like(2, 3, 3.1, 0.3);
    let mic = microphone(&echo_of(&far), Some(&near));
    let out = run(&mut canceller, &mut producer, &far, &mic);
    assert_eq!(canceller.params().state(), EchoCancelState::NoReference);
    let kept = db(power(last_seconds(&out, 2)) / power(last_seconds(&mic, 2)));
    assert!(kept.abs() < 1.5, "level changed by {kept:.2} dB");
}

#[test]
fn the_declared_latency_is_where_the_voice_comes_out() {
    let (mut canceller, mut producer) = prepared_canceller();
    let near = speech_like(2, 3, 3.1, 0.3);
    let far = vec![0.0_f32; near.len()];
    let out = run(&mut canceller, &mut producer, &far, &near);
    let start = 2 * SAMPLE_RATE;
    let length = SAMPLE_RATE / 2;
    let lag = (0..1_000)
        .max_by(|first, second| {
            let correlation = |lag: usize| -> f64 {
                (0..length)
                    .map(|index| {
                        f64::from(near[start + index]) * f64::from(out[start + index + lag])
                    })
                    .sum()
            };
            correlation(*first).total_cmp(&correlation(*second))
        })
        .expect("non-empty range");
    println!("voice comes out {lag} frames late");
    assert_eq!(canceller.latency_frames(), AEC3_LATENCY_FRAMES);
    assert!(lag.abs_diff(AEC3_LATENCY_FRAMES) <= 8, "lag {lag}");
}

#[test]
fn silence_from_the_pc_is_idle() {
    let (mut canceller, mut producer) = prepared_canceller();
    let far = vec![0.0_f32; 3 * SAMPLE_RATE];
    let near = speech_like(2, 3, 3.1, 0.3);
    let out = run(&mut canceller, &mut producer, &far, &near);
    assert_eq!(canceller.params().state(), EchoCancelState::Idle);
    let kept = db(power(last_seconds(&out, 1)) / power(last_seconds(&near, 1)));
    println!("idle: voice level changed by {kept:.2} dB");
    assert!(
        kept > -1.5,
        "voice changed by {kept:.1} dB with nothing to cancel"
    );
}

/// Near-end level kept during loud double talk (echo 5 dB above the voice), in dB.
fn loud_double_talk_retention(strength: Strength) -> f64 {
    let (mut canceller, mut producer) = prepared_canceller();
    canceller.params().set_strength(strength);
    let seconds = 12;
    let far = low_band(&speech_like(1, seconds, 4.0, 2.0));
    let mut near = near_tones(seconds);
    near[..6 * SAMPLE_RATE].fill(0.0);
    let mic = microphone(&echo_of(&far), Some(&near));
    let out = run(&mut canceller, &mut producer, &far, &mic);
    let (out, near) = (last_seconds(&out, 5), last_seconds(&near, 5));
    NEAR_TONES_HZ
        .iter()
        .map(|hz| 20.0 * (magnitude_at(out, *hz) / magnitude_at(near, *hz)).log10())
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn every_strength_cancels_and_a_change_keeps_running() {
    let mut retention = Vec::new();
    for strength in [Strength::Low, Strength::Normal, Strength::High] {
        let (mut canceller, mut producer) = prepared_canceller();
        canceller.params().set_strength(strength);
        let far = speech_like(1, 8, 4.0, 0.5);
        let echo = echo_of(&far);
        let out = run(
            &mut canceller,
            &mut producer,
            &far,
            &microphone(&echo, None),
        );
        let erle = db(power(last_seconds(&echo, 3)) / power(last_seconds(&out, 3)));
        let kept = loud_double_talk_retention(strength);
        println!(
            "{strength:?}: ERLE {erle:.1} dB, voice kept within {kept:.1} dB in loud double talk"
        );
        assert!(erle > 25.0, "{strength:?}: ERLE {erle:.1} dB");
        assert_eq!(canceller.params().strength(), strength);
        retention.push(kept);
    }
    // The new instance really replaced the old one: the suppressor tuning shows in double talk.
    assert!(retention[0] > retention[2], "{retention:?}");
}

#[test]
fn a_reference_clock_offset_is_tracked() {
    let (mut canceller, mut producer) = prepared_canceller();
    let seconds = 12;
    // The playback clock runs 100 ppm fast: the loopback delivers 1.0001 frames per microphone
    // frame, and the microphone hears the far end played back at that rate.
    let rate = 1.000_1;
    let far = speech_like(1, seconds + 1, 4.0, 0.5);
    let heard: Vec<f32> = (0..seconds * SAMPLE_RATE)
        .map(|index| {
            let position = index as f64 * rate;
            let whole = position.floor() as usize;
            let fraction = (position - whole as f64) as f32;
            far[whole] + fraction * (far[whole + 1] - far[whole])
        })
        .collect();
    let echo = echo_of(&heard);
    let mic = microphone(&echo, None);
    let mut buffer = AudioBuffer::new(1, BLOCK);
    let mut out = Vec::with_capacity(mic.len());
    let mut pushed = 0usize;
    let mut owed = 0.0_f64;
    for mic_block in mic.as_chunks::<BLOCK>().0 {
        owed += BLOCK as f64 * rate;
        let frames = owed.floor() as usize;
        owed -= frames as f64;
        let end = (pushed + frames).min(far.len());
        producer.push_interleaved(&far[pushed..end], 1);
        pushed = end;
        buffer.channel_mut(0).copy_from_slice(mic_block);
        canceller.process(&mut buffer);
        out.extend_from_slice(buffer.channel(0));
    }
    let erle = db(power(last_seconds(&echo, 4)) / power(last_seconds(&out, 4)));
    println!("100 ppm clock offset: ERLE {erle:.1} dB");
    assert!(erle > 20.0, "ERLE {erle:.1} dB");
}

#[test]
#[ignore = "timing, run by hand"]
fn build_and_frame_cost() {
    let started = std::time::Instant::now();
    let (mut canceller, mut producer) = prepared_canceller();
    println!("build + warm-up: {:?}", started.elapsed());
    let far = speech_like(1, 10, 4.0, 0.5);
    let mic = microphone(&echo_of(&far), None);
    let started = std::time::Instant::now();
    run(&mut canceller, &mut producer, &far, &mic);
    println!("per 10 ms frame: {:?}", started.elapsed() / 1000);
}

/// Lag (frames, below 1500) at which `out` best matches `input` over half a second from `start`.
fn best_lag(input: &[f32], out: &[f32], start: usize) -> usize {
    let length = SAMPLE_RATE / 2;
    (0..1_500)
        .max_by(|first, second| {
            let correlation = |lag: usize| -> f64 {
                (0..length)
                    .map(|index| {
                        f64::from(input[start + index]) * f64::from(out[start + index + lag])
                    })
                    .sum()
            };
            correlation(*first).total_cmp(&correlation(*second))
        })
        .expect("non-empty range")
}

/// Runs `mic` through a canceller prepared for 960-frame aligned blocks: two seconds of 480-frame
/// blocks, then an odd block size sequence for the rest.
fn run_with_odd_blocks(far: &[f32], mic: &[f32]) -> (Vec<f32>, usize) {
    let (mut canceller, mut producer) = prepared_canceller();
    canceller.prepare(&ProcessSpec {
        sample_rate: SAMPLE_RATE as f32,
        max_block_frames: 960,
        channels: 1,
    });
    let sizes = [480, 960, 300, 181, 480, 7, 960, 512, 33];
    let mut buffer = AudioBuffer::new(1, 960);
    let mut out = Vec::with_capacity(mic.len());
    let mut position = 0;
    let mut turn = 0;
    while position < mic.len() {
        let size = if position < 2 * SAMPLE_RATE {
            480
        } else {
            turn += 1;
            sizes[(turn - 1) % sizes.len()]
        };
        let size = size.min(mic.len() - position);
        producer.push_interleaved(&far[position..position + size], 1);
        buffer.set_frames(size);
        buffer
            .channel_mut(0)
            .copy_from_slice(&mic[position..position + size]);
        canceller.process(&mut buffer);
        out.extend_from_slice(buffer.channel(0));
        position += size;
    }
    (out, canceller.latency_frames())
}

#[test]
fn odd_blocks_in_aligned_mode_keep_a_constant_delay() {
    let near = speech_like(2, 8, 3.1, 0.3);
    let far = vec![0.0_f32; near.len()];
    let (out, latency) = run_with_odd_blocks(&far, &near);
    let expected = AEC3_LATENCY_FRAMES + BLOCK;
    assert_eq!(latency, expected);
    for start in [3 * SAMPLE_RATE, 5 * SAMPLE_RATE, 6 * SAMPLE_RATE] {
        let lag = best_lag(&near, &out, start);
        assert!(lag.abs_diff(expected) <= 8, "lag {lag} at {start}");
    }
}

#[test]
fn odd_blocks_in_aligned_mode_keep_cancelling() {
    let far = speech_like(1, 8, 4.0, 0.5);
    let mic = microphone(&echo_of(&far), None);
    let (out, _) = run_with_odd_blocks(&far, &mic);
    let removed = db(power(last_seconds(&out, 2)) / power(last_seconds(&mic, 2)));
    println!("odd blocks: echo reduced by {removed:.1} dB");
    assert!(removed < -15.0, "echo only reduced by {removed:.1} dB");
}
