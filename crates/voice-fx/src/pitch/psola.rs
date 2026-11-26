//! Streaming time-domain pitch-synchronous overlap-add.
//!
//! Voiced grains are centred on maxima in a reference channel and overlap with
//! Hann windows. A shared epoch schedule preserves inter-channel timing.
//! Unvoiced sound (hiss, fricatives, breath) takes a separate noise path: the
//! analysis spacing is kept (no repetition or dropping), grains are not
//! snapped to peaks, two-hop Hann windows overlap to a flat sum and each
//! overlap is normalised for the measured correlation between neighbouring
//! grains, so no periodicity is imposed and the level is kept. The two paths
//! cross-fade with equal power. Storage is fixed at construction and all
//! indexing is relative to an absolute timeline.

use super::formant::FormantResampler;

use std::f32::consts::{FRAC_PI_2, PI};

/// How long a voiced period is kept after the detector reports unvoiced.
/// The detector looks about 23 ms ahead of the synthesised source, so this
/// moves the switch to the noise path close to the real end of the vowel.
const VOICED_HANGOVER_SECONDS: f32 = 0.03;
/// Hop of the noise path; its Hann windows span two hops.
const NOISE_HOP_SECONDS: f32 = 0.01;
/// Cross-fade from the noise path into voiced grains. Short, so the start of
/// a word does not leak the untransformed voice.
const TO_VOICED_FADE_SECONDS: f32 = 0.003;
/// Cross-fade from voiced grains into the noise path.
const TO_NOISE_FADE_SECONDS: f32 = 0.01;
/// Upper bound of the switch back to the exact dry signal at neutral controls.
const NEUTRAL_RELEASE_SECONDS: f32 = 0.02;
/// Noise-path window energy below which the output is treated as silent.
const MIN_NOISE_WEIGHT: f32 = 1.0e-12;
/// Taps the formant resampler reads before and after its centre.
const RESAMPLER_MARGIN_BEFORE: i128 = 15;
const RESAMPLER_MARGIN_AFTER: i128 = 16;
/// Random source offset of formant-shifted noise grains, in hops per unit of
/// |formant ratio - 1|, capped at one hop. Resampled neighbours reuse source
/// samples at a fixed lag, which sounds like a comb ("repetition pitch");
/// a random offset per grain smears that lag.
const NOISE_JITTER_PER_RATIO: f32 = 4.0;
const NOISE_JITTER_SEED: u32 = 0x9E37_79B9;

pub(super) struct Psola {
    input: [Vec<f32>; 2],
    sum: [Vec<f32>; 2],
    weight: Vec<f32>,
    noise_sum: [Vec<f32>; 2],
    noise_weight: Vec<f32>,
    noise_weight_squared: Vec<f32>,
    noise_cross: [Vec<f32>; 2],
    cursor: u64,
    next_center: f64,
    next_noise_center: u64,
    noise_hop: usize,
    noise_random: u32,
    latency: usize,
    max_period: usize,
    channels: usize,
    last_period: f32,
    default_period: f32,
    hangover_frames: usize,
    hangover_remaining: usize,
    noise_mix: f32,
    to_voiced_step: f32,
    to_noise_step: f32,
    output_active: bool,
    release_frames: usize,
    release_remaining: usize,
    transition_frames: usize,
    transition_remaining: usize,
    transition_offset: [f32; 2],
    previous_output: [f32; 2],
    polarity: f32,
    formant_ratio: f32,
    resampler: FormantResampler,
    grain: [Vec<f32>; 2],
    grain_valid: Vec<bool>,
    /// Hann window of the last voiced grain radius, rebuilt only when it changes.
    voiced_window: Vec<f32>,
    voiced_window_radius: usize,
    noise_window: Vec<f32>,
    input_power: [f32; 2],
    output_power: [f32; 2],
    compensation: [f32; 2],
    power_step: f32,
    gain_step: f32,
}

