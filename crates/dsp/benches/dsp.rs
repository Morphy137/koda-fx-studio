//! CPU cost of every module and of the voice chain, at 48 kHz, mono, with the block sizes the
//! engine uses (480 frames = 10 ms) and a larger one (1024 frames = 21.3 ms).
//!
//! Run with `cargo bench -p fs-dsp`. The real-time budget of a block is
//! `frames / 48000` seconds; divide Criterion's time by it to get the CPU load.
//!
//! The factory presets live in `fs-core-service`, which depends on this crate, so the chain
//! benchmarks rebuild the DSP part of two of them (Natural: the lightest, Radio: the heaviest,
//! with every module enabled) from their documented values.

use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use fs_dsp::chain::{ProcessorChain, ProcessorId};
use fs_dsp::compressor::Compressor;
use fs_dsp::deesser::DeEsser;
use fs_dsp::denoise::{self, Denoiser};
use fs_dsp::eq::ParametricEq;
use fs_dsp::gain::GainProcessor;
use fs_dsp::gate::NoiseGate;
use fs_dsp::limiter::Limiter;
use fs_dsp::processor::{AudioBuffer, Processor};
use fs_dsp::saturation::{Character, Saturator};
use std::hint::black_box;

#[path = "../tests/common/mod.rs"]
mod common;

use common::{all_modules, spec, voice_like};

const BLOCK_FRAMES: [usize; 2] = [480, 1024];
const CHANNELS: usize = 1;
/// Blocks run before measuring, so smoothers, envelopes and the denoiser are in steady state.
const WARM_UP_BLOCKS: usize = 200;

/// Benchmarks `processor` on blocks of `frames` frames of a voice-like signal.
fn bench_processor(
    criterion: &mut Criterion,
    group_name: &str,
    id: &str,
    mut processor: Box<dyn Processor>,
    frames: usize,
) {
    denoise::warm_up_current_thread();
    processor.prepare(&spec(CHANNELS));
    let signal = voice_like(frames * 8);
    let mut buffer = AudioBuffer::new(CHANNELS, common::MAX_FRAMES);
    buffer.set_frames(frames);
    let mut position = 0;
    let mut run_block = |processor: &mut Box<dyn Processor>, buffer: &mut AudioBuffer| {
        let start = position % (signal.len() - frames);
        buffer
            .channel_mut(0)
            .copy_from_slice(&signal[start..start + frames]);
        position += frames;
        processor.process(buffer);
    };
    for _ in 0..WARM_UP_BLOCKS {
        run_block(&mut processor, &mut buffer);
    }
    let mut group = criterion.benchmark_group(group_name);
    group.throughput(Throughput::Elements(frames as u64));
    group.bench_function(format!("{id}/{frames}"), |bencher| {
        bencher.iter_batched_ref(
            || (),
            |()| {
                run_block(&mut processor, &mut buffer);
                black_box(buffer.channel(0)[0]);
            },
            BatchSize::SmallInput,
        );
    });
    group.finish();
}

fn modules(criterion: &mut Criterion) {
    for frames in BLOCK_FRAMES {
        let names: Vec<&'static str> = all_modules().iter().map(|module| module.name).collect();
        for (index, name) in names.into_iter().enumerate() {
            let module = all_modules().swap_remove(index);
            bench_processor(criterion, "module", name, module.processor, frames);
        }
        bench_processor(
            criterion,
            "module",
            "eq_active",
            Box::new(active_eq()),
            frames,
        );
    }
}

/// An equaliser with every band doing work (the defaults are 0 dB bells, which cost nothing).
fn active_eq() -> ParametricEq {
    let eq = ParametricEq::new();
    for (band, gain_db) in [
        (1, 4.0),
        (2, -3.0),
        (3, 1.5),
        (4, -2.0),
        (5, 5.0),
        (6, -2.0),
        (7, 4.0),
    ] {
        eq.band_params(band)
            .expect("band exists")
            .gain_db
            .set(gain_db);
    }
    eq
}

/// The DSP modules in chain order, tuned like the given factory preset.
fn factory_chain(preset: &str) -> ProcessorChain {
    let (chain, mut controller) = ProcessorChain::new(spec(CHANNELS));
    let all_modules = preset == "radio";
    let mut processors: Vec<Box<dyn Processor>> = Vec::new();

    processors.push(Box::new(Denoiser::new()));
    if all_modules {
        processors.push(Box::new(NoiseGate::new()));
    }
    processors.push(Box::new(active_eq()));

    let compressor = Compressor::new();
    let params = compressor.params();
    let (threshold, ratio, knee, attack, release, makeup) = if all_modules {
        (-38.0, 6.0, 4.0, 3.0, 80.0, 10.0)
    } else {
        (-30.0, 2.0, 8.0, 15.0, 150.0, 2.0)
    };
    params.threshold_db.set(threshold);
    params.ratio.set(ratio);
    params.knee_db.set(knee);
    params.attack_ms.set(attack);
    params.release_ms.set(release);
    params.makeup_db.set(makeup);
    processors.push(Box::new(compressor));

    if all_modules {
        let deesser = DeEsser::new();
        let params = deesser.params();
        params.frequency_hz.set(6_000.0);
        params.threshold_db.set(-42.0);
        params.ratio.set(4.0);
        params.range_db.set(10.0);
        processors.push(Box::new(deesser));

        let saturator = Saturator::new();
        let params = saturator.params();
        params.drive_db.set(8.0);
        params.mix.set(0.5);
        params.character.set(Character::Asymmetric);
        processors.push(Box::new(saturator));
    }

    processors.push(Box::new(Limiter::new()));
    processors.push(Box::new(GainProcessor::new(0.0)));

    for (index, processor) in processors.into_iter().enumerate() {
        controller
            .insert(ProcessorId(index as u32), index, processor)
            .expect("insert");
    }
    chain
}

fn chains(criterion: &mut Criterion) {
    for frames in BLOCK_FRAMES {
        for preset in ["natural", "radio"] {
            bench_processor(
                criterion,
                "chain",
                preset,
                Box::new(factory_chain(preset)),
                frames,
            );
        }
    }
}

criterion_group!(benches, modules, chains);
criterion_main!(benches);
