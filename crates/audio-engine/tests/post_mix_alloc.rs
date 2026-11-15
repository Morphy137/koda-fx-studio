//! Proves the mix path (post-chain mix, stereo drift compensation, device encoding) neither
//! allocates nor frees, using a counting global allocator that counts only on opted-in threads.

use fs_audio_engine::{
    DriftCompensator, DriftSettings, DuckSettings, PostChainSource, PostMixSettings, PostMixer,
    SampleFormat, write_stereo_as_frames,
};
use rtrb::RingBuffer;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static DEALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

fn counting() -> bool {
    COUNTING.try_with(Cell::get).unwrap_or(false)
}

// SAFETY: every method forwards to `System` with the arguments it received, so all of
// `GlobalAlloc`'s contracts are upheld by the system allocator; the counters are atomics and the
// thread-local flag does not allocate.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if counting() {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: `layout` comes straight from the caller.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if counting() {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: `layout` comes straight from the caller.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if counting() {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: the arguments come straight from the caller.
        unsafe { System.realloc(pointer, layout, new_size) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        if counting() {
            DEALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: the arguments come straight from the caller.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn count_heap(work: impl FnOnce()) -> (usize, usize) {
    let allocations = ALLOCATIONS.load(Ordering::Relaxed);
    let frees = DEALLOCATIONS.load(Ordering::Relaxed);
    COUNTING.with(|flag| flag.set(true));
    work();
    COUNTING.with(|flag| flag.set(false));
    (
        ALLOCATIONS.load(Ordering::Relaxed) - allocations,
        DEALLOCATIONS.load(Ordering::Relaxed) - frees,
    )
}

/// A source that alternates between sounding and silent blocks.
struct Pulsing {
    blocks: usize,
}

impl PostChainSource for Pulsing {
    fn render(&mut self, out: &mut [[f32; 2]]) -> bool {
        self.blocks += 1;
        if self.blocks.is_multiple_of(3) {
            out.fill([0.0; 2]);
            return false;
        }
        for (index, frame) in out.iter_mut().enumerate() {
            let value = (index as f32 * 0.05).sin() * 0.9;
            *frame = [value, -value];
        }
        true
    }
}

#[test]
fn mixing_drift_compensation_and_encoding_do_not_touch_the_heap() {
    const BLOCK: usize = 480;
    let (mut producer, consumer) = RingBuffer::<[f32; 2]>::new(8_192);
    let mut compensator = DriftCompensator::new(consumer, DriftSettings::new(48_000, 576, 700));
    let mut mixer = PostMixer::new(BLOCK);
    let mut source = Pulsing { blocks: 0 };
    let voice: Vec<f32> = (0..BLOCK).map(|n| (n as f32 * 0.02).sin() * 0.8).collect();
    let mut cable = vec![[0.0f32; 2]; BLOCK];
    let mut monitor = vec![[0.0f32; 2]; BLOCK];
    let mut pulled = vec![[0.0f32; 2]; 96];
    let mut bytes = vec![0u8; 96 * 6];
    let settings = PostMixSettings {
        duck: DuckSettings {
            enabled: true,
            ..DuckSettings::default()
        },
        ..PostMixSettings::default()
    };

    let mut audible = false;
    let counts = count_heap(|| {
        for _ in 0..24 {
            mixer.process(
                &voice,
                Some(&mut source),
                &settings,
                &mut cable,
                Some(&mut monitor),
            );
            let _ = producer.push_partial_slice(&cable);
            let _ = producer.push_partial_slice(&monitor);
            for _ in 0..5 {
                audible |= compensator.pull(&mut pulled).audible;
                write_stereo_as_frames(SampleFormat::Pcm24Packed, 2, &pulled, &mut bytes);
                write_stereo_as_frames(SampleFormat::Float32, 2, &pulled, &mut bytes);
            }
        }
        compensator.flush();
    });
    assert_eq!(counts, (0, 0), "(allocations, frees) on the audio thread");
    assert!(audible, "the drift path never played");
    assert!(mixer.duck_gain() <= 1.0);
}