impl Psola {
    pub(super) fn new(rate: f32, channels: usize) -> Self {
        let latency = (rate * 0.04).round() as usize;
        let max_period = (rate / 60.0).ceil() as usize;
        let size = latency + 6 * max_period + 16;
        // Noise grains read up to latency - 3 hops ahead of their centre:
        // a 10 ms hop stays inside the 40 ms latency even at formant x2.
        let noise_hop = ((rate * NOISE_HOP_SECONDS).round() as usize).clamp(1, max_period);
        let frames = |seconds: f32| (rate * seconds).round().max(1.0);
        Self {
            input: [vec![0.0; size], vec![0.0; size]],
            sum: [vec![0.0; size], vec![0.0; size]],
            weight: vec![0.0; size],
            noise_sum: [vec![0.0; size], vec![0.0; size]],
            noise_weight: vec![0.0; size],
            noise_weight_squared: vec![0.0; size],
            noise_cross: [vec![0.0; size], vec![0.0; size]],
            cursor: 0,
            next_center: 0.0,
            next_noise_center: 0,
            noise_hop,
            noise_random: NOISE_JITTER_SEED,
            latency,
            max_period,
            channels: channels.clamp(1, 2),
            last_period: rate / 160.0,
            default_period: rate / 160.0,
            hangover_frames: frames(VOICED_HANGOVER_SECONDS) as usize,
            hangover_remaining: 0,
            noise_mix: 1.0,
            to_voiced_step: 1.0 / frames(TO_VOICED_FADE_SECONDS),
            to_noise_step: 1.0 / frames(TO_NOISE_FADE_SECONDS),
            output_active: false,
            release_frames: frames(NEUTRAL_RELEASE_SECONDS) as usize,
            release_remaining: 0,
            transition_frames: (rate * 0.008).round().max(1.0) as usize,
            transition_remaining: 0,
            transition_offset: [0.0; 2],
            previous_output: [0.0; 2],
            polarity: 0.0,
            formant_ratio: 1.0,
            resampler: FormantResampler::new(),
            // Also holds noise grains: 2 * noise_hop <= 2 * max_period.
            grain: [vec![0.0; 2 * max_period + 1], vec![0.0; 2 * max_period + 1]],
            grain_valid: vec![false; 2 * max_period + 1],
            voiced_window: vec![0.0; 2 * max_period + 1],
            voiced_window_radius: 0,
            noise_window: (0..=2 * noise_hop)
                .map(|offset| hann(offset, noise_hop))
                .collect(),
            input_power: [0.0; 2],
            output_power: [0.0; 2],
            compensation: [1.0; 2],
            power_step: 1.0 - (-1.0 / (0.04 * rate)).exp(),
            gain_step: 1.0 - (-1.0 / (0.10 * rate)).exp(),
        }
    }

    pub(super) fn latency(&self) -> usize {
        self.latency
    }

    pub(super) fn set_formant_ratio(&mut self, ratio: f32) {
        self.formant_ratio = if ratio.is_finite() {
            ratio.clamp(0.5, 2.0)
        } else {
            1.0
        };
    }

    pub(super) fn reset(&mut self) {
        for buffer in self
            .input
            .iter_mut()
            .chain(&mut self.sum)
            .chain(&mut self.noise_sum)
            .chain(&mut self.noise_cross)
        {
            buffer.fill(0.0);
        }
        self.weight.fill(0.0);
        self.noise_weight.fill(0.0);
        self.noise_weight_squared.fill(0.0);
        self.cursor = 0;
        self.next_center = 0.0;
        self.next_noise_center = 0;
        self.noise_random = NOISE_JITTER_SEED;
        self.last_period = self.default_period;
        self.hangover_remaining = 0;
        self.noise_mix = 1.0;
        self.output_active = false;
        self.release_remaining = 0;
        self.transition_remaining = 0;
        self.transition_offset = [0.0; 2];
        self.previous_output = [0.0; 2];
        self.polarity = 0.0;
        self.formant_ratio = 1.0;
        self.grain_valid.fill(false);
        self.input_power = [0.0; 2];
        self.output_power = [0.0; 2];
        self.compensation = [1.0; 2];
    }

