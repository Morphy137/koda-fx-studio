use super::*;

const SAMPLE_RATE: f32 = 48_000.0;
const BLOCK_FRAMES: usize = 480;
const SETTLE_FRAMES: usize = 48_000;
const MEASURE_FRAMES: usize = 48_000;
const RESPONSE_TOLERANCE_DB: f32 = 0.1;

fn spec(channels: usize) -> ProcessSpec {
    ProcessSpec {
        sample_rate: SAMPLE_RATE,
        max_block_frames: BLOCK_FRAMES,
        channels,
    }
}

fn prepared_eq(channels: usize) -> ParametricEq {
    let mut eq = ParametricEq::new();
    eq.prepare(&spec(channels));
    eq
}

fn set_band(
    eq: &ParametricEq,
    index: usize,
    kind: BiquadFilterKind,
    frequency_hz: f32,
    gain_db: f32,
    q: f32,
) {
    let params = eq.band_params(index).expect("band index in range");
    params.enabled.set(true);
    params.kind.set(kind);
    params.frequency_hz.set(frequency_hz);
    params.gain_db.set(gain_db);
    params.q.set(q);
}

fn sine(frequency_hz: f32, amplitude: f32, frames: usize) -> Vec<f32> {
    let step = std::f64::consts::TAU * f64::from(frequency_hz) / f64::from(SAMPLE_RATE);
    (0..frames)
        .map(|n| (f64::from(amplitude) * (step * n as f64).sin()) as f32)
        .collect()
}

fn run_mono(eq: &mut ParametricEq, input: &[f32], block: usize) -> Vec<f32> {
    let mut buffer = AudioBuffer::new(1, BLOCK_FRAMES);
    let mut output = Vec::with_capacity(input.len());
    for chunk in input.chunks(block) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        eq.process(&mut buffer);
        output.extend_from_slice(buffer.channel(0));
    }
    output
}

fn max_step(signal: &[f32]) -> f32 {
    signal
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

fn rms_db(signal: &[f32]) -> f32 {
    let energy: f64 = signal.iter().map(|x| f64::from(*x) * f64::from(*x)).sum();
    (10.0 * (energy / signal.len() as f64).log10()) as f32
}

fn measured_gain_db(eq: &mut ParametricEq, frequency_hz: f32) -> f32 {
    let input = sine(frequency_hz, 0.5, SETTLE_FRAMES + MEASURE_FRAMES);
    let output = run_mono(eq, &input, BLOCK_FRAMES);
    rms_db(&output[SETTLE_FRAMES..]) - rms_db(&input[SETTLE_FRAMES..])
}

fn flat_eq() -> ParametricEq {
    let eq = ParametricEq::new();
    eq.band_params(0).expect("band 0").enabled.set(false);
    let mut eq = eq;
    eq.prepare(&spec(1));
    eq
}

fn test_signal(frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|n| ((n * 7919 % 1009) as f32 / 504.5 - 1.0) * 0.8)
        .collect()
}

