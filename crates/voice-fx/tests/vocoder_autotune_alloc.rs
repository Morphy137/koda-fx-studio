//! Allocation and cost measurements for the vocoder and the auto-tune corrector.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::effects::Vocoder;
use fs_voice_fx::pitch::AutoTune;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

thread_local! { static COUNTING: Cell<bool> = const { Cell::new(false) }; }
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static FREES: AtomicUsize = AtomicUsize::new(0);
struct Counter;

fn counting() -> bool {
    COUNTING.try_with(Cell::get).unwrap_or(false)
}

// SAFETY: every request is forwarded unchanged to the system allocator.
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: layout is forwarded unchanged.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: layout is forwarded unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: arguments are forwarded unchanged.
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if counting() {
            FREES.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: arguments are forwarded unchanged.
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counter = Counter;

fn counts() -> (usize, usize) {
    (
        ALLOCS.load(Ordering::Relaxed),
        FREES.load(Ordering::Relaxed),
    )
}

fn spec(channels: usize) -> ProcessSpec {
    ProcessSpec {
        sample_rate: 48_000.0,
        max_block_frames: 480,
        channels,
    }
}

fn fill(buffer: &mut AudioBuffer, block: usize, hz: f32) {
    for channel in 0..buffer.channel_count() {
        for (i, x) in buffer.channel_mut(channel).iter_mut().enumerate() {
            let phase = (block * 480 + i) as f32 * std::f32::consts::TAU * hz / 48_000.0;
            *x = 0.4 * phase.sin() + 0.15 * (2.0 * phase).sin();
        }
    }
}

#[test]
fn vocoder_never_allocates_on_the_audio_path() {
    for channels in [1, 2] {
        let mut vocoder = Vocoder::new();
        let params = vocoder.params();
        vocoder.prepare(&spec(channels));
        let mut buffer = AudioBuffer::for_spec(&spec(channels));
        let before = counts();
        COUNTING.with(|flag| flag.set(true));
        for block in 0..120 {
            buffer.set_frames([1, 7, 64, 480][block % 4]);
            fill(&mut buffer, block, 140.0);
            params.bands.set(16.0 + (block * 5 % 17) as f32);
            params.carrier_hz.set(50.0 + (block * 31 % 451) as f32);
            params.noise.set((block % 5) as f32 / 4.0);
            params.release_ms.set(5.0 + (block * 11 % 196) as f32);
            params.mix.set(if block % 9 == 0 { 0.0 } else { 1.0 });
            vocoder.process(&mut buffer);
            if block % 17 == 0 {
                vocoder.reset();
            }
        }
        COUNTING.with(|flag| flag.set(false));
        assert_eq!(before, counts(), "{channels} channels");
    }
}

#[test]
fn autotune_never_allocates_on_the_audio_path() {
    for channels in [1, 2] {
        let mut tuner = AutoTune::new();
        let params = tuner.params();
        tuner.prepare(&spec(channels));
        let mut buffer = AudioBuffer::for_spec(&spec(channels));
        let before = counts();
        COUNTING.with(|flag| flag.set(true));
        for block in 0..200 {
            buffer.set_frames([1, 7, 64, 480][block % 4]);
            fill(&mut buffer, block, 150.0 + (block % 40) as f32 * 3.0);
            params.key.set((block % 12) as f32);
            params.scale.set((block % 5) as f32);
            params.speed_ms.set((block * 29 % 401) as f32);
            params.amount.set((block % 4) as f32 / 3.0);
            tuner.process(&mut buffer);
            if block % 23 == 0 {
                tuner.reset();
            }
        }
        COUNTING.with(|flag| flag.set(false));
        assert_eq!(before, counts(), "{channels} channels");
    }
}

fn measure<P: Processor>(name: &str, processor: &mut P, channels: usize, hz: f32) {
    const BLOCKS: usize = 1_000;
    processor.prepare(&spec(channels));
    let mut buffer = AudioBuffer::for_spec(&spec(channels));
    let (mut total, mut worst) = (0.0, 0.0_f64);
    for block in 0..BLOCKS {
        fill(&mut buffer, block, hz);
        let start = Instant::now();
        processor.process(&mut buffer);
        let us = start.elapsed().as_secs_f64() * 1.0e6;
        total += us;
        worst = worst.max(us);
    }
    eprintln!(
        "{name}, {channels} ch, {hz} Hz: mean={:.3} us ({:.3} % of 10 ms), max={worst:.3} us",
        total / BLOCKS as f64,
        total / BLOCKS as f64 / 100.0
    );
}

#[test]
#[ignore = "timing; run in release with --ignored --nocapture"]
fn processing_cost_per_480_frame_block() {
    for channels in [1, 2] {
        for bands in [16.0, 24.0, 32.0] {
            let mut vocoder = Vocoder::new();
            vocoder.params().bands.set(bands);
            measure(
                &format!("vocoder {bands} bands"),
                &mut vocoder,
                channels,
                140.0,
            );
        }
        for (scale, speed) in [(0.0, 0.0), (1.0, 30.0), (4.0, 400.0)] {
            let mut tuner = AutoTune::new();
            tuner.params().scale.set(scale);
            tuner.params().speed_ms.set(speed);
            measure(
                &format!("autotune scale {scale} speed {speed}"),
                &mut tuner,
                channels,
                163.0,
            );
        }
    }
}