    pub(super) fn tick(
        &mut self,
        samples: [f32; 2],
        period: f32,
        ratio: f32,
        active: bool,
    ) -> [f32; 2] {
        let len = self.weight.len();
        let t = self.cursor;
        let write = t as usize % len;
        for (ch, sample) in samples.iter().enumerate().take(self.channels) {
            self.input[ch][write] = *sample;
        }
        // period=1 means the latest analysis is unvoiced. Keep the last valid
        // period briefly across short dropouts and up to the vowel's end,
        // then fall back to a bounded 160 Hz period for the muted voiced path.
        let voiced = if period >= 2.0 {
            self.last_period = period;
            self.hangover_remaining = self.hangover_frames;
            true
        } else if self.hangover_remaining > 0 {
            self.hangover_remaining -= 1;
            true
        } else {
            self.last_period = self.default_period;
            false
        };
        self.noise_mix = if voiced {
            (self.noise_mix - self.to_voiced_step).max(0.0)
        } else {
            (self.noise_mix + self.to_noise_step).min(1.0)
        };
        // Keep the paths warm even when the controls are neutral. The dry
        // output below remains bit-exact in the settled neutral state. The
        // voiced grain schedule runs continuously so that the first grains of
        // a word continue an existing schedule instead of starting cold.
        if t >= self.latency as u64 {
            self.place_voiced_grains(t, ratio);
            if !voiced || self.noise_mix > 0.0 {
                self.place_noise_grains(t);
            }
        }
        let (voiced_gain, noise_gain) = if self.noise_mix <= 0.0 {
            (1.0, 0.0)
        } else if self.noise_mix >= 1.0 {
            (0.0, 1.0)
        } else {
            let angle = FRAC_PI_2 * self.noise_mix;
            (angle.cos(), angle.sin())
        };
        let mut direct = [0.0; 2];
        let mut transformed = [0.0; 2];
        for ch in 0..self.channels {
            let dry = if t >= self.latency as u64 {
                self.input[ch][(t as usize - self.latency) % len]
            } else {
                0.0
            };
            let processed = self.sum[ch][write] / self.weight[write].max(1.0);
            // Only voiced grains lose level, so learn their gain while the
            // voiced path plays alone and hold it across unvoiced sound.
            if self.noise_mix <= 0.0 {
                self.track_voiced_level(ch, dry, processed);
            }
            self.compensation[ch] +=
                self.gain_step * (self.target_gain(ch) - self.compensation[ch]);
            let noise_energy = self.noise_weight_squared[write] + self.noise_cross[ch][write];
            let noise = if noise_energy > MIN_NOISE_WEIGHT {
                self.noise_sum[ch][write] / noise_energy.sqrt()
            } else {
                0.0
            };
            direct[ch] = dry;
            transformed[ch] = processed * self.compensation[ch] * voiced_gain + noise * noise_gain;
            self.sum[ch][write] = 0.0;
            self.noise_sum[ch][write] = 0.0;
            self.noise_cross[ch][write] = 0.0;
        }
        let entering = active && !self.output_active;
        if active {
            self.output_active = true;
            self.release_remaining = self.release_frames;
        } else if self.output_active {
            // Once the smoothed controls reach neutral, switch to the exact
            // delayed input at a nearby low-discontinuity sample, bounded by
            // 20 ms. No dry signal is mixed while controls remain active.
            let continuous =
                (0..self.channels).all(|ch| (direct[ch] - self.previous_output[ch]).abs() < 0.05);
            if continuous || self.release_remaining == 0 {
                self.output_active = false;
                self.transition_remaining = 0;
            } else {
                self.release_remaining -= 1;
            }
        }
        // Fade only the discontinuity offset when entering the active path;
        // unlike a wet/dry crossfade this does not mix in current dry audio.
        if entering {
            self.transition_remaining = self.transition_frames;
            for (ch, &sample) in transformed.iter().enumerate().take(self.channels) {
                self.transition_offset[ch] = self.previous_output[ch] - sample;
            }
        }
        let mut out = [0.0; 2];
        for (ch, output) in out.iter_mut().enumerate().take(self.channels) {
            *output = if self.output_active {
                let scale = self.transition_remaining as f32 / self.transition_frames as f32;
                transformed[ch] + self.transition_offset[ch] * scale
            } else {
                direct[ch]
            };
            self.previous_output[ch] = *output;
        }
        self.transition_remaining = self.transition_remaining.saturating_sub(1);
        self.weight[write] = 0.0;
        self.noise_weight[write] = 0.0;
        self.noise_weight_squared[write] = 0.0;
        self.cursor = self.cursor.wrapping_add(1);
        out
    }

