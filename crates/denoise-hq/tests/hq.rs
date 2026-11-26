//! Behaviour of the DeepFilterNet engine and of the engine selector.

mod common;

use common::{BLOCK, Noise, rms, run, sine, spec, wait_until_ready};
use deep_filter_rt::tract::DfTract;
use fs_denoise_hq::{
    DenoiseEngine, DenoiseSelector, HqDenoiser, HqStatus, LATENCY_FRAMES, MODEL_DELAY_FRAMES,
};
use fs_dsp::denoise::{Denoiser, DenoiserParams};
use fs_dsp::processor::Processor;

fn ready_engine_with_params(channels: usize) -> (HqDenoiser, DenoiserParams) {
    let params = Denoiser::new().params();
    let mut engine = HqDenoiser::new(params.clone());
    engine.prepare(&spec(channels));
    engine.handle().request();
    wait_until_ready(&engine.handle());
    (engine, params)
}

fn ready_engine(channels: usize) -> HqDenoiser {
    ready_engine_with_params(channels).0
}

#[test]
fn the_declared_model_delay_matches_the_model() {
    assert_eq!(DfTract::default().delay(), MODEL_DELAY_FRAMES);
    assert_eq!(ready_engine(1).latency_frames(), LATENCY_FRAMES);
}

#[test]
fn the_model_stays_unloaded_until_requested() {
    let mut engine = HqDenoiser::new(Denoiser::new().params());
    engine.prepare(&spec(1));
    assert_eq!(engine.handle().status(), HqStatus::Idle);
    assert!(!engine.is_ready());
    engine.handle().request();
    wait_until_ready(&engine.handle());
    assert_eq!(engine.handle().status(), HqStatus::Ready);
}

#[test]
fn a_fully_dry_mix_is_the_input_delayed_by_the_declared_latency() {
    let (mut engine, params) = ready_engine_with_params(1);
    params.mix.set(0.0);
    let mut noise = Noise::new(7);
    let input: Vec<f32> = (0..60 * BLOCK).map(|_| 0.1 * noise.next()).collect();
    let output = run(&mut engine, std::slice::from_ref(&input));
    let settle = 2 * LATENCY_FRAMES; // the 20 ms mix ramp is long over
    for index in settle..input.len() {
        let expected = input[index - LATENCY_FRAMES];
        assert!(
            (output[0][index] - expected).abs() < 1.0e-6,
            "sample {index}: {} vs {expected}",
            output[0][index]
        );
    }
}

#[test]
fn it_removes_steady_hiss_and_never_produces_nan() {
    let params = Denoiser::new().params();
    let mut engine = HqDenoiser::new(params.clone());
    engine.prepare(&spec(1));
    engine.handle().request();
    wait_until_ready(&engine.handle());
    let mut noise = Noise::new(42);
    let hiss: Vec<f32> = (0..300 * BLOCK).map(|_| 0.02 * noise.next()).collect();
    let output = run(&mut engine, std::slice::from_ref(&hiss));
    assert!(output[0].iter().all(|sample| sample.is_finite()));
    let tail = 200 * BLOCK;
    let before = rms(&hiss[tail..]);
    let after = rms(&output[0][tail..]);
    assert!(
        after < before * 0.25,
        "hiss only went from {before} to {after}"
    );
}

#[test]
fn non_finite_input_does_not_poison_the_output() {
    let mut engine = ready_engine(1);
    let mut input = sine(40 * BLOCK, 200.0, 0.2);
    input[5000] = f32::NAN;
    input[6000] = f32::INFINITY;
    let output = run(&mut engine, &[input]);
    assert!(output[0].iter().all(|sample| sample.is_finite()));
}

#[test]
fn stereo_runs_both_channels() {
    let mut engine = ready_engine(2);
    let left = sine(30 * BLOCK, 220.0, 0.1);
    let right = sine(30 * BLOCK, 330.0, 0.1);
    let output = run(&mut engine, &[left, right]);
    assert!(output.iter().flatten().all(|sample| sample.is_finite()));
}

#[test]
fn unsupported_sample_rates_pass_the_signal_through_delayed() {
    let mut engine = HqDenoiser::new(Denoiser::new().params());
    let mut odd = spec(1);
    odd.sample_rate = 44_100.0;
    engine.prepare(&odd);
    engine.handle().request();
    assert!(!engine.is_ready());
    let input = sine(20 * BLOCK, 200.0, 0.2);
    let output = run(&mut engine, std::slice::from_ref(&input));
    for index in LATENCY_FRAMES..input.len() {
        assert!((output[0][index] - input[index - LATENCY_FRAMES]).abs() < 1.0e-6);
    }
}

