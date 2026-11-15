use fs_audio_engine::{
    DriftSettings, PostChainMix, SampleFormat, StereoDriftCompensator, mix_post_chain, stereo_ring,
    write_stereo_frames,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counter;
thread_local! { static COUNTS: Cell<Option<(usize, usize)>> = const { Cell::new(None) }; }
#[global_allocator]
static ALLOCATOR: Counter = Counter;
// SAFETY: all requests are delegated unchanged to System.
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNTS.try_with(|v| {
            if let Some((a, d)) = v.get() {
                v.set(Some((a + 1, d)));
            }
        });
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let _ = COUNTS.try_with(|v| {
            if let Some((a, d)) = v.get() {
                v.set(Some((a, d + 1)));
            }
        });
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn mixed_frames_transport_drift_and_encode_without_heap_activity() {
    let (mut producer, consumer) = stereo_ring(1024);
    let mut drift = StereoDriftCompensator::new(consumer, DriftSettings::new(48_000, 64, 128));
    let voice = [0.0; 256];
    let extra = [[0.5, -0.25]; 256];
    let mut cable = [[0.0; 2]; 256];
    let mut monitor = [[0.0; 2]; 256];
    let mut output = [[0.0; 2]; 32];
    let mut bytes = [0u8; 192];
    COUNTS.with(|v| v.set(Some((0, 0))));
    mix_post_chain(
        &voice,
        &extra,
        &mut cable,
        &mut monitor,
        PostChainMix::default(),
    );
    let pushed = producer.push_partial_slice(&cable).0.len();
    let report = drift.pull(&mut output);
    let written = write_stereo_frames(SampleFormat::Pcm24Packed, &output, &mut bytes);
    drift.flush();
    let counts = COUNTS.with(|v| v.replace(None)).unwrap();
    assert_eq!(counts, (0, 0));
    assert_eq!(pushed, 256);
    assert!(report.audible);
    assert_eq!(written, 32);
    assert!(
        output
            .iter()
            .all(|frame| (frame[0] - 0.5).abs() < 1e-6 && (frame[1] + 0.25).abs() < 1e-6)
    );
    assert_ne!(&bytes[..3], &bytes[3..6]);
}
