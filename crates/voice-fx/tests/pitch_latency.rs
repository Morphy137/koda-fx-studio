//! Diagnostics for the time alignment of the active voiced path.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::pitch::PitchFormantShifter;

#[test]
#[ignore = "differential latency diagnostic; run explicitly"]
fn active_path_perturbation_timing() {
    const BLOCK: usize = 480;
    const PULSE: usize = 24_000;
    for (pitch, formant) in [
        (0.0, 0.0),
        (-12.0, 0.0),
        (5.0, 0.0),
        (12.0, 0.0),
        (-12.0, 12.0),
    ] {
        let mut base = PitchFormantShifter::new();
        let mut changed = PitchFormantShifter::new();
        for shifter in [&mut base, &mut changed] {
            shifter.params().pitch_semitones.set(pitch);
            shifter.params().formant_semitones.set(formant);
            shifter.prepare(&ProcessSpec {
                sample_rate: 48_000.0,
                max_block_frames: BLOCK,
                channels: 1,
            });
        }
        let latency = base.latency_frames();
        let mut a = AudioBuffer::new(1, BLOCK);
        let mut b = AudioBuffer::new(1, BLOCK);
        let mut first = None;
        let mut largest = (0.0_f32, 0_usize);
        for block in 0..100 {
            for i in 0..BLOCK {
                let n = block * BLOCK + i;
                let value = 0.4 * (std::f32::consts::TAU * 160.0 * n as f32 / 48_000.0).sin();
                a.channel_mut(0)[i] = value;
                b.channel_mut(0)[i] = value + if n == PULSE { 0.05 } else { 0.0 };
            }
            base.process(&mut a);
            changed.process(&mut b);
            for i in 0..BLOCK {
                let n = block * BLOCK + i;
                let diff = (a.channel(0)[i] - b.channel(0)[i]).abs();
                if diff > 1.0e-7 && first.is_none() {
                    first = Some(n);
                }
                if diff > largest.0 {
                    largest = (diff, n);
                }
            }
        }
        eprintln!(
            "pitch={pitch}, formant={formant}, reported={latency}, first={:?}, peak_delay={}, peak={}",
            first.map(|n| n as isize - PULSE as isize),
            largest.1 as isize - PULSE as isize,
            largest.0
        );
        assert!(first.is_some(), "perturbation disappeared");
    }
}
