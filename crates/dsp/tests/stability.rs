//! Stability: no processor may ever emit NaN, infinity or an absurdly large sample, whatever
//! the input signal, the parameter values or the speed at which they change.

mod common;

use common::{
    Knobs, MAX_FRAMES, Module, Rng, SAMPLE_RATE_HZ, all_modules, prepare, run, sine, white_noise,
};
use fs_dsp::chain::{ProcessorChain, ProcessorId};
use fs_dsp::processor::{AudioBuffer, Processor};

const SECOND: usize = SAMPLE_RATE_HZ as usize;
const BLOCK_SIZES: [usize; 8] = [480, 1, 64, 1024, 333, 480, 7, 512];

/// Largest magnitude any module may produce for a full-scale input at default settings.
const SANE_PEAK: f32 = 16.0;
/// The equaliser at extreme settings (eight stacked +24 dB resonant shelves) has no useful
/// bound, only finiteness matters.
const EQ_EXTREME_PEAK: f32 = f32::MAX;

struct Stimulus {
    name: &'static str,
    samples: Vec<f32>,
}

fn stimuli() -> Vec<Stimulus> {
    let frames = SECOND;
    let mut impulses = vec![0.0_f32; frames];
    for position in [0, 1, 479, 480, 481, 5_000, 20_000, 47_999] {
        impulses[position] = 1.0;
    }
    impulses[10_000] = -1.0;
    let mut nyquist: Vec<f32> = (0..frames)
        .map(|n| if n % 2 == 0 { 1.0 } else { -1.0 })
        .collect();
    nyquist[0] = 1.0;
    let sweep: Vec<f32> = (0..frames)
        .scan(0.0_f64, |phase, n| {
            // Exponential sweep 20 Hz -> 20 kHz.
            let progress = n as f64 / frames as f64;
            let frequency = 20.0 * 1000.0_f64.powf(progress);
            *phase += std::f64::consts::TAU * frequency / f64::from(SAMPLE_RATE_HZ);
            Some(0.9 * phase.sin() as f32)
        })
        .collect();
    // Alternating loud noise and silence exercises gates, expanders and release paths.
    let bursts: Vec<f32> = white_noise(1.0, frames, 11)
        .into_iter()
        .enumerate()
        .map(|(n, sample)| if (n / 4_800) % 2 == 0 { sample } else { 0.0 })
        .collect();
    vec![
        Stimulus {
            name: "silence",
            samples: vec![0.0; frames],
        },
        Stimulus {
            name: "full-scale noise",
            samples: white_noise(1.0, frames, 1),
        },
        Stimulus {
            name: "noise bursts",
            samples: bursts,
        },
        Stimulus {
            name: "positive DC",
            samples: vec![1.0; frames],
        },
        Stimulus {
            name: "negative DC",
            samples: vec![-1.0; frames],
        },
        Stimulus {
            name: "impulses",
            samples: impulses,
        },
        Stimulus {
            name: "nyquist square",
            samples: nyquist,
        },
        Stimulus {
            name: "full-scale sine",
            samples: sine(997.0, 1.0, frames),
        },
        Stimulus {
            name: "sweep",
            samples: sweep,
        },
        Stimulus {
            name: "overdriven noise (+12 dB)",
            samples: white_noise(4.0, frames, 2),
        },
        Stimulus {
            name: "denormal noise",
            samples: white_noise(1.0e-40, frames, 3),
        },
        Stimulus {
            name: "near-denormal noise",
            samples: white_noise(1.0e-30, frames, 4),
        },
        Stimulus {
            name: "denormal tail after a loud burst",
            samples: (0..frames)
                .map(|n| {
                    if n < 2_000 {
                        0.8 * (n as f32 * 0.05).sin()
                    } else {
                        1.0e-39
                    }
                })
                .collect(),
        },
    ]
}

fn assert_sane(name: &str, case: &str, output: &[f32], bound: f32) {
    for (index, sample) in output.iter().enumerate() {
        assert!(
            sample.is_finite() && sample.abs() <= bound,
            "{name} / {case}: sample {index} is {sample} (bound {bound})"
        );
    }
}

