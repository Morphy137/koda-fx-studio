//! Allocation and cost measurements on the actual processor.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::pitch::PitchFormantShifter;
use fs_voice_fx::pitch::detect::PitchDetector;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

thread_local! { static COUNTING: Cell<bool> = const { Cell::new(false) }; }
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static FREES: AtomicUsize = AtomicUsize::new(0);
struct Counter;
// SAFETY: every request is forwarded unchanged to the system allocator.
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: layout is forwarded unchanged.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: layout is forwarded unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: arguments are forwarded unchanged.
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            FREES.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: arguments are forwarded unchanged.
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counter = Counter;

#[test]
fn process_and_reset_never_allocate_or_free() {
    for channels in [1, 2] {
        let mut shifter = PitchFormantShifter::new();
        let params = shifter.params();
        shifter.prepare(&ProcessSpec {
            sample_rate: 48_000.0,
            max_block_frames: 480,
            channels,
        });
        let mut detector = PitchDetector::new(48_000.0);
        let mut buffer = AudioBuffer::new(channels, 480);
        let before = (
            ALLOCS.load(Ordering::Relaxed),
            FREES.load(Ordering::Relaxed),
        );
        COUNTING.with(|flag| flag.set(true));
        for n in 0..60 {
            buffer.set_frames([1, 7, 64, 480][n % 4]);
            for channel in 0..channels {
                for (i, x) in buffer.channel_mut(channel).iter_mut().enumerate() {
                    *x = ((i + n * 480) as f32 * 0.021).sin() * 0.2;
                }
            }
            params
                .pitch_semitones
                .set(if n % 2 == 0 { -12.0 } else { 12.0 });
            params
                .formant_semitones
                .set(if n % 2 == 0 { 12.0 } else { -12.0 });
            shifter.process(&mut buffer);
            detector.process(buffer.channel(0));
            if n % 10 == 0 {
                shifter.reset();
                detector.reset();
            }
        }
        COUNTING.with(|flag| flag.set(false));
        let after = (
            ALLOCS.load(Ordering::Relaxed),
            FREES.load(Ordering::Relaxed),
        );
        assert_eq!(before, after, "{channels} channels");
    }
}

#[test]
fn sustained_active_processing_does_not_allocate_or_free() {
    for channels in [1, 2] {
        let mut shifter = PitchFormantShifter::new();
        let params = shifter.params();
        params.pitch_semitones.set(7.0);
        params.formant_semitones.set(-7.0);
        shifter.prepare(&ProcessSpec {
            sample_rate: 48_000.0,
            max_block_frames: 480,
            channels,
        });
        let latency = shifter.latency_frames();
        let mut buffer = AudioBuffer::new(channels, 480);
        let before = (
            ALLOCS.load(Ordering::Relaxed),
            FREES.load(Ordering::Relaxed),
        );
        let mut difference = 0.0_f64;
        let mut random = 5_u32;
        for block in 0..160 {
            // Alternate voiced and unvoiced stretches so the noise path and
            // both cross-fades run too; the last 60 blocks stay voiced.
            let unvoiced = block < 100 && (block / 12) % 2 == 1;
            for channel in 0..channels {
                for (i, sample) in buffer.channel_mut(channel).iter_mut().enumerate() {
                    *sample = if unvoiced {
                        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        (f64::from(random) / f64::from(u32::MAX) - 0.5) as f32 * 0.3
                    } else {
                        0.3 * (std::f32::consts::TAU * 160.0 * (block * 480 + i) as f32 / 48_000.0)
                            .sin()
                    };
                }
            }
            COUNTING.with(|flag| flag.set(true));
            shifter.process(&mut buffer);
            COUNTING.with(|flag| flag.set(false));
            if block >= 120 {
                for (i, &sample) in buffer.channel(0).iter().enumerate() {
                    let n = block * 480 + i - latency;
                    let dry = 0.3 * (std::f32::consts::TAU * 160.0 * n as f32 / 48_000.0).sin();
                    difference += f64::from((sample - dry).abs());
                }
            }
        }
        let after = (
            ALLOCS.load(Ordering::Relaxed),
            FREES.load(Ordering::Relaxed),
        );
        assert!(difference > 1.0, "active path was not exercised");
        assert_eq!(before, after, "{channels} channels");
    }
}

