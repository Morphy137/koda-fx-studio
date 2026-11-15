//! Proves that the allocation-heavy processors really are allocation-free on the
//! audio path, using a counting global allocator.
//!
//! The counter only counts on threads that opted in through [`count_allocations`],
//! so tests running in parallel do not disturb each other.

use fs_dsp::chain::{MAX_CHAIN_SLOTS, ProcessorChain, ProcessorId};
use fs_dsp::denoise::{self, Denoiser, RESET_SPARE_STATES};
use fs_dsp::gain::GainProcessor;
use fs_dsp::limiter::Limiter;
use fs_dsp::oversampling::Oversampler2x;
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_dsp::saturation::{Character, Saturator};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

thread_local! {
    /// Constant-initialised and without a destructor, so reading it from inside
    /// the allocator never allocates.
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static DEALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

fn counting_on_this_thread() -> bool {
    COUNTING.try_with(Cell::get).unwrap_or(false)
}

// SAFETY: every method forwards to `System` with the arguments it received, so
// all of `GlobalAlloc`'s contracts are upheld by the system allocator; the
// counters are plain atomics and the thread-local flag does not allocate.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if counting_on_this_thread() {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: `layout` comes straight from the caller of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if counting_on_this_thread() {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: `layout` comes straight from the caller of `alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if counting_on_this_thread() {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: the arguments come straight from the caller of `realloc`.
        unsafe { System.realloc(pointer, layout, new_size) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        if counting_on_this_thread() {
            DEALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: the arguments come straight from the caller of `dealloc`.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Heap activity observed while a closure ran on the current thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HeapActivity {
    allocations: usize,
    deallocations: usize,
}

impl HeapActivity {
    const NONE: Self = Self {
        allocations: 0,
        deallocations: 0,
    };
}

/// Runs `work` and reports the allocations and frees it caused on this thread.
fn count_allocations(work: impl FnOnce()) -> HeapActivity {
    let allocations_before = ALLOCATIONS.load(Ordering::Relaxed);
    let deallocations_before = DEALLOCATIONS.load(Ordering::Relaxed);
    COUNTING.with(|flag| flag.set(true));
    work();
    COUNTING.with(|flag| flag.set(false));
    HeapActivity {
        allocations: ALLOCATIONS.load(Ordering::Relaxed) - allocations_before,
        deallocations: DEALLOCATIONS.load(Ordering::Relaxed) - deallocations_before,
    }
}

const SAMPLE_RATE_HZ: f32 = 48_000.0;
const MAX_FRAMES: usize = 512;
const BLOCK_SIZES: [usize; 7] = [1, 7, 64, 333, 480, 512, 480];
const ROUNDS: usize = 40;

fn spec(channels: usize) -> ProcessSpec {
    ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: MAX_FRAMES,
        channels,
    }
}

/// Fills `buffer` with a deterministic, non-silent test signal.
fn fill_with_signal(buffer: &mut AudioBuffer, seed: usize) {
    for channel in 0..buffer.channel_count() {
        for (index, sample) in buffer.channel_mut(channel).iter_mut().enumerate() {
            let phase = (index + seed * 31) as f32 * 0.07 * (channel + 1) as f32;
            *sample = 0.2 * phase.sin() + 0.05 * (phase * 13.7).cos();
        }
    }
}

/// Processes many blocks of varying length.
fn drive(processor: &mut dyn Processor, buffer: &mut AudioBuffer) {
    for round in 0..ROUNDS {
        for (index, block_size) in BLOCK_SIZES.iter().enumerate() {
            buffer.set_frames(*block_size);
            fill_with_signal(buffer, round + index);
            processor.process(buffer);
        }
    }
}

#[test]
fn denoiser_does_not_allocate_after_warm_up() {
    for channels in [1, 2] {
        let mut denoiser = Denoiser::new();
        denoiser.prepare(&spec(channels));
        let mut buffer = AudioBuffer::new(channels, MAX_FRAMES);
        let activity = count_allocations(|| drive(&mut denoiser, &mut buffer));
        assert_eq!(activity, HeapActivity::NONE, "{channels} channel(s)");
    }
}

const ALIGNED_MAX_FRAMES: usize = 960;
const ALIGNED_BLOCK_SIZES: [usize; 5] = [480, 960, 480, 480, 960];
/// Whole frames mixed with block sizes that break the frame-aligned assumption.
const MIXED_BLOCK_SIZES: [usize; 6] = [480, 100, 960, 1, 480, 479];

fn aligned_spec(channels: usize) -> ProcessSpec {
    ProcessSpec {
        max_block_frames: ALIGNED_MAX_FRAMES,
        ..spec(channels)
    }
}

fn drive_with(processor: &mut dyn Processor, buffer: &mut AudioBuffer, block_sizes: &[usize]) {
    for round in 0..ROUNDS {
        for (index, block_size) in block_sizes.iter().enumerate() {
            buffer.set_frames(*block_size);
            fill_with_signal(buffer, round + index);
            processor.process(buffer);
        }
    }
}

#[test]
fn frame_aligned_denoiser_does_not_allocate_after_warm_up() {
    for channels in [1, 2] {
        let mut denoiser = Denoiser::new();
        denoiser.prepare(&aligned_spec(channels));
        assert!(denoiser.is_frame_aligned());
        assert_eq!(denoiser.latency_frames(), denoise::ALIGNED_LATENCY_FRAMES);
        let mut buffer = AudioBuffer::new(channels, ALIGNED_MAX_FRAMES);
        let activity = count_allocations(|| {
            drive_with(&mut denoiser, &mut buffer, &ALIGNED_BLOCK_SIZES);
            denoiser.reset();
            drive_with(&mut denoiser, &mut buffer, &ALIGNED_BLOCK_SIZES);
        });
        assert_eq!(activity, HeapActivity::NONE, "{channels} channel(s)");
        assert_eq!(denoiser.unaligned_block_count(), 0);
    }
}

#[test]
fn frame_aligned_denoiser_does_not_allocate_on_unexpected_block_sizes() {
    let mut denoiser = Denoiser::new();
    denoiser.prepare(&aligned_spec(1));
    let mut buffer = AudioBuffer::new(1, ALIGNED_MAX_FRAMES);
    let activity = count_allocations(|| drive_with(&mut denoiser, &mut buffer, &MIXED_BLOCK_SIZES));
    assert_eq!(activity, HeapActivity::NONE);
    assert_eq!(denoiser.unaligned_block_count() as usize, 3 * ROUNDS);
}

#[test]
fn denoiser_reset_and_parameter_changes_do_not_allocate() {
    let mut denoiser = Denoiser::new();
    let params = denoiser.params();
    denoiser.prepare(&spec(1));
    let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
    let activity = count_allocations(|| {
        for round in 0..(RESET_SPARE_STATES + 3) {
            params.mix.set(if round % 2 == 0 { 0.4 } else { 1.0 });
            params.attenuation_limit_db.set(12.0 + round as f32);
            drive(&mut denoiser, &mut buffer);
            denoiser.reset();
        }
    });
    assert_eq!(
        activity.allocations, 0,
        "reset or parameter change allocated"
    );
}

#[test]
fn denoiser_is_allocation_free_on_a_fresh_thread_once_warmed_up() {
    let mut denoiser = Denoiser::new();
    denoiser.prepare(&spec(1));
    let activity = std::thread::spawn(move || {
        denoise::warm_up_current_thread();
        let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
        count_allocations(|| drive(&mut denoiser, &mut buffer))
    })
    .join()
    .expect("audio thread panicked");
    assert_eq!(activity, HeapActivity::NONE);
}

#[test]
#[ignore = "documents that nnnoiseless allocates on the first frame of a cold thread"]
fn denoiser_allocates_on_a_cold_thread_without_warm_up() {
    let mut denoiser = Denoiser::new();
    denoiser.prepare(&spec(1));
    let (first, second) = std::thread::spawn(move || {
        let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
        buffer.set_frames(480);
        let first = count_allocations(|| {
            for _ in 0..2 {
                fill_with_signal(&mut buffer, 0);
                denoiser.process(&mut buffer);
            }
        });
        let second = count_allocations(|| drive(&mut denoiser, &mut buffer));
        (first, second)
    })
    .join()
    .expect("audio thread panicked");
    eprintln!("cold thread, first frames: {first:?}; afterwards: {second:?}");
    assert_eq!(second, HeapActivity::NONE);
}

#[test]
fn saturator_does_not_allocate() {
    let mut saturator = Saturator::new();
    let params = saturator.params();
    saturator.prepare(&spec(2));
    let mut buffer = AudioBuffer::new(2, MAX_FRAMES);
    let activity = count_allocations(|| {
        for round in 0..ROUNDS {
            params.drive_db.set((round % 25) as f32);
            params.mix.set((round % 5) as f32 / 4.0);
            params.output_db.set(-((round % 7) as f32));
            params.character.set(if round % 2 == 0 {
                Character::Symmetric
            } else {
                Character::Asymmetric
            });
            drive(&mut saturator, &mut buffer);
        }
        saturator.reset();
    });
    assert_eq!(activity, HeapActivity::NONE);
}

#[test]
fn oversampler_does_not_allocate() {
    let mut oversampler = Oversampler2x::new();
    let mut block = [0.3_f32; MAX_FRAMES];
    let activity = count_allocations(|| {
        for _ in 0..ROUNDS {
            oversampler.process_block(&mut block, f32::tanh);
        }
        oversampler.reset();
    });
    assert_eq!(activity, HeapActivity::NONE);
}

#[test]
fn processor_chain_with_latency_slots_does_not_allocate_or_free_in_process() {
    for channels in [1, 2] {
        let (mut chain, mut controller) = ProcessorChain::new(spec(channels));
        let denoise_id = ProcessorId(1);
        let sat_id = ProcessorId(2);
        let limiter_id = ProcessorId(3);
        let gain_id = ProcessorId(4);

        controller
            .insert(denoise_id, 0, Box::new(Denoiser::new()))
            .unwrap();
        controller
            .insert(sat_id, 1, Box::new(Saturator::new()))
            .unwrap();
        controller
            .insert(limiter_id, 2, Box::new(Limiter::new()))
            .unwrap();
        controller
            .insert(gain_id, 3, Box::new(GainProcessor::new(-3.0)))
            .unwrap();
        // Fill remaining slots up to 20 total slots (past the 19-slot voice-FX chain).
        for slot in 5..=20 {
            assert!(slot <= MAX_CHAIN_SLOTS as u32);
            controller
                .insert(
                    ProcessorId(slot),
                    (slot - 1) as usize,
                    Box::new(GainProcessor::new(0.0)),
                )
                .unwrap();
        }

        let mut buffer = AudioBuffer::new(channels, MAX_FRAMES);
        let mut drive_chain = |chain: &mut ProcessorChain, blocks: usize| {
            for step in 0..blocks {
                let block_size = BLOCK_SIZES[step % BLOCK_SIZES.len()];
                buffer.set_frames(block_size);
                fill_with_signal(&mut buffer, step);
                let activity = count_allocations(|| chain.process(&mut buffer));
                assert_eq!(activity, HeapActivity::NONE, "{channels} ch, step {step}");
            }
        };

        // Steady active state (drains insert commands and keeps DryDelay lines fed).
        drive_chain(&mut chain, 16);
        assert!(chain.latency_frames() > 0);

        // Fade-out of all latency slots through completion and reset.
        controller.set_bypassed(denoise_id, true).unwrap();
        controller.set_bypassed(sat_id, true).unwrap();
        controller.set_bypassed(limiter_id, true).unwrap();
        controller.set_bypassed(gain_id, true).unwrap();
        drive_chain(&mut chain, 16);

        // Fade-in, mid-fade reversal, and reset_all.
        controller.set_bypassed(sat_id, false).unwrap();
        controller.set_bypassed(limiter_id, false).unwrap();
        drive_chain(&mut chain, 2);
        controller.set_bypassed(sat_id, true).unwrap();
        drive_chain(&mut chain, 10);
        controller.reset_all().unwrap();
        drive_chain(&mut chain, 4);

        // Removing a latency slot must defer dropping both processor and DryDelay to controller.
        controller.remove(sat_id).unwrap();
        drive_chain(&mut chain, 2);
        assert_eq!(controller.collect_garbage(), 1);
    }
}

#[test]
#[ignore = "timing; run with `cargo test --release -p fs-dsp --test realtime_alloc -- --ignored --nocapture`"]
fn print_processing_cost_per_480_frame_block() {
    const BLOCKS: usize = 4_000;
    const FRAME_BLOCK: usize = 480;
    let block_budget_us = FRAME_BLOCK as f64 / f64::from(SAMPLE_RATE_HZ) * 1.0e6;

    let mut processors: Vec<(&str, Box<dyn Processor>)> = vec![
        ("denoiser (mono)", Box::new(Denoiser::new())),
        ("saturator (mono)", Box::new(Saturator::new())),
    ];
    for (name, processor) in &mut processors {
        processor.prepare(&spec(1));
        let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
        buffer.set_frames(FRAME_BLOCK);
        let mut slowest = 0.0_f64;
        let started = Instant::now();
        for block in 0..BLOCKS {
            fill_with_signal(&mut buffer, block);
            let block_started = Instant::now();
            processor.process(&mut buffer);
            slowest = slowest.max(block_started.elapsed().as_secs_f64() * 1.0e6);
        }
        let mean_us = started.elapsed().as_secs_f64() * 1.0e6 / BLOCKS as f64;
        eprintln!(
            "{name}: mean {mean_us:.1} us, slowest {slowest:.1} us per {FRAME_BLOCK}-frame block \
             (budget {block_budget_us:.0} us, mean load {:.2} %)",
            100.0 * mean_us / block_budget_us
        );
    }
}
