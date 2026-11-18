//! Proves that the convolution reverb is allocation-free on the audio path, including while a
//! new impulse response is handed over and crossfaded in, using a counting global allocator.
//!
//! The counter only counts on threads that opted in through [`count_allocations`].

use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::effects::{IrKernel, IrReverb};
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
const MAX_FRAMES: usize = 512;
const BLOCK_SIZES: [usize; 7] = [1, 7, 64, 333, 480, 512, 480];

fn decaying_ir(seconds: f32, seed: u32) -> Vec<f32> {
    let mut state = seed;
    (0..(seconds * SAMPLE_RATE_HZ) as usize)
        .map(|i| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (state >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
            noise * (-6.0 * i as f32 / (seconds * SAMPLE_RATE_HZ)).exp()
        })
        .collect()
}

fn drive(reverb: &mut IrReverb, buffer: &mut AudioBuffer, seed: usize) {
    for (index, block) in BLOCK_SIZES.iter().enumerate() {
        buffer.set_frames(*block);
        for channel in 0..buffer.channel_count() {
            for (i, sample) in buffer.channel_mut(channel).iter_mut().enumerate() {
                *sample =
                    0.3 * ((i + (index + seed) * 31) as f32 * 0.07 * (channel + 1) as f32).sin();
            }
        }
        reverb.process(buffer);
    }
}

#[test]
fn ir_reverb_does_not_allocate_even_while_swapping_responses() {
    for channels in [1, 2] {
        let (mut reverb, mut control) = IrReverb::with_control();
        let params = control.params();
        reverb.prepare(&ProcessSpec {
            sample_rate: SAMPLE_RATE_HZ,
            max_block_frames: MAX_FRAMES,
            channels,
        });
        let mut buffer = AudioBuffer::new(channels, MAX_FRAMES);
        let kernels: Vec<IrKernel> = (0..4)
            .map(|i| {
                IrKernel::build(&decaying_ir(0.5 + i as f32 * 1.5, 11 + i), SAMPLE_RATE_HZ).unwrap()
            })
            .collect();
        let mut kernels = kernels.into_iter();

        let mut activity = HeapActivity::NONE;
        for round in 0..24 {
            // Control-thread work (building, queueing, freeing) happens outside the counted section.
            if round % 6 == 1 {
                if let Some(kernel) = kernels.next() {
                    control.load(Box::new(kernel)).unwrap();
                }
            } else if round == 20 {
                control.clear().unwrap();
            }
            params.mix.set((round % 5) as f32 / 4.0);
            params.pre_delay_ms.set((round * 7 % 60) as f32);
            let counted = count_allocations(|| {
                for _ in 0..8 {
                    drive(&mut reverb, &mut buffer, round);
                }
                if round == 12 {
                    reverb.reset();
                }
            });
            activity.allocations += counted.allocations;
            activity.deallocations += counted.deallocations;
        }
        assert_eq!(activity, HeapActivity::NONE, "{channels} channel(s)");
    }
}