/// Runs `module` over every stimulus, setting parameters via `configure` before each block.
fn exercise(
    mut module: Module,
    bound: f32,
    case: &str,
    mut configure: impl FnMut(&Knobs, usize, &mut Rng),
) {
    for channels in [1, 2] {
        for stimulus in stimuli() {
            let mut rng = Rng::new(0xC0FFEE);
            module.processor.reset();
            let mut buffer = prepare(module.processor.as_mut(), channels);
            let Module {
                name,
                processor,
                knobs,
            } = &mut module;
            let output = run(
                processor.as_mut(),
                &mut buffer,
                &stimulus.samples,
                &BLOCK_SIZES,
                |block| configure(knobs, block, &mut rng),
            );
            let label = format!("{case}, {channels} ch, {}", stimulus.name);
            assert_sane(name, &label, &output, bound);
        }
    }
}

/// A module is rebuilt for every scenario so no state leaks between them.
fn for_each_module(mut scenario: impl FnMut(Module)) {
    for module in all_modules() {
        scenario(module);
    }
}

#[test]
fn modules_with_default_parameters_stay_finite_and_bounded() {
    for_each_module(|module| exercise(module, SANE_PEAK, "defaults", |_, _, _| {}));
}

#[test]
fn modules_with_every_parameter_at_its_minimum_or_maximum_stay_finite() {
    for fraction in [0.0, 1.0] {
        for_each_module(|module| {
            let bound = if module.name == "eq" {
                EQ_EXTREME_PEAK
            } else {
                SANE_PEAK * 64.0
            };
            module.knobs.set_all(fraction);
            exercise(module, bound, &format!("all at {fraction}"), |_, _, _| {});
        });
    }
}

#[test]
fn modules_with_random_extreme_parameter_corners_stay_finite() {
    for_each_module(|module| {
        let bound = if module.name == "eq" {
            EQ_EXTREME_PEAK
        } else {
            SANE_PEAK * 64.0
        };
        exercise(module, bound, "static corner", |knobs, block, rng| {
            if block == 0 {
                knobs.randomize_extremes(rng);
            }
        });
    });
}

#[test]
fn modules_survive_fast_parameter_sweeps_every_block() {
    for_each_module(|module| {
        let bound = if module.name == "eq" {
            EQ_EXTREME_PEAK
        } else {
            SANE_PEAK * 64.0
        };
        exercise(module, bound, "random sweep", |knobs, _, rng| {
            knobs.randomize(rng);
        });
    });
    for_each_module(|module| {
        let bound = if module.name == "eq" {
            EQ_EXTREME_PEAK
        } else {
            SANE_PEAK * 64.0
        };
        exercise(module, bound, "corner flipping", |knobs, _, rng| {
            knobs.randomize_extremes(rng);
        });
    });
}

#[test]
fn modules_recover_after_reset_in_the_middle_of_a_signal() {
    for_each_module(|mut module| {
        let signal = white_noise(1.0, SECOND / 2, 5);
        let mut buffer = prepare(module.processor.as_mut(), 1);
        for _ in 0..6 {
            let output = run(
                module.processor.as_mut(),
                &mut buffer,
                &signal,
                &BLOCK_SIZES,
                |_| {},
            );
            assert_sane(module.name, "reset loop", &output, SANE_PEAK);
            module.processor.reset();
        }
    });
}

#[test]
fn modules_can_be_prepared_repeatedly_while_running() {
    for_each_module(|mut module| {
        let signal = white_noise(0.7, 4_000, 6);
        for _ in 0..4 {
            let mut buffer = prepare(module.processor.as_mut(), 2);
            let output = run(
                module.processor.as_mut(),
                &mut buffer,
                &signal,
                &BLOCK_SIZES,
                |_| {},
            );
            assert_sane(module.name, "re-prepare", &output, SANE_PEAK);
        }
    });
}

