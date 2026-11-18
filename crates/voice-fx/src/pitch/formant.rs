//! Band-limited resampling of pitch-synchronous grains.
//!
//! This is a building block, not a complete formant shifter: PSOLA must choose
//! analysis/synthesis epochs and manage overlap and source availability. `new`
//! builds a fixed interpolation table off the audio thread. `sample` is
//! stateless, allocation-free and bounded, so there is nothing to reset.

use std::f32::consts::PI;

const TAPS: usize = 32;
const PHASES: usize = 64;
const CUTOFF_STEPS: usize = 16;

pub(super) struct FormantResampler {
    coefficients: Vec<f32>,
}

impl FormantResampler {
    /// Construct off the audio thread; valid pitch/formant ratios are 0.5..=2.
    pub(super) fn new() -> Self {
        let mut coefficients = vec![0.0; (CUTOFF_STEPS + 1) * (PHASES + 1) * TAPS];
        for cutoff_index in 0..=CUTOFF_STEPS {
            let ratio = 1.0 + cutoff_index as f32 / CUTOFF_STEPS as f32;
            let cutoff = 0.94 / ratio;
            for phase in 0..=PHASES {
                let fraction = phase as f32 / PHASES as f32;
                let base = (cutoff_index * (PHASES + 1) + phase) * TAPS;
                let mut sum = 0.0;
                for tap in 0..TAPS {
                    let distance = tap as f32 - (TAPS / 2 - 1) as f32 - fraction;
                    let x = PI * distance * cutoff;
                    let sinc = if x.abs() < 1.0e-6 { 1.0 } else { x.sin() / x };
                    let window = 0.42
                        + 0.5 * (PI * distance / 16.0).cos()
                        + 0.08 * (2.0 * PI * distance / 16.0).cos();
                    let coefficient = cutoff * sinc * window;
                    coefficients[base + tap] = coefficient;
                    sum += coefficient;
                }
                for coefficient in &mut coefficients[base..base + TAPS] {
                    *coefficient /= sum;
                }
            }
        }
        Self { coefficients }
    }

    /// Read `center + offset * ratio` from a circular source with anti-aliasing.
    /// `center` is an epoch index, `offset` is in output frames from the
    /// synthesis epoch. The caller must ensure all 32 source taps are valid
    /// historical input, including at startup and around ring wrap.
    pub(super) fn sample(&self, ring: &[f32], center: usize, offset: f32, ratio: f32) -> f32 {
        if ring.is_empty() || !offset.is_finite() || !ratio.is_finite() {
            return 0.0;
        }
        let ratio = ratio.clamp(0.5, 2.0);
        let position = offset.clamp(-1_000_000.0, 1_000_000.0) * ratio;
        let whole = position.floor() as isize;
        let phase = (position - whole as f32) * PHASES as f32;
        let phase_index = (phase as usize).min(PHASES - 1);
        let phase_mix = phase - phase_index as f32;
        let cutoff = (ratio - 1.0).max(0.0) * CUTOFF_STEPS as f32;
        let cutoff_index = (cutoff as usize).min(CUTOFF_STEPS - 1);
        let cutoff_mix = cutoff - cutoff_index as f32;
        let mut out = 0.0;
        for tap in 0..TAPS {
            let relative = whole + tap as isize - (TAPS / 2 - 1) as isize;
            let source = ((center % ring.len())
                + relative.rem_euclid(ring.len() as isize) as usize)
                % ring.len();
            let value = ring[source];
            let value = if value.is_finite() && value.abs() >= 1.0e-20 {
                value.clamp(-16.0, 16.0)
            } else {
                0.0
            };
            let row = (cutoff_index * (PHASES + 1) + phase_index) * TAPS + tap;
            let next_row = row + (PHASES + 1) * TAPS;
            let a = self.coefficients[row] * (1.0 - phase_mix)
                + self.coefficients[row + TAPS] * phase_mix;
            let b = self.coefficients[next_row] * (1.0 - phase_mix)
                + self.coefficients[next_row + TAPS] * phase_mix;
            out += value * (a * (1.0 - cutoff_mix) + b * cutoff_mix);
        }
        if out.is_finite() && out.abs() >= 1.0e-20 {
            out
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn rejects_aliases_when_compressing_grains() {
        // 0.4 cycles/sample aliases to 0.2 when sampled at double speed.
        let ring: Vec<f32> = (0..1280).map(|n| (TAU * 0.4 * n as f32).cos()).collect();
        let resampler = FormantResampler::new();
        let rms = ((-100..100)
            .map(|i| resampler.sample(&ring, 640, i as f32, 2.0).powi(2))
            .sum::<f32>()
            / 200.0)
            .sqrt();
        assert!(rms < 0.03, "aliased rms: {rms}");
    }

    #[test]
    fn resampling_alone_also_shifts_pitch() {
        let sr = 48_000.0_f32;
        let period = 480_usize;
        let input: Vec<f32> = (0..period * 4)
            .map(|n| {
                let phase = TAU * n as f32 / period as f32;
                let mut sample = 0.25 * phase.cos();
                for harmonic in 2..=20 {
                    let distance = (harmonic as f32 * 100.0 - 1200.0) / 200.0;
                    sample +=
                        0.08 * (-0.5 * distance * distance).exp() * (phase * harmonic as f32).cos();
                }
                sample
            })
            .collect();
        let resampler = FormantResampler::new();
        let mut output = vec![0.0_f32; period * 4];
        for (n, output_sample) in output.iter_mut().enumerate() {
            for grain in -1..=4 {
                let offset = n as isize - grain * period as isize;
                if offset.abs() < period as isize {
                    let window = 0.5 + 0.5 * (PI * offset as f32 / period as f32).cos();
                    *output_sample +=
                        window * resampler.sample(&input, period * 2, offset as f32, 2.0);
                }
            }
        }
        let amplitude = |frequency: f32| -> f32 {
            let (re, im) = output
                .iter()
                .enumerate()
                .fold((0.0, 0.0), |(re, im), (n, x)| {
                    let phase = TAU * frequency * n as f32 / sr;
                    (re + x * phase.cos(), im + x * phase.sin())
                });
            2.0 * (re * re + im * im).sqrt() / output.len() as f32
        };
        let f0 = amplitude(100.0);
        let octave = amplitude(200.0);
        let formant_before = amplitude(1200.0);
        let formant_after = amplitude(2400.0);
        println!(
            "F0={f0:.6}, octave={octave:.6}, formant1200={formant_before:.6}, formant2400={formant_after:.6}"
        );
        // This unit isolates resampling, without PSOLA's period scheduling.
        // It must not be mistaken for proof of independent formant control.
        assert!(f0 < octave * 0.01, "isolated resampling: {f0} vs {octave}");
        assert!(formant_after > formant_before * 2.0);
    }

    #[test]
    fn resamples_a_periodic_grain_at_the_requested_frequency() {
        let ring: Vec<f32> = (0..1024)
            .map(|n| (TAU * 16.0 * n as f32 / 1024.0).cos())
            .collect();
        let resampler = FormantResampler::new();
        for ratio in [0.5, 1.0, 2.0] {
            for offset in -80..80 {
                let actual = resampler.sample(&ring, 512, offset as f32, ratio);
                let expected = (TAU * 16.0 * offset as f32 * ratio / 1024.0).cos();
                assert!(
                    (actual - expected).abs() < 0.015,
                    "ratio {ratio}, offset {offset}, got {actual}, expected {expected}"
                );
            }
        }
    }
}
