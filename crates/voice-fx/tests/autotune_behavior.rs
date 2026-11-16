//! Behavioural tests of the auto-tune pitch corrector on synthetic voiced tones.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::pitch::autotune::{
    AutoTune, AutoTuneParams, SCALE_CHROMATIC, SCALE_MAJOR, SCALE_PENTATONIC_MAJOR,
    SCALE_PENTATONIC_MINOR,
};
use std::f64::consts::TAU;

const RATE: f32 = 48_000.0;
const BLOCK: usize = 480;
const SETTLE_FRAMES: usize = 48_000;
const MEASURE_FRAMES: usize = 24_000;

fn spec(channels: usize) -> ProcessSpec {
    ProcessSpec {
        sample_rate: RATE,
        max_block_frames: BLOCK,
        channels,
    }
}

fn prepared(channels: usize) -> (AutoTune, AutoTuneParams, AudioBuffer) {
    let mut tuner = AutoTune::new();
    let params = tuner.params();
    tuner.prepare(&spec(channels));
    (tuner, params, AudioBuffer::for_spec(&spec(channels)))
}

fn frequency_of_midi(note: f64) -> f64 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

fn cents(measured: f64, expected: f64) -> f64 {
    1200.0 * (measured / expected).log2()
}

/// Voiced test tone with two harmonics; `phase` is carried by the caller.
fn tone_sample(phase: f64) -> f32 {
    (0.4 * phase.sin() + 0.2 * (2.0 * phase).sin() + 0.1 * (3.0 * phase).sin()) as f32
}

fn tone(frames: usize, hz: f64) -> Vec<f32> {
    (0..frames)
        .map(|n| tone_sample(TAU * hz * n as f64 / f64::from(RATE)))
        .collect()
}

fn run(tuner: &mut AutoTune, buffer: &mut AudioBuffer, input: &[f32]) -> Vec<f32> {
    let channels = buffer.channel_count();
    let mut out = Vec::with_capacity(input.len());
    for chunk in input.chunks(BLOCK) {
        buffer.set_frames(chunk.len());
        for channel in 0..channels {
            buffer.channel_mut(channel).copy_from_slice(chunk);
        }
        tuner.process(buffer);
        out.extend_from_slice(buffer.channel(0));
    }
    out
}

/// Fundamental frequency from a fine Hann-windowed spectral scan around `guess`.
/// Unlike zero-crossing counting it ignores the harmonics.
fn measured_hz(signal: &[f32], guess: f64) -> f64 {
    let len = signal.len() as f64;
    let power = |hz: f64| {
        let (mut re, mut im) = (0.0_f64, 0.0_f64);
        for (n, &s) in signal.iter().enumerate() {
            let window = 0.5 - 0.5 * (TAU * n as f64 / len).cos();
            let angle = TAU * hz * n as f64 / f64::from(RATE);
            re += f64::from(s) * window * angle.cos();
            im += f64::from(s) * window * angle.sin();
        }
        re * re + im * im
    };
    let span = guess * 0.04;
    let step = guess * 0.0002;
    let mut best = (guess, f64::MIN);
    // Offset the grid so the true note is never exactly on a grid point.
    let mut hz = guess - span + step * 0.37;
    while hz <= guess + span {
        let p = power(hz);
        if p > best.1 {
            best = (hz, p);
        }
        hz += step;
    }
    best.0
}

fn tuned_hz(params: &AutoTuneParams, channels: usize, input_hz: f64, guess: f64) -> f64 {
    let (mut tuner, p, mut buffer) = prepared(channels);
    p.speed_ms.set(params.speed_ms.get());
    p.scale.set(params.scale.get());
    p.key.set(params.key.get());
    p.amount.set(params.amount.get());
    let out = run(
        &mut tuner,
        &mut buffer,
        &tone(SETTLE_FRAMES + MEASURE_FRAMES, input_hz),
    );
    measured_hz(&out[SETTLE_FRAMES..], guess)
}

fn config(scale: u8, key: f32, speed_ms: f32, amount: f32) -> AutoTuneParams {
    let params = AutoTuneParams::new();
    params.scale.set(f32::from(scale));
    params.key.set(key);
    params.speed_ms.set(speed_ms);
    params.amount.set(amount);
    params
}