#[test]
fn defaults_follow_the_voice_layout() {
    let eq = ParametricEq::new();
    let settings = eq.settings();
    assert_eq!(settings.len(), EQ_BAND_COUNT);
    assert_eq!(settings[0].kind, BiquadFilterKind::HighPass);
    assert_eq!(settings[0].frequency_hz, 80.0);
    assert!(settings[0].enabled);
    assert_eq!(
        settings[EQ_BAND_COUNT - 1].kind,
        BiquadFilterKind::HighShelf
    );
    for band in &settings[1..EQ_BAND_COUNT - 1] {
        assert_eq!(band.kind, BiquadFilterKind::Peaking);
        assert_eq!(band.gain_db, 0.0);
    }
    let frequencies: Vec<f32> = settings.iter().map(|band| band.frequency_hz).collect();
    assert!(frequencies.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(eq.band_params(EQ_BAND_COUNT).is_none());
    assert_eq!(eq.latency_frames(), 0);
}

#[test]
fn kind_param_round_trips_every_kind() {
    let param = KindParam::new(BiquadFilterKind::Notch);
    let clone = param.clone();
    for kind in BiquadFilterKind::ALL {
        clone.set(kind);
        assert_eq!(param.get(), kind);
    }
}

#[test]
fn parameters_are_clamped_to_their_ranges() {
    let params = EqBandParams::new(true, BiquadFilterKind::Peaking, 1.0, 100.0, 100.0);
    assert_eq!(params.frequency_hz.get(), EQ_MIN_FREQUENCY_HZ);
    assert_eq!(params.gain_db.get(), EQ_MAX_GAIN_DB);
    assert_eq!(params.q.get(), EQ_MAX_Q);
}

#[test]
fn flat_eq_is_bit_exact_pass_through() {
    let mut eq = flat_eq();
    let input = test_signal(4_800);
    let output = run_mono(&mut eq, &input, 100);
    assert!(
        output
            .iter()
            .zip(&input)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}

#[test]
fn zero_gain_bands_stay_exact_whatever_their_frequency_and_q() {
    let mut eq = flat_eq();
    set_band(&eq, 2, BiquadFilterKind::Peaking, 5_000.0, 0.0, 12.0);
    set_band(&eq, 7, BiquadFilterKind::HighShelf, 300.0, 0.0, 0.3);
    let input = test_signal(4_800);
    let output = run_mono(&mut eq, &input, BLOCK_FRAMES);
    assert!(
        output
            .iter()
            .zip(&input)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}

#[test]
fn summed_response_matches_measured_response() {
    let configure = |eq: &ParametricEq| {
        set_band(
            eq,
            1,
            BiquadFilterKind::LowShelf,
            200.0,
            -4.0,
            BUTTERWORTH_Q,
        );
        set_band(eq, 2, BiquadFilterKind::Peaking, 1_000.0, 6.0, 2.0);
        set_band(eq, 4, BiquadFilterKind::Peaking, 3_000.0, -9.0, 1.5);
        set_band(eq, 6, BiquadFilterKind::Notch, 7_500.0, 0.0, 4.0);
        set_band(
            eq,
            7,
            BiquadFilterKind::HighShelf,
            6_000.0,
            4.0,
            BUTTERWORTH_Q,
        );
    };
    for frequency in [
        60.0, 150.0, 500.0, 1_000.0, 1_500.0, 3_000.0, 5_000.0, 12_000.0,
    ] {
        let mut eq = ParametricEq::new();
        configure(&eq);
        eq.prepare(&spec(1));
        let mut expected = [0.0];
        ParametricEq::response_db(&eq.settings(), &[frequency], SAMPLE_RATE, &mut expected);
        let measured = measured_gain_db(&mut eq, frequency);
        assert!(
            (measured - expected[0]).abs() < RESPONSE_TOLERANCE_DB,
            "{frequency} Hz: measured {measured}, expected {}",
            expected[0]
        );
    }
}

#[test]
fn response_ignores_disabled_bands_and_adds_enabled_ones() {
    let single = EqBandSettings {
        enabled: true,
        kind: BiquadFilterKind::Peaking,
        frequency_hz: 1_000.0,
        gain_db: 6.0,
        q: 2.0,
    };
    let disabled = EqBandSettings {
        enabled: false,
        gain_db: 12.0,
        ..single
    };
    let frequencies = [1_000.0, 2_000.0];
    let mut one = [0.0; 2];
    let mut two = [0.0; 2];
    let mut with_disabled = [0.0; 2];
    ParametricEq::response_db(&[single], &frequencies, SAMPLE_RATE, &mut one);
    ParametricEq::response_db(&[single, single], &frequencies, SAMPLE_RATE, &mut two);
    ParametricEq::response_db(
        &[single, disabled],
        &frequencies,
        SAMPLE_RATE,
        &mut with_disabled,
    );
    assert!((one[0] - 6.0).abs() < 0.02);
    assert!((two[0] - 12.0).abs() < 0.04);
    assert_eq!(one, with_disabled);
}

#[test]
fn response_handles_short_output_and_empty_bands() {
    let mut out = [1.0; 1];
    ParametricEq::response_db(&[], &[100.0, 200.0], SAMPLE_RATE, &mut out);
    assert_eq!(out, [0.0]);
}

#[test]
fn gain_changes_do_not_click() {
    let mut eq = flat_eq();
    set_band(&eq, 3, BiquadFilterKind::Peaking, 1_000.0, 0.0, 2.0);
    eq.prepare(&spec(1));
    let input = sine(1_000.0, 0.5, 24_000);
    let mut output = run_mono(&mut eq, &input[..4_800], BLOCK_FRAMES);
    set_band(&eq, 3, BiquadFilterKind::Peaking, 1_000.0, 12.0, 2.0);
    output.extend(run_mono(&mut eq, &input[4_800..], BLOCK_FRAMES));
    let bound = max_step(&input) * 4.0 * 1.25;
    assert!(
        max_step(&output) < bound,
        "{} vs {bound}",
        max_step(&output)
    );
    assert!(rms_db(&output[20_000..]) > rms_db(&input[20_000..]) + 11.5);
}

#[test]
fn frequency_sweep_does_not_click() {
    let mut eq = flat_eq();
    set_band(&eq, 3, BiquadFilterKind::Peaking, 500.0, 12.0, 4.0);
    eq.prepare(&spec(1));
    let input = sine(1_000.0, 0.5, 24_000);
    let mut output = run_mono(&mut eq, &input[..4_800], BLOCK_FRAMES);
    set_band(&eq, 3, BiquadFilterKind::Peaking, 4_000.0, 12.0, 4.0);
    output.extend(run_mono(&mut eq, &input[4_800..12_000], BLOCK_FRAMES));
    set_band(&eq, 3, BiquadFilterKind::Peaking, 1_000.0, 12.0, 0.5);
    output.extend(run_mono(&mut eq, &input[12_000..], BLOCK_FRAMES));
    let bound = max_step(&input) * 4.0 * 1.25;
    assert!(
        max_step(&output) < bound,
        "{} vs {bound}",
        max_step(&output)
    );
}

#[test]
fn enabling_and_disabling_a_peaking_band_does_not_click() {
    let mut eq = flat_eq();
    set_band(&eq, 3, BiquadFilterKind::Peaking, 1_000.0, 12.0, 2.0);
    eq.band_params(3).expect("band").enabled.set(false);
    eq.prepare(&spec(1));
    let input = sine(1_000.0, 0.5, 30_000);
    let mut output = run_mono(&mut eq, &input[..4_800], BLOCK_FRAMES);
    eq.band_params(3).expect("band").enabled.set(true);
    output.extend(run_mono(&mut eq, &input[4_800..15_000], BLOCK_FRAMES));
    eq.band_params(3).expect("band").enabled.set(false);
    output.extend(run_mono(&mut eq, &input[15_000..], BLOCK_FRAMES));
    let bound = max_step(&input) * 4.0 * 1.25;
    assert!(
        max_step(&output) < bound,
        "{} vs {bound}",
        max_step(&output)
    );
    assert_eq!(&output[output.len() - 100..], &input[input.len() - 100..]);
}

#[test]
fn enabling_and_disabling_the_high_pass_does_not_click() {
    let mut eq = ParametricEq::new();
    let high_pass = eq.band_params(0).expect("band 0");
    high_pass.enabled.set(false);
    eq.prepare(&spec(1));
    let input = sine(200.0, 0.5, 30_000);
    let mut output = run_mono(&mut eq, &input[..4_800], BLOCK_FRAMES);
    high_pass.enabled.set(true);
    output.extend(run_mono(&mut eq, &input[4_800..15_000], BLOCK_FRAMES));
    high_pass.enabled.set(false);
    output.extend(run_mono(&mut eq, &input[15_000..], BLOCK_FRAMES));
    let bound = max_step(&input) * 1.5;
    assert!(
        max_step(&output) < bound,
        "{} vs {bound}",
        max_step(&output)
    );
}

#[test]
fn fully_disabled_band_clears_its_state() {
    let mut eq = ParametricEq::new();
    eq.prepare(&spec(1));
    let input = sine(100.0, 0.5, 4_800);
    run_mono(&mut eq, &input, BLOCK_FRAMES);
    assert!(!eq.bands[0].state_clear);
    eq.band_params(0).expect("band 0").enabled.set(false);
    run_mono(&mut eq, &input, BLOCK_FRAMES);
    assert!(eq.bands[0].state_clear);
    assert!(eq.bands[0].bypassed);
    assert_eq!(eq.bands[0].filters[0].process_sample(0.0), 0.0);
}

#[test]
fn static_settings_do_no_coefficient_work() {
    let mut eq = ParametricEq::new();
    eq.prepare(&spec(1));
    let params = eq.band_params(3).expect("band 3");
    params.gain_db.set(6.0);
    run_mono(&mut eq, &sine(500.0, 0.3, 4_800), BLOCK_FRAMES);
    let band = &eq.bands[3];
    assert!(!band.is_ramping());
    assert!(!band.coefficients_dirty);
    let before = band.filters[0].coefficients();
    run_mono(&mut eq, &sine(500.0, 0.3, 4_800), BLOCK_FRAMES);
    assert_eq!(eq.bands[3].filters[0].coefficients(), before);
}

#[test]
fn mono_and_stereo_behave_identically_per_channel() {
    let configure = |eq: &ParametricEq| {
        set_band(eq, 2, BiquadFilterKind::Peaking, 900.0, 8.0, 1.5);
        set_band(eq, 5, BiquadFilterKind::Peaking, 3_000.0, -6.0, 3.0);
    };
    let mut mono = ParametricEq::new();
    configure(&mono);
    mono.prepare(&spec(1));
    let mut stereo = ParametricEq::new();
    configure(&stereo);
    stereo.prepare(&spec(2));

    let left_in = test_signal(9_600);
    let mono_out = run_mono(&mut mono, &left_in, BLOCK_FRAMES);

    let mut buffer = AudioBuffer::new(2, BLOCK_FRAMES);
    let mut left_out = Vec::new();
    let mut right_out = Vec::new();
    for chunk in left_in.chunks(BLOCK_FRAMES) {
        buffer.set_frames(chunk.len());
        buffer.channel_mut(0).copy_from_slice(chunk);
        buffer.channel_mut(1).fill(0.0);
        stereo.process(&mut buffer);
        left_out.extend_from_slice(buffer.channel(0));
        right_out.extend_from_slice(buffer.channel(1));
    }
    assert_eq!(left_out, mono_out);
    assert!(right_out.iter().all(|sample| *sample == 0.0));
}

#[test]
fn output_is_independent_of_block_size() {
    let configure = |eq: &ParametricEq| {
        set_band(eq, 2, BiquadFilterKind::Peaking, 900.0, 8.0, 1.5);
        set_band(eq, 7, BiquadFilterKind::HighShelf, 5_000.0, -5.0, 0.8);
    };
    let input = test_signal(9_600);
    let mut reference: Option<Vec<f32>> = None;
    for block in [1, 7, 64, 480] {
        let mut eq = ParametricEq::new();
        eq.band_params(0).expect("band 0").enabled.set(false);
        eq.prepare(&spec(1));
        let before = run_mono(&mut eq, &input[..960], block);
        configure(&eq);
        eq.band_params(0).expect("band 0").enabled.set(true);
        set_band(&eq, 3, BiquadFilterKind::Notch, 2_000.0, 0.0, 3.0);
        let mut output = before;
        output.extend(run_mono(&mut eq, &input[960..], block));
        match &reference {
            None => reference = Some(output),
            Some(expected) => {
                // Parameter changes land on the same control-period boundary
                // only when the change happens at a boundary: 960 = 30 * 32.
                for (a, b) in output.iter().zip(expected) {
                    assert!((a - b).abs() < 1e-5, "block {block}: {a} vs {b}");
                }
            }
        }
    }
}

#[test]
fn extreme_settings_keep_the_output_finite() {
    for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
        let mut eq = ParametricEq::new();
        for index in 0..EQ_BAND_COUNT {
            let kind = BiquadFilterKind::ALL[index % BiquadFilterKind::ALL.len()];
            set_band(
                &eq,
                index,
                kind,
                20.0 + 2_500.0 * index as f32,
                EQ_MAX_GAIN_DB,
                EQ_MAX_Q,
            );
        }
        eq.prepare(&ProcessSpec {
            sample_rate,
            ..spec(1)
        });
        let mut impulse = vec![0.0; 20_000];
        impulse[0] = 1.0;
        let output = run_mono(&mut eq, &impulse, BLOCK_FRAMES);
        assert!(output.iter().all(|sample| sample.is_finite()));
        let mut sweep = test_signal(20_000);
        sweep.iter_mut().for_each(|sample| *sample *= 0.1);
        let params = eq.params();
        for step in 0..40 {
            for band in &params {
                band.frequency_hz
                    .set(if step % 2 == 0 { 20.0 } else { 20_000.0 });
                band.gain_db.set(if step % 3 == 0 {
                    -EQ_MAX_GAIN_DB
                } else {
                    EQ_MAX_GAIN_DB
                });
            }
            let output = run_mono(&mut eq, &sweep[..BLOCK_FRAMES], BLOCK_FRAMES);
            assert!(output.iter().all(|sample| sample.is_finite()));
        }
    }
}

#[test]
fn long_silence_leaves_no_denormals() {
    let mut eq = ParametricEq::new();
    set_band(&eq, 3, BiquadFilterKind::Peaking, 200.0, 12.0, 8.0);
    eq.prepare(&spec(1));
    run_mono(&mut eq, &test_signal(BLOCK_FRAMES), BLOCK_FRAMES);
    let silence = vec![0.0; BLOCK_FRAMES];
    for _ in 0..2_000 {
        let output = run_mono(&mut eq, &silence, BLOCK_FRAMES);
        assert!(
            output
                .iter()
                .all(|sample| *sample == 0.0 || sample.is_normal())
        );
    }
}

#[test]
fn reset_restores_a_clean_state() {
    let mut eq = ParametricEq::new();
    eq.prepare(&spec(1));
    run_mono(&mut eq, &test_signal(BLOCK_FRAMES), BLOCK_FRAMES);
    eq.reset();
    let output = run_mono(&mut eq, &vec![0.0; BLOCK_FRAMES], BLOCK_FRAMES);
    assert!(output.iter().all(|sample| *sample == 0.0));
}

#[test]
fn oversized_blocks_and_odd_sizes_never_panic() {
    let mut eq = prepared_eq(2);
    let mut buffer = AudioBuffer::new(2, BLOCK_FRAMES);
    for frames in [0, 1, 31, 32, 33, 479, 480, 10_000] {
        buffer.set_frames(frames);
        eq.process(&mut buffer);
    }
}
