//! Measures what distinguishes the old and the new "ghost" character: discrete
//! echoes after a syllable, breathiness and amplitude wobble. The settings
//! mirror `crates/core-service/src/characters.rs`; the chain order is the
//! application's (pitch, vocoder, ring modulator, delay, reverb).
//! Run with `cargo test -p fs-voice-fx --release --test ghost_character -- --ignored --nocapture`.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::effects::{Delay, Reverb, RingModulator, Vocoder};
use fs_voice_fx::pitch::PitchFormantShifter;
use std::f64::consts::{PI, TAU};

const RATE: usize = 48_000;
const BLOCK: usize = 480;
const F0: f64 = 140.0;
/// Envelope frame for echo and wobble analysis (several pitch periods).
const FRAME: usize = RATE / 100;

struct Ghost {
    pitch: f32,
    formant: f32,
    vocoder_noise_mix: Option<f32>,
    ring: Option<(f32, f32)>,
    delay: Option<(f32, f32, f32, f32)>,
    reverb: (f32, f32, f32, f32, f32),
}

const OLD: Ghost = Ghost {
    pitch: -1.5,
    formant: 2.5,
    vocoder_noise_mix: None,
    ring: None,
    delay: Some((220.0, 0.48, 2_800.0, 0.28)),
    reverb: (0.92, 3.0, 0.45, 55.0, 0.55),
};

const NEW: Ghost = Ghost {
    pitch: 0.0,
    formant: 3.0,
    vocoder_noise_mix: Some(0.5),
    ring: Some((10.0, 0.2)),
    delay: None,
    reverb: (0.95, 5.0, 0.3, 90.0, 0.45),
};

fn chain(ghost: &Ghost) -> Vec<Box<dyn Processor>> {
    let mut chain: Vec<Box<dyn Processor>> = Vec::new();
    let pitch = PitchFormantShifter::new();
    pitch.params().pitch_semitones.set(ghost.pitch);
    pitch.params().formant_semitones.set(ghost.formant);
    chain.push(Box::new(pitch));
    if let Some(mix) = ghost.vocoder_noise_mix {
        let vocoder = Vocoder::new();
        vocoder.params().noise.set(1.0);
        vocoder.params().mix.set(mix);
        chain.push(Box::new(vocoder));
    }
    if let Some((hz, mix)) = ghost.ring {
        let ring = RingModulator::new();
        ring.params().carrier_hz.set(hz);
        ring.params().mix.set(mix);
        chain.push(Box::new(ring));
    }
    if let Some((time, feedback, damping, mix)) = ghost.delay {
        let delay = Delay::new();
        let params = delay.params();
        params.time_ms.set(time);
        params.feedback.set(feedback);
        params.damping_hz.set(damping);
        params.ping_pong.set(true);
        params.mix.set(mix);
        chain.push(Box::new(delay));
    }
    let reverb = Reverb::new();
    let params = reverb.params();
    let (size, decay, damping, pre_delay, mix) = ghost.reverb;
    params.size.set(size);
    params.decay_time_s.set(decay);
    params.damping.set(damping);
    params.pre_delay_ms.set(pre_delay);
    params.mix.set(mix);
    chain.push(Box::new(reverb));
    chain
}

fn run(ghost: &Ghost, input: &[f32]) -> Vec<f32> {
    let spec = ProcessSpec {
        sample_rate: RATE as f32,
        max_block_frames: BLOCK,
        channels: 1,
    };
    let mut processors = chain(ghost);
    for processor in &mut processors {
        processor.prepare(&spec);
    }
    let mut buffer = AudioBuffer::for_spec(&spec);
    let mut out = Vec::with_capacity(input.len());
    for chunk in input.chunks(BLOCK) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        for processor in &mut processors {
            processor.process(&mut buffer);
        }
        out.extend_from_slice(buffer.channel(0));
    }
    out
}