#[test]
fn tone_thirty_cents_off_lands_on_the_note() {
    let params = config(SCALE_CHROMATIC, 0.0, 0.0, 1.0);
    for (note, offset) in [(57.0, 30.0), (57.0, -30.0), (62.0, 30.0), (52.0, -30.0)] {
        let target = frequency_of_midi(note);
        let input = target * (offset / 1200.0_f64).exp2();
        let measured = tuned_hz(&params, 1, input, target);
        let error = cents(measured, target);
        eprintln!("note {note} offset {offset:+} cents -> {error:+.2} cents");
        assert!(error.abs() < 5.0, "note {note}, offset {offset}: {error}");
    }
}

#[test]
fn tone_on_a_note_stays_there() {
    let params = config(SCALE_MAJOR, 0.0, 30.0, 1.0);
    let target = frequency_of_midi(57.0);
    let error = cents(tuned_hz(&params, 1, target, target), target);
    assert!(error.abs() < 3.0, "{error}");
}

#[test]
fn zero_amount_leaves_pitch_unchanged_and_is_the_delayed_input() {
    let params = config(SCALE_CHROMATIC, 0.0, 0.0, 0.0);
    let input_hz = frequency_of_midi(57.0) * (30.0_f64 / 1200.0).exp2();
    let error = cents(tuned_hz(&params, 1, input_hz, input_hz), input_hz);
    assert!(error.abs() < 1.5, "{error}");

    let (mut tuner, p, mut buffer) = prepared(1);
    p.amount.set(0.0);
    let input = tone(SETTLE_FRAMES, input_hz);
    let out = run(&mut tuner, &mut buffer, &input);
    let latency = tuner.latency_frames();
    for n in SETTLE_FRAMES / 2..SETTLE_FRAMES {
        assert_eq!(out[n], input[n - latency], "frame {n}");
    }
}

#[test]
fn chromatic_and_major_choose_different_targets() {
    // 20 cents above C#4 (MIDI 61): chromatic keeps C#, C major moves up to D.
    let input = frequency_of_midi(61.2);
    let chromatic = config(SCALE_CHROMATIC, 0.0, 0.0, 1.0);
    let major = config(SCALE_MAJOR, 0.0, 0.0, 1.0);
    let c_sharp = frequency_of_midi(61.0);
    let d = frequency_of_midi(62.0);
    let chromatic_error = cents(tuned_hz(&chromatic, 1, input, c_sharp), c_sharp);
    let major_error = cents(tuned_hz(&major, 1, input, d), d);
    eprintln!("chromatic {chromatic_error:+.2} cents, major {major_error:+.2} cents");
    assert!(chromatic_error.abs() < 5.0, "{chromatic_error}");
    assert!(major_error.abs() < 5.0, "{major_error}");
}

#[test]
fn key_and_pentatonic_minor_select_scale_notes() {
    // A minor pentatonic has A C D E G: 40 cents above B3 (59) goes to A3? No: nearest is C4.
    let params = config(SCALE_PENTATONIC_MINOR, 9.0, 0.0, 1.0);
    let input = frequency_of_midi(59.4);
    let target = frequency_of_midi(60.0);
    let error = cents(tuned_hz(&params, 1, input, target), target);
    assert!(error.abs() < 5.0, "{error}");
}

#[test]
fn stereo_corrects_both_channels() {
    let params = config(SCALE_CHROMATIC, 0.0, 0.0, 1.0);
    let target = frequency_of_midi(57.0);
    let input = target * (25.0_f64 / 1200.0).exp2();
    let (mut tuner, p, mut buffer) = prepared(2);
    p.speed_ms.set(params.speed_ms.get());
    let signal = tone(SETTLE_FRAMES + MEASURE_FRAMES, input);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for chunk in signal.chunks(BLOCK) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        buffer.channel_mut(1).copy_from_slice(chunk);
        tuner.process(&mut buffer);
        left.extend_from_slice(buffer.channel(0));
        right.extend_from_slice(buffer.channel(1));
    }
    for channel in [&left, &right] {
        let error = cents(measured_hz(&channel[SETTLE_FRAMES..], target), target);
        assert!(error.abs() < 5.0, "{error}");
    }
}

