//! Proves that the high-quality engine and the engine selector are allocation-free on the audio
//! thread, using a counting global allocator (same approach as `fs-dsp`'s `realtime_alloc`).
//!
//! The counter only counts on threads that opted in, so the worker thread (which allocates
//! freely inside the model) and tests running in parallel do not disturb the measurement.

mod common;

use common::{BLOCK, spec, wait_until_ready};
use fs_denoise_hq::{DenoiseEngine, DenoiseSelector, HqDenoiser};
use fs_dsp::denoise::Denoiser;
use fs_dsp::processor::{AudioBuffer, Processor};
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

const ROUNDS: usize = 120;

/// Drives `processor` at about real time, counting only the `process` calls.
fn drive_counting(
    processor: &mut dyn Processor,
    channels: usize,
    block_sizes: &[usize],
) -> HeapActivity {
    let mut buffer = AudioBuffer::new(channels, BLOCK);
    let mut total = HeapActivity::NONE;
    for round in 0..ROUNDS {
        for (index, block_size) in block_sizes.iter().enumerate() {
            buffer.set_frames(*block_size);
            for channel in 0..channels {
                for (position, sample) in buffer.channel_mut(channel).iter_mut().enumerate() {
                    let phase = (position + (round + index) * 31) as f32 * 0.07;
                    *sample = 0.2 * phase.sin() + 0.05 * (phase * 13.7).cos();
                }
            }
            let activity = count_allocations(|| processor.process(&mut buffer));
            total.allocations += activity.allocations;
            total.deallocations += activity.deallocations;
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
    }
    total
}

#[test]
fn the_high_quality_engine_does_not_allocate_on_the_audio_thread() {
    for channels in [1, 2] {
        let mut engine = HqDenoiser::new(Denoiser::new().params());
        engine.prepare(&spec(channels));
        engine.handle().request();
        wait_until_ready(&engine.handle());
        let activity = drive_counting(&mut engine, channels, &[480, 480, 100, 480, 333, 480]);
        assert_eq!(activity, HeapActivity::NONE, "{channels} channel(s)");
    }
}

#[test]
fn switching_engines_does_not_allocate_on_the_audio_thread() {
    for channels in [1, 2] {
        let mut selector = DenoiseSelector::new();
        selector.prepare(&spec(channels));
        let control = selector.control();
        control.request(DenoiseEngine::HighQuality);
        wait_until_ready_status(&control);
        let mut activity = drive_counting(&mut selector, channels, &[480, 480, 480]);
        control.request(DenoiseEngine::Standard);
        let back = drive_counting(&mut selector, channels, &[480, 480, 480]);
        activity.allocations += back.allocations;
        activity.deallocations += back.deallocations;
        assert_eq!(activity, HeapActivity::NONE, "{channels} channel(s)");
    }
}

fn wait_until_ready_status(control: &fs_denoise_hq::EngineControl) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while control.hq_status() != fs_denoise_hq::HqStatus::Ready {
        assert!(std::time::Instant::now() < deadline, "model did not load");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