#[test]
#[ignore = "timing; run in release with --ignored --nocapture"]
fn processing_cost_on_harmonic_signal() {
    const BLOCKS: usize = 1_000;
    for (pitch, formant, hz) in [
        (-12.0, 0.0, 160.0),
        (0.0, 0.0, 160.0),
        (12.0, 0.0, 160.0),
        (0.0, -12.0, 160.0),
        (0.0, 12.0, 160.0),
        (-12.0, 12.0, 160.0),
        (12.0, 12.0, 160.0),
        (-12.0, 12.0, 60.0),
        (12.0, 12.0, 500.0),
    ] {
        let mut shifter = PitchFormantShifter::new();
        shifter.params().pitch_semitones.set(pitch);
        shifter.params().formant_semitones.set(formant);
        shifter.prepare(&ProcessSpec {
            sample_rate: 48_000.0,
            max_block_frames: 480,
            channels: 1,
        });
        let mut buffer = AudioBuffer::new(1, 480);
        let mut total = 0.0;
        let mut worst = 0.0_f64;
        for block in 0..BLOCKS {
            for (i, x) in buffer.channel_mut(0).iter_mut().enumerate() {
                let phase = (block * 480 + i) as f32 * std::f32::consts::TAU * hz / 48_000.0;
                *x = 0.45 * phase.sin() + 0.12 * (2.0 * phase).sin();
            }
            let start = Instant::now();
            shifter.process(&mut buffer);
            let us = start.elapsed().as_secs_f64() * 1.0e6;
            total += us;
            worst = worst.max(us);
        }
        eprintln!(
            "pitch={pitch}, formant={formant}, input={hz} Hz: latency={} frames, mean={:.3} us ({:.3} % of 10 ms), max={worst:.3} us",
            shifter.latency_frames(),
            total / BLOCKS as f64,
            total / BLOCKS as f64 / 100.0
        );
    }
    // Unvoiced input alternating with voice every 100 ms: the noise path,
    // and both paths at once during each cross-fade.
    for (pitch, formant) in [(-12.0, 0.0), (12.0, 12.0), (-12.0, -12.0)] {
        let mut shifter = PitchFormantShifter::new();
        shifter.params().pitch_semitones.set(pitch);
        shifter.params().formant_semitones.set(formant);
        shifter.prepare(&ProcessSpec {
            sample_rate: 48_000.0,
            max_block_frames: 480,
            channels: 1,
        });
        let mut buffer = AudioBuffer::new(1, 480);
        let mut random = 9_u32;
        let mut total = 0.0;
        let mut worst = 0.0_f64;
        for block in 0..BLOCKS {
            for (i, x) in buffer.channel_mut(0).iter_mut().enumerate() {
                *x = if (block / 10) % 2 == 0 {
                    random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (f64::from(random) / f64::from(u32::MAX) - 0.5) as f32 * 0.3
                } else {
                    0.45 * ((block * 480 + i) as f32 * std::f32::consts::TAU * 160.0 / 48_000.0)
                        .sin()
                };
            }
            let start = Instant::now();
            shifter.process(&mut buffer);
            let us = start.elapsed().as_secs_f64() * 1.0e6;
            total += us;
            worst = worst.max(us);
        }
        eprintln!(
            "noise/voice alternating, pitch={pitch}, formant={formant}: mean={:.3} us ({:.3} % of 10 ms), max={worst:.3} us",
            total / BLOCKS as f64,
            total / BLOCKS as f64 / 100.0
        );
    }
}