#[test]
fn glide_between_notes_has_no_gaps_or_discontinuities() {
    let (mut tuner, p, mut buffer) = prepared(1);
    p.scale.set(f32::from(SCALE_MAJOR));
    p.speed_ms.set(20.0);
    let frames = 2 * 48_000;
    let (start, end) = (frequency_of_midi(57.0), frequency_of_midi(59.0));
    let mut phase = 0.0_f64;
    let input: Vec<f32> = (0..frames)
        .map(|n| {
            let progress = (n as f64 / frames as f64).clamp(0.0, 1.0);
            let hz = start * (end / start).powf(progress);
            phase += TAU * hz / f64::from(RATE);
            tone_sample(phase)
        })
        .collect();
    let out = run(&mut tuner, &mut buffer, &input);
    let latency = tuner.latency_frames();
    let settled = &out[latency + 24_000..];
    let input_step = input
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    let output_step = settled
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    eprintln!("max step input {input_step:.3}, output {output_step:.3}");
    assert!(
        output_step < input_step * 2.0,
        "{output_step} vs {input_step}"
    );
    let window = 480;
    let reference = (input.iter().map(|s| s * s).sum::<f32>() / input.len() as f32).sqrt();
    for (i, chunk) in settled.chunks_exact(window).enumerate() {
        let level = (chunk.iter().map(|s| s * s).sum::<f32>() / window as f32).sqrt();
        assert!(level > reference * 0.4, "gap in 10 ms window {i}: {level}");
    }
}

#[test]
fn impulse_latency_matches_the_reported_latency() {
    const IMPULSE_AT: usize = 5_000;
    let (mut tuner, _, mut buffer) = prepared(1);
    let mut input = vec![0.0; 12_000];
    input[IMPULSE_AT] = 1.0;
    let out = run(&mut tuner, &mut buffer, &input);
    let peak = out
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map(|(n, _)| n);
    assert_eq!(tuner.latency_frames(), 1_920);
    assert_eq!(peak, Some(IMPULSE_AT + tuner.latency_frames()));
}

#[test]
fn silence_and_hostile_input_stay_finite() {
    for channels in [1, 2] {
        let (mut tuner, p, mut buffer) = prepared(channels);
        let silence = run(&mut tuner, &mut buffer, &vec![0.0; 24_000]);
        assert!(silence.iter().all(|s| s.abs() < 1.0e-6));
        p.speed_ms.set(0.0);
        let input: Vec<f32> = tone(48_000, 200.0)
            .into_iter()
            .enumerate()
            .map(|(n, s)| match n % 1_009 {
                0 => f32::NAN,
                1 => f32::INFINITY,
                2 => 1.0e30,
                _ => s * 4.0,
            })
            .collect();
        let out = run(&mut tuner, &mut buffer, &input);
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 16.0));
    }
}

/// Speech-like glide (no held notes): 180 to 260 Hz over 1.5 s.
fn spoken_glide() -> Vec<f32> {
    let frames = 48_000 * 3 / 2;
    let mut phase = 0.0_f64;
    (0..frames)
        .map(|n| {
            let hz = 180.0 * (260.0_f64 / 180.0).powf(n as f64 / frames as f64);
            phase += TAU * hz / f64::from(RATE);
            tone_sample(phase)
        })
        .collect()
}

/// Pitch (MIDI) every 10 ms from normalised autocorrelation, 150-330 Hz.
fn pitch_track(signal: &[f32]) -> Vec<f64> {
    const WINDOW: usize = 1_536;
    let lo = (f64::from(RATE) / 330.0) as usize;
    let hi = (f64::from(RATE) / 150.0) as usize;
    signal
        .windows(WINDOW + hi + 1)
        .step_by(480)
        .map(|frame| {
            let correlation = |lag: usize| {
                let (mut xy, mut xx, mut yy) = (0.0_f64, 0.0_f64, 0.0_f64);
                for i in 0..WINDOW {
                    let (a, b) = (f64::from(frame[i]), f64::from(frame[i + lag]));
                    xy += a * b;
                    xx += a * a;
                    yy += b * b;
                }
                xy / (xx * yy).sqrt().max(1e-30)
            };
            let lag = (lo..=hi)
                .max_by(|&a, &b| correlation(a).total_cmp(&correlation(b)))
                .unwrap();
            let (a, b, c) = (correlation(lag - 1), correlation(lag), correlation(lag + 1));
            let offset = 0.5 * (a - c) / (a - 2.0 * b + c);
            let hz = f64::from(RATE) / (lag as f64 + offset);
            69.0 + 12.0 * (hz / 440.0).log2()
        })
        .collect()
}

