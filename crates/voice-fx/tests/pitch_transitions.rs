//! Changes to controls and voicing must not create sample discontinuities.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::pitch::PitchFormantShifter;

#[test]
fn changing_pitch_and_formant_on_a_steady_voice_has_no_discontinuity() {
    let mut processor = PitchFormantShifter::new();
    let params = processor.params();
    processor.prepare(&ProcessSpec {
        sample_rate: 48_000.0,
        max_block_frames: 113,
        channels: 1,
    });
    let mut buffer = AudioBuffer::new(1, 113);
    let mut previous = 0.0_f32;
    let mut worst = 0.0_f32;
    for block in 0..800 {
        if block == 200 {
            params.pitch_semitones.set(12.0);
        }
        if block == 300 {
            params.formant_semitones.set(12.0);
        }
        if block == 500 {
            params.pitch_semitones.set(-12.0);
        }
        if block == 600 {
            params.formant_semitones.set(-12.0);
        }
        if block == 700 {
            params.pitch_semitones.set(0.0);
            params.formant_semitones.set(0.0);
        }
        for (i, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample =
                0.5 * (std::f32::consts::TAU * 200.0 * (block * 113 + i) as f32 / 48_000.0).sin();
        }
        processor.process(&mut buffer);
        for &sample in buffer.channel(0) {
            assert!(sample.is_finite());
            worst = worst.max((sample - previous).abs());
            previous = sample;
        }
    }
    eprintln!("largest sample step: {worst}");
    assert!(worst < 0.10, "abrupt sample step {worst}");
}