#[test]
fn a_selector_starts_on_the_standard_engine_with_its_latency() {
    let mut selector = DenoiseSelector::new();
    selector.prepare(&spec(1));
    assert_eq!(selector.control().requested(), DenoiseEngine::Standard);
    assert_eq!(selector.latency_frames(), BLOCK);
}

#[test]
fn switching_engines_is_click_free_and_changes_the_declared_latency() {
    let mut selector = DenoiseSelector::new();
    let params = selector.params();
    params.mix.set(0.0); // both engines then reproduce the input, differing only in delay
    selector.prepare(&spec(1));
    let control = selector.control();
    control.request(DenoiseEngine::HighQuality);

    let input = sine(300 * BLOCK, 440.0, 0.3);
    let output = run(&mut selector, std::slice::from_ref(&input));

    assert_eq!(selector.latency_frames(), LATENCY_FRAMES);
    // The slope of the 440 Hz sine bounds consecutive-sample differences; a hard switch between
    // the two delays would jump by up to twice the amplitude.
    let max_slope = 0.3 * std::f32::consts::TAU * 440.0 / 48_000.0;
    let settle = BLOCK; // skip the start-up silence of the first engine
    let worst = output[0][settle..]
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        worst < 1.5 * max_slope,
        "jump of {worst} (slope {max_slope})"
    );
    // Once settled, the output is the input delayed by the new engine's latency.
    let last = input.len() - BLOCK;
    assert!((output[0][last] - input[last - LATENCY_FRAMES]).abs() < 1.0e-5);
}

#[test]
fn switching_back_returns_to_the_standard_latency() {
    let mut selector = DenoiseSelector::new();
    selector.params().mix.set(0.0);
    selector.prepare(&spec(1));
    let control = selector.control();
    control.request(DenoiseEngine::HighQuality);
    let input = vec![sine(200 * BLOCK, 440.0, 0.3)];
    let _ = run(&mut selector, &input);
    assert_eq!(selector.latency_frames(), LATENCY_FRAMES);
    control.request(DenoiseEngine::Standard);
    let output = run(&mut selector, &input);
    assert_eq!(selector.latency_frames(), BLOCK);
    assert!(output[0].iter().all(|sample| sample.is_finite()));
}

#[test]
fn the_selector_stays_on_standard_if_the_model_never_loads() {
    let mut selector = DenoiseSelector::new();
    let mut odd = spec(1);
    odd.sample_rate = 44_100.0; // the high-quality engine cannot run here
    selector.prepare(&odd);
    selector.control().request(DenoiseEngine::HighQuality);
    let input = vec![sine(40 * BLOCK, 440.0, 0.3)];
    let output = run(&mut selector, &input);
    assert!(output[0].iter().all(|sample| sample.is_finite()));
    assert_eq!(selector.latency_frames(), BLOCK);
}

#[test]
fn a_new_session_with_the_same_layout_keeps_the_loaded_model() {
    let mut engine = ready_engine(1);
    engine.prepare(&spec(1));
    // No reload: the model is usable right away and the output stays clean.
    assert!(engine.is_ready());
    assert_eq!(engine.handle().status(), HqStatus::Ready);
    let output = run(&mut engine, &[sine(40 * BLOCK, 200.0, 0.2)]);
    assert!(output[0].iter().all(|sample| sample.is_finite()));
}

#[test]
fn a_new_channel_layout_loads_a_new_model_without_blocking() {
    let mut engine = ready_engine(1);
    let started = std::time::Instant::now();
    engine.prepare(&spec(2));
    assert!(
        started.elapsed() < std::time::Duration::from_millis(100),
        "prepare waited {:?}",
        started.elapsed()
    );
    assert!(
        !engine.is_ready(),
        "a two-channel model must be loaded first"
    );
    wait_until_ready(&engine.handle());
    let output = run(
        &mut engine,
        &[sine(30 * BLOCK, 220.0, 0.1), sine(30 * BLOCK, 330.0, 0.1)],
    );
    assert!(output.iter().flatten().all(|sample| sample.is_finite()));
}