    fn place_voiced_grains(&mut self, t: u64, ratio: f32) {
        let len = self.weight.len();
        let period = self.last_period;
        let p = (period.round() as usize).clamp(2, self.max_period);
        // As the pitch goes down, synthesis epochs spread apart. Widen each
        // grain to cover the gap rather than dropping entire spans of speech.
        // The ratio is clamped by the public parameter to 0.5..=2.0.
        let radius = ((p as f32 / (2.0 * ratio.min(1.0))).ceil() as usize).clamp(1, p);
        if self.voiced_window_radius != radius {
            self.voiced_window_radius = radius;
            for (offset, value) in self.voiced_window[..=2 * radius].iter_mut().enumerate() {
                *value = hann(offset, radius);
            }
        }
        if self.next_center < t as f64 {
            self.next_center = t.saturating_add(radius as u64) as f64;
        }
        // Cap the callback work even if the absolute float timeline loses
        // precision during an extremely long-running stream.
        for _ in 0..4 {
            if self.next_center - radius as f64 > t as f64 {
                break;
            }
            let center = self.next_center.round() as u64;
            let target = center.saturating_sub(self.latency as u64);
            // Align the centre to a repeating waveform landmark. Search a
            // full period, using the first channel as the timing reference.
            let half = p / 2;
            let lo = target.saturating_sub(half as u64);
            let hi = target
                .saturating_add(half as u64)
                .min(t.saturating_sub(p as u64));
            let mut epoch = lo;
            let mut peak = f32::NEG_INFINITY;
            for position in lo..=hi {
                let value = self.input[0][position as usize % len];
                // Pick the strongest initial landmark without assuming
                // positive polarity; subsequent grains keep that sign.
                // Inverting a channel must not change its epoch times.
                let score = if self.polarity == 0.0 {
                    value.abs()
                } else {
                    value * self.polarity
                };
                if score > peak {
                    peak = score;
                    epoch = position;
                }
            }
            if self.polarity == 0.0 && peak > 1.0e-8 {
                self.polarity = self.input[0][epoch as usize % len].signum();
            }
            let start = center.saturating_sub(radius as u64);
            // A window around a positive-going epoch has a non-zero
            // average even when the input is DC-free. Repeating those
            // windows creates a large DC bias. Remove the window-weighted
            // mean independently per channel before overlap-add.
            let mut means = [0.0_f64; 2];
            let mut total_weight = 0.0_f64;
            let (margin_before, margin_after) = if self.formant_ratio == 1.0 {
                (0, 0)
            } else {
                (RESAMPLER_MARGIN_BEFORE, RESAMPLER_MARGIN_AFTER)
            };
            let oldest = i128::from(t.saturating_sub((len - 1) as u64));
            for offset in 0..=2 * radius {
                self.grain_valid[offset] = false;
                let local = offset as f32 - radius as f32;
                let scaled = (local * self.formant_ratio).floor() as i128;
                let mut source_epoch = i128::from(epoch);
                let mut source = source_epoch + scaled;
                // A stretched grain may request future input. Reuse an
                // earlier period of the voiced signal instead of reading
                // unwritten samples or leaving a hole. The loop is fixed;
                // voicing mistakes may still affect transient audio.
                for _ in 0..4 {
                    if source + margin_after <= i128::from(t) {
                        break;
                    }
                    source_epoch -= p as i128;
                    source -= p as i128;
                }
                if source - margin_before < oldest || source + margin_after > i128::from(t) {
                    continue;
                }
                self.grain_valid[offset] = true;
                let window = self.voiced_window[offset];
                total_weight += f64::from(window);
                for (ch, mean) in means.iter_mut().enumerate().take(self.channels) {
                    let sample = if self.formant_ratio == 1.0 {
                        self.input[ch][source as usize % len]
                    } else {
                        self.resampler.sample(
                            &self.input[ch],
                            source_epoch.rem_euclid(len as i128) as usize,
                            local,
                            self.formant_ratio,
                        )
                    };
                    self.grain[ch][offset] = sample;
                    *mean += f64::from(sample) * f64::from(window);
                }
            }
            if total_weight > 0.0 {
                for mean in &mut means {
                    *mean /= total_weight;
                }
            }
            for offset in 0..=2 * radius {
                if !self.grain_valid[offset] {
                    continue;
                }
                let out_time = start.saturating_add(offset as u64);
                let window = self.voiced_window[offset];
                let oi = out_time as usize % len;
                self.weight[oi] += window;
                for (ch, mean) in means.iter().enumerate().take(self.channels) {
                    self.sum[ch][oi] += (self.grain[ch][offset] - *mean as f32) * window;
                }
            }
            self.next_center += (period / ratio) as f64;
        }
    }

