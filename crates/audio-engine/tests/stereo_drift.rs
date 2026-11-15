use fs_audio_engine::{DriftSettings, StereoDriftCompensator, stereo_ring};

#[test]
fn stereo_drift_keeps_channels_aligned_through_fractional_resampling() {
    let (mut producer, consumer) = stereo_ring(2048);
    for n in 0..1024 {
        let left = ((n as f32) * 0.07).sin();
        producer.push([left, -0.5 * left]).unwrap();
    }
    let mut drift = StereoDriftCompensator::new(consumer, DriftSettings::new(48_000, 256, 512));
    let mut out = [[0.0; 2]; 73];
    let mut nonzero = false;
    let mut fractional = false;
    for _ in 0..5 {
        let report = drift.pull(&mut out);
        assert!(report.audible);
        fractional |= (report.ratio - 1.0).abs() > 1e-9;
        for [l, r] in out {
            assert!(l.is_finite() && r.is_finite());
            nonzero |= l.abs() > 0.1;
            assert!((r + 0.5 * l).abs() < 1e-5);
        }
    }
    assert!(nonzero && fractional);
}

#[test]
fn starvation_reprime_and_flush_operate_on_whole_frames() {
    let (mut producer, consumer) = stereo_ring(128);
    let mut drift = StereoDriftCompensator::new(consumer, DriftSettings::new(48_000, 8, 16));
    let mut out = [[1.0; 2]; 32];
    assert!(!drift.pull(&mut out).audible);
    assert_eq!(out, [[0.0; 2]; 32]);
    for _ in 0..16 {
        producer.push([0.25, -0.75]).unwrap();
    }
    let report = drift.pull(&mut out);
    assert!(report.just_primed && report.underrun_frames > 0);
    assert!(!drift.is_primed());
    assert!(out.iter().all(|f| *f == [0.0, 0.0] || *f == [0.25, -0.75]));
    for _ in 0..16 {
        producer.push([0.25, -0.75]).unwrap();
    }
    assert!(drift.pull(&mut out[..4]).just_primed);
    drift.flush();
    assert!(!drift.pull(&mut out).audible);
    drift.set_fill_levels(8, 16);
    let _consumer = drift.into_consumer();
}