/// Fraction of frames within `CENTS_ON_NOTE` of a note of `intervals` in `key`.
fn on_scale(track: &[f64], key: i32, intervals: &[i32]) -> f64 {
    const CENTS_ON_NOTE: f64 = 20.0;
    let hits = track
        .iter()
        .filter(|&&pitch| {
            let note = pitch.round() as i32;
            (note - 1..=note + 1).any(|candidate| {
                intervals.contains(&(candidate - key).rem_euclid(12))
                    && (pitch - f64::from(candidate)).abs() * 100.0 < CENTS_ON_NOTE
            })
        })
        .count();
    hits as f64 / track.len() as f64
}

/// Number of times the nearest semitone of the track changes.
fn note_changes(track: &[f64]) -> usize {
    track
        .windows(2)
        .filter(|pair| pair[0].round() != pair[1].round())
        .count()
}

const MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
const PENTATONIC_MAJOR: [i32; 5] = [0, 2, 4, 7, 9];

fn tuned_glide(scale: u8, key: f32, speed_ms: f32, amount: f32) -> Vec<f64> {
    let (mut tuner, params, mut buffer) = prepared(1);
    params.scale.set(f32::from(scale));
    params.key.set(key);
    params.speed_ms.set(speed_ms);
    params.amount.set(amount);
    let out = run(&mut tuner, &mut buffer, &spoken_glide());
    let latency = tuner.latency_frames();
    pitch_track(&out[latency + 4_800..])
}

#[test]
fn spoken_glide_becomes_a_staircase_on_the_chosen_key_and_scale() {
    let input = pitch_track(&spoken_glide()[4_800..]);
    let c_major = tuned_glide(SCALE_MAJOR, 0.0, 0.0, 1.0);
    let f_sharp_major = tuned_glide(SCALE_MAJOR, 6.0, 0.0, 1.0);
    let pentatonic = tuned_glide(SCALE_PENTATONIC_MAJOR, 0.0, 0.0, 1.0);
    let slow = tuned_glide(SCALE_MAJOR, 0.0, 150.0, 1.0);
    let half = tuned_glide(SCALE_MAJOR, 0.0, 0.0, 0.5);
    let report = |name: &str, track: &[f64], key: i32, scale: &[i32]| {
        let value = on_scale(track, key, scale);
        eprintln!(
            "{name}: {:.0} % of frames on the scale, {} note changes",
            value * 100.0,
            note_changes(track)
        );
        value
    };
    let input_on = report("input on C major", &input, 0, &MAJOR);
    let c_on = report("C major", &c_major, 0, &MAJOR);
    let f_sharp_on = report("F# major", &f_sharp_major, 6, &MAJOR);
    let f_sharp_on_c = report("F# major measured on C major", &f_sharp_major, 0, &MAJOR);
    let pentatonic_on = report("C pentatonic", &pentatonic, 0, &PENTATONIC_MAJOR);
    let slow_on = report("C major, 150 ms", &slow, 0, &MAJOR);
    let half_on = report("C major, amount 0.5", &half, 0, &MAJOR);
    // Speed 0 snaps to the chosen key and scale; another key is off it.
    assert!(input_on < 0.4, "{input_on}");
    assert!(c_on > 0.85 && f_sharp_on > 0.85, "{c_on} {f_sharp_on}");
    assert!(f_sharp_on_c < 0.4, "{f_sharp_on_c}");
    // Wider scale steps give fewer, larger steps.
    assert!(pentatonic_on > 0.85, "{pentatonic_on}");
    assert!(note_changes(&pentatonic) < note_changes(&c_major));
    // A slow retune follows the glide; half the amount lands in between.
    assert!(slow_on < 0.5, "{slow_on}");
    assert!(
        half_on > input_on + 0.1 && half_on < c_on - 0.2,
        "{half_on}"
    );
}
