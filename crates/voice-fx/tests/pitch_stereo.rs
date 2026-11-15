//! Active stereo pitch shifting must not depend on a signal in the left channel.
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_voice_fx::pitch::PitchFormantShifter;

#[test]
fn right_only_voice_is_shifted_without_leaking_into_left() {
    let mut shifter = PitchFormantShifter::new();
    shifter.params().pitch_semitones.set(12.0);
    shifter.prepare(&ProcessSpec {
        sample_rate: 48_000.0,
        max_block_frames: 480,
        channels: 2,
    });
    let mut buffer = AudioBuffer::new(2, 480);
    let mut target = (0.0_f64, 0.0_f64);
    let mut source = (0.0_f64, 0.0_f64);
    let mut leak = 0.0_f32;
    for block in 0..200 {
        buffer.channel_mut(0).fill(0.0);
        for (i, sample) in buffer.channel_mut(1).iter_mut().enumerate() {
            *sample =
                0.4 * (std::f32::consts::TAU * 200.0 * (block * 480 + i) as f32 / 48_000.0).sin();
        }
        shifter.process(&mut buffer);
        for (i, (&l, &r)) in buffer.channel(0).iter().zip(buffer.channel(1)).enumerate() {
            assert!(l.is_finite() && r.is_finite());
            leak = leak.max(l.abs());
            if block >= 100 {
                let n = (block * 480 + i) as f64;
                let angle = std::f64::consts::TAU * n / 48_000.0;
                target.0 += f64::from(r) * (400.0 * angle).cos();
                target.1 += f64::from(r) * (400.0 * angle).sin();
                source.0 += f64::from(r) * (200.0 * angle).cos();
                source.1 += f64::from(r) * (200.0 * angle).sin();
            }
        }
    }
    let power = |(re, im): (f64, f64)| re * re + im * im;
    eprintln!(
        "target power {}, source power {}, leak {leak}",
        power(target),
        power(source)
    );
    assert!(power(target) > 100.0 && power(target) > power(source) * 4.0);
    assert!(leak < 1.0e-6);
}

#[test]
fn active_coherent_stereo_retains_quadrature_phase() {
    let mut shifter = PitchFormantShifter::new();
    shifter.params().pitch_semitones.set(12.0);
    shifter.prepare(&ProcessSpec {
        sample_rate: 48_000.0,
        max_block_frames: 480,
        channels: 2,
    });
    let mut buffer = AudioBuffer::new(2, 480);
    let mut spectrum = [[0.0_f64; 2]; 2];
    for block in 0..200 {
        for i in 0..480 {
            let phase = std::f32::consts::TAU * 160.0 * (block * 480 + i) as f32 / 48_000.0;
            buffer.channel_mut(0)[i] = 0.5 * phase.sin();
            buffer.channel_mut(1)[i] = 0.5 * phase.cos();
        }
        shifter.process(&mut buffer);
        if block >= 100 {
            for (channel, components) in spectrum.iter_mut().enumerate() {
                for (i, &sample) in buffer.channel(channel).iter().enumerate() {
                    let phase = std::f64::consts::TAU * 320.0 * (block * 480 + i) as f64 / 48_000.0;
                    components[0] += f64::from(sample) * phase.cos();
                    components[1] += f64::from(sample) * phase.sin();
                }
            }
        }
    }
    let phase = |x: [f64; 2]| x[0].atan2(x[1]);
    let raw_difference = phase(spectrum[1]) - phase(spectrum[0]);
    let difference = (raw_difference + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
        - std::f64::consts::PI;
    eprintln!("stereo phase difference: {difference} rad");
    assert!((difference.abs() - std::f64::consts::FRAC_PI_2).abs() < 0.20);
}

#[test]
fn distinct_voiced_channels_are_shifted_independently() {
    let mut shifter = PitchFormantShifter::new();
    shifter.params().pitch_semitones.set(12.0);
    shifter.prepare(&ProcessSpec {
        sample_rate: 48_000.0,
        max_block_frames: 480,
        channels: 2,
    });
    let mut buffer = AudioBuffer::new(2, 480);
    let mut wanted = [[0.0_f64; 2]; 2];
    let mut unwanted = [[0.0_f64; 2]; 2];
    for block in 0..200 {
        for i in 0..480 {
            let t = (block * 480 + i) as f32 / 48_000.0;
            buffer.channel_mut(0)[i] = 0.4 * (std::f32::consts::TAU * 160.0 * t).sin();
            buffer.channel_mut(1)[i] = 0.4 * (std::f32::consts::TAU * 220.0 * t).sin();
        }
        shifter.process(&mut buffer);
        if block >= 100 {
            for (channel, (good_components, bad_components)) in
                wanted.iter_mut().zip(unwanted.iter_mut()).enumerate()
            {
                for (i, &sample) in buffer.channel(channel).iter().enumerate() {
                    let t = (block * 480 + i) as f64 / 48_000.0;
                    let good = std::f64::consts::TAU * [320.0, 440.0][channel] * t;
                    let bad = std::f64::consts::TAU * [440.0, 320.0][channel] * t;
                    good_components[0] += f64::from(sample) * good.cos();
                    good_components[1] += f64::from(sample) * good.sin();
                    bad_components[0] += f64::from(sample) * bad.cos();
                    bad_components[1] += f64::from(sample) * bad.sin();
                }
            }
        }
    }
    let power = |v: [f64; 2]| v[0] * v[0] + v[1] * v[1];
    for channel in 0..2 {
        assert!(power(wanted[channel]) > 100.0);
        assert!(power(wanted[channel]) > power(unwanted[channel]) * 100.0);
    }
}
