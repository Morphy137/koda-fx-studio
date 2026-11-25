//! Proves that the echo canceller is allocation-free on the audio path, including the hand-over
//! of a new AEC3 instance after a strength change, using a counting global allocator.
//!
//! The counter only counts on threads that opted in through [`count_allocations`], so tests
//! running in parallel do not disturb each other.

use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_echo_cancel::{EchoCanceller, Strength};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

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
/// Long enough (at least 6 s of audio) to pass every one-off event of AEC3's start-up.
const ROUNDS: usize = 600;

/// Deterministic, non-silent test signal.
fn fill(samples: &mut [f32], seed: usize) {
    for (index, sample) in samples.iter_mut().enumerate() {
        let phase = (index + seed * 31) as f32 * 0.07;
        *sample = 0.2 * phase.sin() + 0.05 * (phase * 13.7).cos();
    }
}

fn run_case(max_block_frames: usize, block_sizes: &[usize], channels: usize) {
    let mut canceller = EchoCanceller::new();
    let mut producer = canceller.take_reference_producer().expect("producer");
    producer.set_stream_open(true);
    canceller.prepare(&ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames,
        channels,
    });
    let params = canceller.params();
    let mut buffer = AudioBuffer::new(channels, max_block_frames);
    let mut reference = vec![0.0_f32; max_block_frames];
    let mut total = HeapActivity::NONE;
    for round in 0..ROUNDS {
        if round == ROUNDS / 2 {
            // Built here, on the "control" thread; the audio thread only swaps it in.
            params.set_strength(Strength::High);
        }
        for (index, frames) in block_sizes.iter().enumerate() {
            fill(&mut reference[..*frames], round + index + 7);
            producer.push_interleaved(&reference[..*frames], 1);
            buffer.set_frames(*frames);
            for channel in 0..channels {
                fill(buffer.channel_mut(channel), round + index);
            }
            let activity = count_allocations(|| canceller.process(&mut buffer));
            total.allocations += activity.allocations;
            total.deallocations += activity.deallocations;
        }
    }
    assert_eq!(params.strength(), Strength::High);
    assert_eq!(
        total,
        HeapActivity::NONE,
        "max block {max_block_frames}, {channels} channel(s)"
    );
}

#[test]
fn frame_aligned_processing_does_not_allocate() {
    run_case(480, &[480], 1);
    run_case(960, &[960, 480], 1);
    run_case(480, &[480], 2);
}

#[test]
fn fifo_processing_does_not_allocate() {
    run_case(512, &[1, 7, 64, 333, 480, 512], 1);
}

#[test]
fn an_unexpected_block_size_does_not_allocate() {
    run_case(480, &[480, 100, 480], 1);
}