#[test]
fn limiter_never_exceeds_its_ceiling_on_hot_input() {
    use fs_dsp::limiter::Limiter;
    for ceiling_db in [-12.0_f32, -6.0, -1.0, 0.0] {
        let mut limiter = Limiter::new();
        limiter.params().ceiling_db.set(ceiling_db);
        let mut buffer = prepare(&mut limiter, 1);
        let ceiling = 10.0_f32.powf(ceiling_db / 20.0);
        for (name, signal) in [
            ("noise x8", white_noise(8.0, SECOND, 8)),
            ("dc x4", vec![4.0; SECOND]),
            ("sine x20", sine(300.0, 20.0, SECOND)),
        ] {
            limiter.reset();
            let output = run(&mut limiter, &mut buffer, &signal, &BLOCK_SIZES, |_| {});
            let peak = output
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
            assert!(
                peak <= ceiling * 1.0001,
                "ceiling {ceiling_db} dB, {name}: peak {peak} > {ceiling}"
            );
        }
    }
}

// -- Full chain ------------------------------------------------------------------------

/// The voice chain in its production order, with every module inserted by id.
fn full_chain(channels: usize) -> (ProcessorChain, fs_dsp::chain::ChainController, Vec<Module>) {
    let (chain, mut controller) = ProcessorChain::new(common::spec(channels));
    let mut knobs = Vec::new();
    for (index, mut module) in all_modules().into_iter().enumerate() {
        // The `all_modules` order is gate, denoiser, eq, deesser, compressor, saturator,
        // limiter, gain; the limiter has to come last to guarantee the ceiling.
        let processor = std::mem::replace(&mut module.processor, Box::new(NoOp));
        let slot = if module.name == "gain" {
            index - 1
        } else {
            index
        };
        controller
            .insert(ProcessorId(index as u32), slot, processor)
            .expect("insert");
        knobs.push(module);
    }
    (chain, controller, knobs)
}

struct NoOp;

impl Processor for NoOp {
    fn prepare(&mut self, _spec: &fs_dsp::processor::ProcessSpec) {}
    fn process(&mut self, _buffer: &mut AudioBuffer) {}
    fn reset(&mut self) {}
}

fn run_chain(
    chain: &mut ProcessorChain,
    channels: usize,
    signal: &[f32],
    between: impl FnMut(usize),
) -> Vec<f32> {
    let mut buffer = AudioBuffer::new(channels, MAX_FRAMES);
    run(chain, &mut buffer, signal, &BLOCK_SIZES, between)
}

#[test]
fn full_chain_is_finite_and_limited_for_every_stimulus_and_parameter_state() {
    for channels in [1, 2] {
        for stimulus in stimuli() {
            let (mut chain, _controller, knobs) = full_chain(channels);
            chain.prepare(&common::spec(channels));
            let mut rng = Rng::new(99);
            let mut state = 0;
            let output = run_chain(&mut chain, channels, &stimulus.samples, |block| {
                // Defaults for a while, then random sweeps, then extreme corners.
                if block % 40 == 0 {
                    state = (state + 1) % 3;
                }
                for module in knobs.iter().filter(|module| module.name != "limiter") {
                    match state {
                        1 => module.knobs.randomize(&mut rng),
                        2 => module.knobs.randomize_extremes(&mut rng),
                        _ => {}
                    }
                }
            });
            // The EQ may boost a long way before the limiter at the end of the chain.
            for (index, sample) in output.iter().enumerate() {
                assert!(
                    sample.is_finite() && sample.abs() <= 1.0001,
                    "chain, {channels} ch, {}: sample {index} is {sample}",
                    stimulus.name
                );
            }
        }
    }
}

#[test]
fn chain_survives_bypass_toggling_and_reordering_under_load() {
    let (mut chain, mut controller, _knobs) = full_chain(1);
    chain.prepare(&common::spec(1));
    let signal = white_noise(0.9, 2 * SECOND, 21);
    let mut rng = Rng::new(5);
    let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
    let output = run(&mut chain, &mut buffer, &signal, &BLOCK_SIZES, |_| {
        let id = ProcessorId(rng.below(8) as u32);
        match rng.below(3) {
            0 => {
                let _ = controller.set_bypassed(id, rng.below(2) == 0);
            }
            1 => {
                let _ = controller.move_to(id, rng.below(7));
            }
            _ => {}
        }
    });
    // The limiter may no longer be last after a move, so only finiteness is guaranteed.
    assert_sane("chain", "toggling", &output, EQ_EXTREME_PEAK);
}
