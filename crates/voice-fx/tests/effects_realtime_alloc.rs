//! Proves that all creative voice effects in `fs_voice_fx::effects` are
//! allocation-free on the real-time audio path, using a counting global allocator.
//!
//! The counter only counts on threads that opted in through [`count_allocations`],
//! so tests running in parallel do not disturb each other.

use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::effects::{
    BATHROOM, Bitcrusher, CATHEDRAL, CAVE, Delay, ROOM, Radio, Reverb, RingModulator,
};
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
const ROUNDS: usize = 25;

fn spec(channels: usize) -> ProcessSpec {
    ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: MAX_FRAMES,
        channels,
    }
}

fn fill_with_signal(buffer: &mut AudioBuffer, seed: usize) {
    for channel in 0..buffer.channel_count() {
        for (index, sample) in buffer.channel_mut(channel).iter_mut().enumerate() {
            let phase = (index + seed * 31) as f32 * 0.07 * (channel + 1) as f32;
            *sample = 0.2 * phase.sin() + 0.05 * (phase * 13.7).cos();
        }
    }
}

fn drive(processor: &mut dyn Processor, buffer: &mut AudioBuffer) {
    for (index, block_size) in BLOCK_SIZES.iter().enumerate() {
        buffer.set_frames(*block_size);
        fill_with_signal(buffer, index);
        processor.process(buffer);
    }
}

#[test]
fn ring_modulator_does_not_allocate() {
    for channels in [1, 2] {
        let mut ring_mod = RingModulator::new();
        let params = ring_mod.params();
        ring_mod.prepare(&spec(channels));
        let mut buffer = AudioBuffer::new(channels, MAX_FRAMES);
        let activity = count_allocations(|| {
            for round in 0..ROUNDS {
                params.carrier_hz.set(30.0 + (round * 25) as f32);
                params.mix.set((round % 5) as f32 / 4.0);
                drive(&mut ring_mod, &mut buffer);
            }
            ring_mod.reset();
        });
        assert_eq!(activity, HeapActivity::NONE, "{channels} channel(s)");
    }
}

#[test]
fn bitcrusher_does_not_allocate() {
    for channels in [1, 2] {
        let mut crusher = Bitcrusher::new();
        let params = crusher.params();
        crusher.prepare(&spec(channels));
        let mut buffer = AudioBuffer::new(channels, MAX_FRAMES);
        let activity = count_allocations(|| {
            for round in 0..ROUNDS {
                params.bit_depth.set(2.0 + (round % 16) as f32);
                params.sample_rate_hz.set(1_000.0 + (round * 1_500) as f32);
                params.mix.set((round % 5) as f32 / 4.0);
                drive(&mut crusher, &mut buffer);
            }
            crusher.reset();
        });
        assert_eq!(activity, HeapActivity::NONE, "{channels} channel(s)");
    }
}

#[test]
fn radio_does_not_allocate() {
    for channels in [1, 2] {
        let mut radio = Radio::new();
        let params = radio.params();
        radio.prepare(&spec(channels));
        let mut buffer = AudioBuffer::new(channels, MAX_FRAMES);
        let activity = count_allocations(|| {
            for round in 0..ROUNDS {
                params.low_cut_hz.set(200.0 + (round % 5) as f32 * 100.0);
                params.high_cut_hz.set(2_000.0 + (round % 5) as f32 * 500.0);
                params.drive_db.set((round % 24) as f32);
                params.noise_level.set((round % 4) as f32 * 0.25);
                params.mix.set((round % 5) as f32 / 4.0);
                if round % 4 == 0 {
                    params.trigger_ptt_start();
                } else if round % 4 == 2 {
                    params.trigger_ptt_end();
                }
                drive(&mut radio, &mut buffer);
            }
            radio.reset();
        });
        assert_eq!(activity, HeapActivity::NONE, "{channels} channel(s)");
    }
}

#[test]
fn delay_does_not_allocate() {
    for channels in [1, 2] {
        let mut delay = Delay::new();
        let params = delay.params();
        delay.prepare(&spec(channels));
        let mut buffer = AudioBuffer::new(channels, MAX_FRAMES);
        let activity = count_allocations(|| {
            for round in 0..ROUNDS {
                params.time_ms.set(25.0 + (round * 40) as f32);
                params.feedback.set((round % 9) as f32 * 0.1);
                params
                    .damping_hz
                    .set(1_000.0 + (round % 6) as f32 * 2_000.0);
                params.ping_pong.set(round % 2 == 0);
                params.mix.set((round % 5) as f32 / 4.0);
                drive(&mut delay, &mut buffer);
            }
            delay.reset();
        });
        assert_eq!(activity, HeapActivity::NONE, "{channels} channel(s)");
    }
}

#[test]
fn reverb_does_not_allocate() {
    let presets = [ROOM, BATHROOM, CATHEDRAL, CAVE];
    for channels in [1, 2] {
        let mut reverb = Reverb::new();
        let params = reverb.params();
        reverb.prepare(&spec(channels));
        let mut buffer = AudioBuffer::new(channels, MAX_FRAMES);
        let activity = count_allocations(|| {
            for round in 0..ROUNDS {
                params.apply(presets[round % presets.len()]);
                if round % 3 == 0 {
                    params.mix.set(0.0);
                }
                drive(&mut reverb, &mut buffer);
            }
            reverb.reset();
        });
        assert_eq!(activity, HeapActivity::NONE, "{channels} channel(s)");
    }
}

#[test]
#[ignore = "timing; run with `cargo test --release -p fs-voice-fx --test effects_realtime_alloc -- --ignored --nocapture`"]
fn print_effects_processing_cost_per_480_frame_block() {
    const BLOCKS: usize = 4_000;
    const FRAME_BLOCK: usize = 480;
    let block_budget_us = FRAME_BLOCK as f64 / f64::from(SAMPLE_RATE_HZ) * 1.0e6;

    let mut processors: Vec<(&str, Box<dyn Processor>)> = vec![
        ("ring_mod (mono)", Box::new(RingModulator::new())),
        ("bitcrusher (mono)", Box::new(Bitcrusher::new())),
        ("radio (mono)", Box::new(Radio::new())),
        ("delay (mono)", Box::new(Delay::new())),
        ("reverb (mono)", Box::new(Reverb::new())),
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
            "{name}: mean {mean_us:.2} us, slowest {slowest:.2} us per {FRAME_BLOCK}-frame block \
             (budget {block_budget_us:.0} us, mean load {:.3} %)",
            100.0 * mean_us / block_budget_us
        );
    }
}