fn vowel(len: usize) -> Vec<f32> {
    let mut phase = 0.0;
    let mut states = [(0.0_f64, 0.0_f64); 3];
    (0..len)
        .map(|n| {
            let fade = ((n as f64 / 480.0).min(1.0) * ((len - n) as f64 / 480.0).min(1.0)).min(1.0);
            phase += F0 / RATE as f64;
            let pulse = if phase >= 1.0 {
                phase -= 1.0;
                1.0
            } else {
                0.0
            };
            let sample: f64 = [(700.0, 90.0), (1_200.0, 130.0), (2_600.0, 200.0)]
                .iter()
                .zip(&mut states)
                .map(|(&(hz, bandwidth), state)| {
                    let r = (-PI * bandwidth / RATE as f64).exp();
                    let y = pulse + 2.0 * r * (TAU * hz / RATE as f64).cos() * state.0
                        - r * r * state.1;
                    *state = (y, state.0);
                    y * (1.0 - r)
                })
                .sum();
            (sample * 2.0 * fade) as f32
        })
        .collect()
}

fn envelope_db(signal: &[f32]) -> Vec<f64> {
    signal
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|frame| {
            let power = frame.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / FRAME as f64;
            10.0 * (power + 1e-20).log10()
        })
        .collect()
}

/// Feeds a 2 ms burst and returns how far the loudest 5 ms frame between
/// 100 and 700 ms stands above the median of its +-50 ms neighbourhood, in
/// dB: a discrete repeat sticks out of a dense, smoothly decaying tail.
fn echo_prominence(ghost: &Ghost) -> f64 {
    let mut click = vec![0.0_f32; RATE];
    for (n, sample) in click.iter_mut().take(RATE / 500).enumerate() {
        *sample = if n % 2 == 0 { 0.5 } else { -0.5 };
    }
    let output = run(ghost, &click);
    let frame = RATE / 200;
    let levels: Vec<f64> = output
        .chunks_exact(frame)
        .map(|chunk| {
            10.0 * (chunk.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() + 1e-20).log10()
        })
        .collect();
    (20..140)
        .map(|i| {
            let mut neighbours: Vec<f64> = levels[i - 10..=i + 10].to_vec();
            neighbours.sort_by(f64::total_cmp);
            levels[i] - neighbours[neighbours.len() / 2]
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

/// Largest normalised autocorrelation at periods of 70-500 Hz.
fn periodicity(signal: &[f32]) -> f64 {
    let energy: f64 = signal.iter().map(|&x| f64::from(x).powi(2)).sum();
    (RATE / 500..=RATE / 70)
        .map(|lag| {
            signal
                .iter()
                .zip(&signal[lag..])
                .map(|(&a, &b)| f64::from(a) * f64::from(b))
                .sum::<f64>()
                / energy
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

#[test]
#[ignore = "measurement; run explicitly in release mode"]
fn print_ghost_character_metrics() {
    // A 300 ms syllable, then 1.2 s of silence for the tail.
    let syllable = vowel(RATE * 3 / 10);
    let mut short = syllable.clone();
    short.extend(std::iter::repeat_n(0.0, RATE * 6 / 5));
    let sustained = vowel(RATE * 2);
    for (name, ghost) in [("old", &OLD), ("new", &NEW)] {
        let output = run(ghost, &short);
        let envelope = envelope_db(&output);
        let peak = envelope.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let end = RATE * 3 / 10 / FRAME + 10;
        let tail: Vec<f64> = envelope[end..]
            .iter()
            .copied()
            .take_while(|&level| level > peak - 50.0)
            .collect();
        let tail_ms = tail.len() * 1_000 * FRAME / RATE;
        let steady = run(ghost, &sustained);
        let middle = &steady[RATE / 2..RATE * 3 / 2];
        let harmonicity = periodicity(middle);
        let wobble = envelope_db(middle);
        let (low, high) = wobble
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &v| {
                (l.min(v), h.max(v))
            });
        eprintln!(
            "{name}: echo prominence {:.1} dB, tail above -50 dB {tail_ms} ms, harmonicity {harmonicity:.2} (dry {:.2}), 10 ms envelope range {:.1} dB",
            echo_prominence(ghost),
            periodicity(&sustained[RATE / 2..RATE * 3 / 2]),
            high - low
        );
    }
}