    /// Unvoiced grains at the analysis spacing, neither repeated nor dropped
    /// and not snapped to peaks. Only the formant ratio changes their content.
    fn place_noise_grains(&mut self, t: u64) {
        let len = self.weight.len();
        let hop = self.noise_hop;
        if self.next_noise_center < t {
            self.next_noise_center = t.saturating_add(hop as u64);
        }
        let (margin_before, margin_after) = if self.formant_ratio == 1.0 {
            (0, 0)
        } else {
            (RESAMPLER_MARGIN_BEFORE, RESAMPLER_MARGIN_AFTER)
        };
        let oldest = i128::from(t.saturating_sub((len - 1) as u64));
        let max_jitter =
            hop as f32 * (NOISE_JITTER_PER_RATIO * (self.formant_ratio - 1.0).abs()).min(1.0);
        for _ in 0..4 {
            if self.next_noise_center - hop as u64 > t {
                break;
            }
            let center = self.next_noise_center;
            self.noise_random = self
                .noise_random
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            let jitter = (max_jitter * (self.noise_random >> 8) as f32 / (1 << 24) as f32) as u64;
            // Earlier source only: the latency bounds how far ahead grains read.
            let epoch = center.saturating_sub(self.latency as u64 + jitter);
            let start = center - hop as u64;
            for offset in 0..=2 * hop {
                self.grain_valid[offset] = false;
                let local = offset as f32 - hop as f32;
                let source = i128::from(epoch) + (local * self.formant_ratio).floor() as i128;
                if start + (offset as u64) < t
                    || source - margin_before < oldest
                    || source + margin_after > i128::from(t)
                {
                    continue;
                }
                self.grain_valid[offset] = true;
                for ch in 0..self.channels {
                    self.grain[ch][offset] = if self.formant_ratio == 1.0 {
                        self.input[ch][source as usize % len]
                    } else {
                        self.resampler.sample(
                            &self.input[ch],
                            epoch as usize % len,
                            local,
                            self.formant_ratio,
                        )
                    };
                }
            }
            // Neighbouring grains are identical at formant 0 (they must add
            // in amplitude) and uncorrelated once resampling offsets them
            // (they must add in power). Measure the correlation over the
            // overlap, weighted by both windows so identical inputs give 1.
            let mut correlation = [1.0_f32; 2];
            for (ch, rho) in correlation.iter_mut().enumerate().take(self.channels) {
                let (mut cross, mut existing, mut incoming) = (0.0_f64, 0.0_f64, 0.0_f64);
                for offset in 0..=2 * hop {
                    let oi = (start + offset as u64) as usize % len;
                    let previous_weight = self.noise_weight[oi];
                    if !self.grain_valid[offset] || previous_weight <= 0.0 {
                        continue;
                    }
                    let window = self.noise_window[offset];
                    let a = f64::from(self.noise_sum[ch][oi]);
                    let b = f64::from(self.grain[ch][offset] * window);
                    let (w1, w2) = (f64::from(previous_weight), f64::from(window));
                    cross += a * b * w1 * w2;
                    existing += a * a * w2 * w2;
                    incoming += b * b * w1 * w1;
                }
                if existing * incoming > 1.0e-30 {
                    *rho = (cross / (existing * incoming).sqrt()).clamp(0.0, 1.0) as f32;
                }
            }
            for offset in 0..=2 * hop {
                if !self.grain_valid[offset] {
                    continue;
                }
                let oi = (start + offset as u64) as usize % len;
                let window = self.noise_window[offset];
                let previous_weight = self.noise_weight[oi];
                self.noise_weight[oi] += window;
                self.noise_weight_squared[oi] += window * window;
                for (ch, &rho) in correlation.iter().enumerate().take(self.channels) {
                    self.noise_cross[ch][oi] += 2.0 * rho * previous_weight * window;
                    self.noise_sum[ch][oi] += self.grain[ch][offset] * window;
                }
            }
            self.next_noise_center += hop as u64;
        }
    }

