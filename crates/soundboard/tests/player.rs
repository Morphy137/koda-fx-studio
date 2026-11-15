#[path = "../src/player.rs"]
mod player;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

struct CountingAllocator;
thread_local! { static COUNTS: Cell<Option<(usize, usize)>> = const { Cell::new(None) }; }
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        COUNTS.try_with(|c| { if let Some((a, d)) = c.get() { c.set(Some((a + 1, d))); } }).ok();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        COUNTS.try_with(|c| { if let Some((a, d)) = c.get() { c.set(Some((a, d + 1))); } }).ok();
        unsafe { System.dealloc(ptr, layout) }
    }
}
fn samples(frames: usize) -> Arc<[f32]> { vec![1.0; frames * 2].into() }
fn mix(p: &mut player::Player, frames: usize) -> Vec<f32> { let mut out = vec![0.0; frames * 2]; p.mix(&mut out); out }

#[test]
fn one_shot_retrigger_restarts_same_id() {
    let (mut c, mut p) = player::player(0);
    c.play(1, Arc::from([1., 1., 2., 2., 3., 3.]), 1.).unwrap();
    assert_eq!(mix(&mut p, 1), [1., 1.]);
    c.play(1, Arc::from([4., 4., 5., 5.]), 0.5).unwrap();
    assert_eq!(mix(&mut p, 2), [2., 2., 2.5, 2.5]);
}

#[test]
fn stop_fades_and_natural_end_fades() {
    let (mut c, mut p) = player::player(2);
    c.play(1, samples(4), 1.).unwrap();
    assert_eq!(mix(&mut p, 4), [0.5,0.5,1.,1.,1.,1.,0.5,0.5]);
    c.play_loop(2, samples(8), 1.).unwrap();
    assert_eq!(mix(&mut p, 2), [0.5,0.5,1.,1.]);
    c.stop(2).unwrap();
    assert_eq!(mix(&mut p, 3), [1.,1.,0.5,0.5,0.,0.]);
}

#[test]
fn toggle_and_stop_all() {
    let (mut c, mut p) = player::player(0);
    c.toggle(3, samples(4), 0.25).unwrap();
    assert_eq!(mix(&mut p, 1), [0.25,0.25]);
    c.toggle(3, samples(4), 0.25).unwrap();
    assert_eq!(mix(&mut p, 1), [0.,0.]);
    c.play_loop(4, samples(4), 1.).unwrap();
    c.play_loop(5, samples(4), 1.).unwrap();
    assert_eq!(mix(&mut p, 1), [2.,2.]);
    c.stop_all().unwrap();
    assert_eq!(mix(&mut p, 1), [0.,0.]);
}

#[test]
fn processing_never_allocates_or_frees_even_when_retirement_is_full() {
    let (mut c, mut p) = player::player(0);
    let mut output = [0.; 2];
    // Fill the retirement queue without collecting it.
    for id in 0..80 {
        c.play(id, samples(1), 1.).unwrap();
        COUNTS.with(|v| v.set(Some((0, 0))));
        p.mix(&mut output);
        let counts = COUNTS.with(|v| v.replace(None)).unwrap();
        assert_eq!(counts, (0, 0), "iteration {id}");
    }
    c.collect();
    for _ in 0..8 { p.mix(&mut output); c.collect(); }
    let a = samples(100);
    c.play_loop(999, a.clone(), 1.).unwrap();
    p.mix(&mut output);
    c.play(999, samples(3), 1.).unwrap();
    drop(a);
    COUNTS.with(|v| v.set(Some((0, 0))));
    p.mix(&mut output);
    let counts = COUNTS.with(|v| v.replace(None)).unwrap();
    assert_eq!(counts, (0, 0));
}
