//! Level stability under changes of pitch and formant.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::pitch::PitchFormantShifter;

fn rms(pitch: f32, formant: f32) -> f64 {
    let mut processor = PitchFormantShifter::new();
    processor.params().pitch_semitones.set(pitch);
    processor.params().formant_semitones.set(formant);
    processor.prepare(&ProcessSpec {
        sample_rate: 48_000.0,
        max_block_frames: 480,
        channels: 1,
    });
    let mut buffer = AudioBuffer::new(1, 480);
    let mut power = 0.0_f64;
    for block in 0..300 {
        for (i, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample =
                0.5 * (std::f32::consts::TAU * 120.0 * (block * 480 + i) as f32 / 48_000.0).sin();
        }
        processor.process(&mut buffer);
        if block >= 200 {
            power += buffer
                .channel(0)
                .iter()
                .map(|&x| f64::from(x).powi(2))
                .sum::<f64>();
        }
    }
    (power / 48_000.0).sqrt()
}

#[test]
fn changing_controls_does_not_lose_most_of_the_voice_level() {
    let reference = rms(0.0, 0.0);
    for (pitch, formant) in [(-2.0, 0.0), (2.0, 0.0), (0.0, -12.0), (0.0, 12.0)] {
        let measured = rms(pitch, formant);
        eprintln!(
            "pitch={pitch}, formant={formant}, level ratio={}",
            measured / reference
        );
        assert!(
            measured >= reference * 0.5 && measured <= reference * 2.0,
            "pitch={pitch}, formant={formant}, reference={reference}, output={measured}"
        );
    }
}

#[test]
#[ignore = "synthetic spectral diagnostic; run explicitly in release mode"]
fn sine_residual_energy_by_pitch() {
    for pitch in [-12.0_f32, -5.0, -2.0, 0.0, 2.0, 5.0, 12.0] {
        let mut processor = PitchFormantShifter::new();
        processor.params().pitch_semitones.set(pitch);
        processor.prepare(&ProcessSpec {
            sample_rate: 48_000.0,
            max_block_frames: 480,
            channels: 1,
        });
        let mut buffer = AudioBuffer::new(1, 480);
        let (mut total, mut re, mut im) = (0.0_f64, 0.0_f64, 0.0_f64);
        let target = 120.0 * 2.0_f64.powf(f64::from(pitch) / 12.0);
        for block in 0..300 {
            for (i, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
                let t = (block * 480 + i) as f64 / 48_000.0;
                *sample = (0.5 * (std::f64::consts::TAU * 120.0 * t).sin()) as f32;
            }
            processor.process(&mut buffer);
            if block >= 200 {
                for (i, &sample) in buffer.channel(0).iter().enumerate() {
                    let t = (block * 480 + i) as f64 / 48_000.0;
                    let angle = std::f64::consts::TAU * target * t;
                    let sample = f64::from(sample);
                    total += sample * sample;
                    re += sample * angle.cos();
                    im += sample * angle.sin();
                }
            }
        }
        let residual = (1.0 - 2.0 * (re * re + im * im) / (48_000.0 * total)).max(0.0);
        eprintln!(
            "pitch={pitch:+}: residual power ratio={residual:.6}, residual dB={:.2}",
            10.0 * residual.max(1.0e-20).log10()
        );
    }
}
