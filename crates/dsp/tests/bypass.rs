//! Bit-exact bypass: a bypassed module (or a chain whose modules are all bypassed) must
//! reproduce its input exactly, delayed by the declared `latency_frames()` if it has any.

mod common;

use common::{MAX_FRAMES, Module, all_modules, prepare, run, voice_like, white_noise};
use fs_dsp::chain::{ProcessorChain, ProcessorId};
use fs_dsp::processor::{AudioBuffer, Processor};

const BLOCK_SIZES: [usize; 6] = [480, 1, 1024, 333, 480, 64];
const FRAMES: usize = 48_000;
/// Frames ignored at the start, while latency or smoothing settle.
const WARM_UP: usize = 4_096;

/// Asserts `output[n + latency] == input[n]` bit for bit after the warm-up.
fn assert_delayed_copy(name: &str, input: &[f32], output: &[f32], latency: usize) {
    for n in WARM_UP..input.len() - latency {
        assert_eq!(
            output[n + latency].to_bits(),
            input[n].to_bits(),
            "{name}: output[{}] = {} but input[{n}] = {} (latency {latency})",
            n + latency,
            output[n + latency],
            input[n]
        );
    }
}

fn test_signals() -> Vec<(&'static str, Vec<f32>)> {
    vec![
        ("voice-like", voice_like(FRAMES)),
        ("noise", white_noise(0.9, FRAMES, 3)),
        ("full-scale noise", white_noise(1.0, FRAMES, 4)),
        ("quiet noise", white_noise(1.0e-4, FRAMES, 5)),
    ]
}

/// Parameter state in which a module must act as a pass-through, with the reason.
fn neutralize(module: &Module) {
    let knob = |index: usize| &module.knobs.0[index];
    match module.name {
        // Every band disabled (each band has 5 knobs, `enabled` first).
        "eq" => {
            for band in 0..fs_dsp::eq::EQ_BAND_COUNT {
                knob(band * 5).set_fraction(0.0);
            }
        }
        // threshold, hysteresis, ratio, range, ...: range 0 dB means no attenuation.
        "gate" => knob(3).set_fraction(1.0),
        // mix 0, makeup 0.
        "compressor" => {
            knob(5).set_fraction(0.0);
            knob(6).set_fraction(0.0);
        }
        // range 0 dB.
        "deesser" => knob(3).set_fraction(0.0),
        // mix 0 and 0 dB output.
        "saturator" => {
            knob(1).set_fraction(0.0);
            knob(2).set_fraction(1.0);
        }
        // mix 0.
        "denoiser" => knob(0).set_fraction(0.0),
        // Ceiling 0 dBFS with a peak-safe signal is checked separately; here: nothing to do.
        "limiter" => knob(0).set_fraction(1.0),
        // Default 0 dB.
        "gain" => {}
        other => panic!("unknown module {other}"),
    }
}

#[test]
fn neutral_modules_reproduce_the_input_exactly_after_their_latency() {
    for mut module in all_modules() {
        neutralize(&module);
        for channels in [1, 2] {
            for (signal_name, signal) in test_signals() {
                // The limiter is only transparent below its ceiling.
                let signal: Vec<f32> = if module.name == "limiter" {
                    signal.iter().map(|sample| sample * 0.9).collect()
                } else {
                    signal
                };
                module.processor.reset();
                let mut buffer = prepare(module.processor.as_mut(), channels);
                let latency = module.processor.latency_frames();
                let output = run(
                    module.processor.as_mut(),
                    &mut buffer,
                    &signal,
                    &BLOCK_SIZES,
                    |_| {},
                );
                assert_delayed_copy(
                    &format!("{} / {signal_name} / {channels} ch", module.name),
                    &signal,
                    &output,
                    latency,
                );
            }
        }
    }
}

// -- Chain ---------------------------------------------------------------------------------

fn chain_with_all_modules(channels: usize) -> (ProcessorChain, fs_dsp::chain::ChainController) {
    let (chain, mut controller) = ProcessorChain::new(common::spec(channels));
    for (index, module) in all_modules().into_iter().enumerate() {
        controller
            .insert(ProcessorId(index as u32), index, module.processor)
            .expect("insert");
    }
    (chain, controller)
}

fn run_chain(chain: &mut ProcessorChain, channels: usize, signal: &[f32]) -> Vec<f32> {
    let mut buffer = AudioBuffer::new(channels, MAX_FRAMES);
    run(chain, &mut buffer, signal, &BLOCK_SIZES, |_| {})
}

#[test]
fn chain_with_every_module_bypassed_is_a_bit_exact_zero_latency_copy() {
    for channels in [1, 2] {
        for (signal_name, signal) in test_signals() {
            let (mut chain, mut controller) = chain_with_all_modules(channels);
            for index in 0..8 {
                controller
                    .set_bypassed(ProcessorId(index), true)
                    .expect("bypass");
            }
            chain.prepare(&common::spec(channels));
            let output = run_chain(&mut chain, channels, &signal);
            assert_eq!(chain.latency_frames(), 0, "bypassed slots add no latency");
            // The slots fade out over `BYPASS_FADE_SECONDS`; after that it is exact.
            assert_delayed_copy(
                &format!("chain / {signal_name} / {channels} ch"),
                &signal,
                &output,
                0,
            );
        }
    }
}

#[test]
fn chain_returns_to_a_bit_exact_copy_after_modules_are_bypassed_mid_stream() {
    let (mut chain, mut controller) = chain_with_all_modules(1);
    chain.prepare(&common::spec(1));
    let signal = voice_like(2 * FRAMES);
    let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
    let mut output = Vec::new();
    for (half, chunk) in signal.chunks(FRAMES).enumerate() {
        if half == 1 {
            for index in 0..8 {
                controller
                    .set_bypassed(ProcessorId(index), true)
                    .expect("bypass");
            }
        }
        output.extend(run(&mut chain, &mut buffer, chunk, &BLOCK_SIZES, |_| {}));
    }
    // 10 ms fade (480 frames) plus a margin; everything after must be exact.
    let settled = FRAMES + 2_048;
    assert_eq!(chain.latency_frames(), 0);
    for n in settled..signal.len() {
        assert_eq!(output[n].to_bits(), signal[n].to_bits(), "frame {n}");
    }
}

#[test]
fn empty_chain_is_a_bit_exact_copy() {
    let (mut chain, _controller) = ProcessorChain::new(common::spec(2));
    let signal = white_noise(1.0, FRAMES, 9);
    let output = run_chain(&mut chain, 2, &signal);
    assert_delayed_copy("empty chain", &signal, &output, 0);
}

/// Guards the tests above against passing vacuously: with their working defaults these
/// modules do change the signal.
#[test]
fn active_modules_do_change_the_signal() {
    let signal = voice_like(FRAMES);
    for mut module in all_modules() {
        if !["eq", "compressor", "saturator", "denoiser"].contains(&module.name) {
            continue;
        }
        let mut buffer = prepare(module.processor.as_mut(), 1);
        let latency = module.processor.latency_frames();
        let output = run(
            module.processor.as_mut(),
            &mut buffer,
            &signal,
            &BLOCK_SIZES,
            |_| {},
        );
        let differs = (WARM_UP..signal.len() - latency)
            .any(|n| output[n + latency].to_bits() != signal[n].to_bits());
        assert!(differs, "{} left the signal untouched", module.name);
    }
}