    fn track_voiced_level(&mut self, ch: usize, dry: f32, processed: f32) {
        let squared = |x: f32| if x.abs() >= 1.0e-15 { x * x } else { 0.0 };
        let input_power =
            self.input_power[ch] + self.power_step * (squared(dry) - self.input_power[ch]);
        let output_power =
            self.output_power[ch] + self.power_step * (squared(processed) - self.output_power[ch]);
        self.input_power[ch] = if input_power >= 1.0e-16 {
            input_power
        } else {
            0.0
        };
        self.output_power[ch] = if output_power >= 1.0e-16 {
            output_power
        } else {
            0.0
        };
    }

    // Limit gain and ramp it slowly: a weak grain must not amplify without
    // bound or pump at the pitch frequency.
    fn target_gain(&self, ch: usize) -> f32 {
        if self.input_power[ch] > 1.0e-10 && self.output_power[ch] > 1.0e-10 {
            (self.input_power[ch] / self.output_power[ch])
                .sqrt()
                .clamp(0.5, 8.0)
        } else {
            1.0
        }
    }
}

/// Hann window spanning `2 * half` frames; windows `half` frames apart sum to one.
fn hann(offset: usize, half: usize) -> f32 {
    0.5 - 0.5 * (PI * offset as f32 / half as f32).cos()
}

#[cfg(test)]
mod tests {
    use super::Psola;

    #[test]
    fn octave_up_does_not_introduce_large_dc_offset() {
        let mut psola = Psola::new(48_000.0, 1);
        let mut sum = 0.0_f64;
        let mut count = 0;
        for n in 0..48_000 {
            let input = 0.5 * (std::f32::consts::TAU * 200.0 * n as f32 / 48_000.0).sin();
            let output = psola.tick([input, 0.0], 240.0, 2.0, true)[0];
            if n >= 24_000 {
                sum += f64::from(output);
                count += 1;
            }
        }
        let dc = sum / f64::from(count);
        assert!(dc.abs() < 0.02, "octave-up DC offset: {dc}");
    }

    #[test]
    fn octave_down_does_not_create_long_silent_holes() {
        let mut psola = Psola::new(48_000.0, 1);
        let mut run = 0_usize;
        let mut longest = 0_usize;
        for n in 0..48_000 {
            let input = 0.5 * (std::f32::consts::TAU * 160.0 * n as f32 / 48_000.0).sin();
            let output = psola.tick([input, 0.0], 300.0, 0.5, true)[0];
            if n >= 24_000 {
                if output.abs() < 1.0e-6 {
                    run += 1;
                    longest = longest.max(run);
                } else {
                    run = 0;
                }
            }
        }
        assert!(longest < 100, "silent run {longest} frames");
    }

    #[test]
    fn very_large_timeline_does_not_stall_the_grain_loop() {
        let mut psola = Psola::new(48_000.0, 1);
        psola.cursor = 1_u64 << 60;
        psola.next_center = psola.cursor as f64;
        psola.next_noise_center = psola.cursor;
        for _ in 0..8 {
            assert!(psola.tick([0.0, 0.0], 2.0, 2.0, true)[0].is_finite());
            assert!(psola.tick([0.0, 0.0], 1.0, 2.0, true)[0].is_finite());
        }
    }

    #[test]
    fn unvoiced_input_at_neutral_formant_is_reconstructed_exactly() {
        let mut psola = Psola::new(48_000.0, 1);
        let mut state = 3_u32;
        let input: Vec<f32> = (0..24_000)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (f64::from(state) / f64::from(u32::MAX) - 0.5) as f32
            })
            .collect();
        let latency = psola.latency();
        let mut error = 0.0_f32;
        for (n, &x) in input.iter().enumerate() {
            let output = psola.tick([x, 0.0], 1.0, 0.7, true)[0];
            if n >= 2 * latency {
                error = error.max((output - input[n - latency]).abs());
            }
        }
        assert!(error < 1.0e-4, "noise path error {error}");
    }
}
