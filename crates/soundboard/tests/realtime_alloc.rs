//! Proves the audio-thread path of the player neither allocates nor frees, using a counting
//! global allocator that counts only on threads that opted in through `count_heap`.

use fs_soundboard::{PlayMode, SoundBuffer, SoundSettings, player};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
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

/// Runs `work` and returns the (allocations, frees) it caused on this thread.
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

fn buffer(frames: usize, value: f32) -> SoundBuffer {
    vec![[value, -value]; frames].into()
}

#[test]
fn commands_playback_and_buffer_retirement_do_not_touch_the_heap() {
    let (mut controller, mut player) = player();
    let long = buffer(48_000, 0.3);
    let short = buffer(600, 0.2);
    let weak_long = Arc::downgrade(&long);
    let weak_short = Arc::downgrade(&short);
    let settings = |mode| SoundSettings {
        mode,
        ..SoundSettings::default()
    };
    controller.load(1, long, settings(PlayMode::Loop)).unwrap();
    controller
        .load(2, short, settings(PlayMode::OneShot))
        .unwrap();
    controller
        .load(3, buffer(5_000, 0.1), settings(PlayMode::Toggle))
        .unwrap();
    let mut block = [[0.0f32; 2]; 480];

    let mut audio_thread_work = |commands: &mut dyn FnMut()| {
        commands();
        count_heap(|| {
            for _ in 0..4 {
                player.render(&mut block);
            }
        })
    };

    let mut total = (0, 0);
    let mut add = |counts: (usize, usize)| {
        total.0 += counts.0;
        total.1 += counts.1;
    };

    // Load commands are consumed on the first block.
    add(audio_thread_work(&mut || {}));
    // Play, retrigger, toggle press, parameter changes.
    add(audio_thread_work(&mut || {
        controller.play(1).unwrap();
        controller.play(2).unwrap();
        controller.play(3).unwrap();
    }));
    add(audio_thread_work(&mut || {
        controller.play(2).unwrap(); // retrigger
        controller.play(3).unwrap(); // toggle off
        controller.set_volume(1, 0.5).unwrap();
        controller.set_trim(1, 100, Some(40_000)).unwrap();
        controller.set_mode(1, PlayMode::OneShot).unwrap();
    }));
    add(audio_thread_work(&mut || {
        controller.toggle(3).unwrap();
        controller.stop(2).unwrap();
        controller.play(1).unwrap(); // retrigger with the new window
    }));
    add(audio_thread_work(&mut || controller.stop_all().unwrap()));
    // Natural end of a voice, retirement by unload and by replacement.
    add(audio_thread_work(&mut || controller.play(2).unwrap()));
    add(audio_thread_work(&mut || {
        controller.play(1).unwrap();
        controller.unload(2).unwrap();
        controller
            .load(1, buffer(1_000, 0.4), settings(PlayMode::OneShot))
            .unwrap();
    }));
    add(audio_thread_work(&mut || {
        controller.unload(3).unwrap();
        controller.stop_all().unwrap();
    }));
    add(audio_thread_work(&mut || {}));

    assert_eq!(total, (0, 0), "(allocations, frees) on the audio thread");
    // Retired buffers were dropped by the controller, not the audio thread.
    controller.collect();
    assert!(weak_long.upgrade().is_none(), "retired buffer leaked");
    assert!(weak_short.upgrade().is_none(), "retired buffer leaked");
}
