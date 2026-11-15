//! Streaming time-domain pitch-synchronous overlap-add.
//!
//! Grains are centred on maxima in a reference channel and overlap with Hann
//! windows. A shared epoch schedule preserves inter-channel timing. Storage is
//! fixed at construction and all indexing is relative to an absolute timeline.

use super::formant::FormantResampler;

use std::f32::consts::PI;

pub(super) struct Psola {
    input: [Vec<f32>; 2],
    sum: [Vec<f32>; 2],
    weight: Vec<f32>,
    cursor: u64,
    next_center: f64,
    latency: usize,
    max_period: usize,
    channels: usize,
    last_period: f32,
    default_period: f32,
    hangover_frames: usize,
    hangover_remaining: usize,
    output_active: bool,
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
        Self {
            input: [vec![0.0; size], vec![0.0; size]],
            sum: [vec![0.0; size], vec![0.0; size]],
            weight: vec![0.0; size],
            cursor: 0,
            next_center: 0.0,
            latency,
            max_period,
            channels: channels.clamp(1, 2),
            last_period: rate / 160.0,
            default_period: rate / 160.0,
            hangover_frames: (rate * 0.08).round() as usize,
            hangover_remaining: 0,
            output_active: false,
            release_remaining: (rate * 0.02).round() as usize,
            transition_frames: (rate * 0.008).round().max(1.0) as usize,
            transition_remaining: 0,
            transition_offset: [0.0; 2],
            previous_output: [0.0; 2],
            polarity: 0.0,
            formant_ratio: 1.0,
            resampler: FormantResampler::new(),
            grain: [vec![0.0; 2 * max_period + 1], vec![0.0; 2 * max_period + 1]],
            grain_valid: vec![false; 2 * max_period + 1],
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
        for channel in &mut self.input {
            channel.fill(0.0);
        }
        for channel in &mut self.sum {
            channel.fill(0.0);
        }
        self.weight.fill(0.0);
        self.cursor = 0;
        self.next_center = 0.0;
        self.last_period = self.default_period;
        self.hangover_remaining = 0;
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
        // period=1 means the latest analysis is unvoiced. Keep a valid pitch
        // briefly across consonants, then use the bounded 160 Hz fallback.
        if period >= 2.0 {
            self.last_period = period;
            self.hangover_remaining = self.hangover_frames;
        } else if self.hangover_remaining > 0 {
            self.hangover_remaining -= 1;
        } else {
            self.last_period = self.default_period;
        }
        let period = self.last_period;
        let p = (period.round() as usize).clamp(2, self.max_period);
        let ready = t >= self.latency as u64;
        // As the pitch goes down, synthesis epochs spread apart. Widen each
        // grain to cover the gap rather than dropping entire spans of speech.
        // The ratio is clamped by the public parameter to 0.5..=2.0.
        let radius = ((p as f32 / (2.0 * ratio.min(1.0))).ceil() as usize).clamp(1, p);
        // Keep synthesized history warm even when the controls are neutral.
        // The dry output below remains bit-exact in the settled neutral state.
        if ready {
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
                for offset in 0..=2 * radius {
                    self.grain_valid[offset] = false;
                    let local = offset as f32 - radius as f32;
                    let scaled = (local * self.formant_ratio).floor() as i128;
                    let mut source_epoch = i128::from(epoch);
                    let mut source = source_epoch + scaled;
                    let margin_before = if self.formant_ratio == 1.0 { 0 } else { 15 };
                    let margin_after = if self.formant_ratio == 1.0 { 0 } else { 16 };
                    let oldest = i128::from(t.saturating_sub((len - 1) as u64));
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
                    let window = 0.5 - 0.5 * (PI * offset as f32 / radius as f32).cos();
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
                    let window = 0.5 - 0.5 * (PI * offset as f32 / radius as f32).cos();
                    let oi = out_time as usize % len;
                    self.weight[oi] += window;
                    for (ch, mean) in means.iter().enumerate().take(self.channels) {
                        self.sum[ch][oi] += (self.grain[ch][offset] - *mean as f32) * window;
                    }
                }
                self.next_center += (period / ratio) as f64;
            }
        }
        let mut out = [0.0; 2];
        let mut direct = [0.0; 2];
        let mut transformed = [0.0; 2];
        for (ch, output) in out.iter_mut().enumerate().take(self.channels) {
            let dry = if t >= self.latency as u64 {
                self.input[ch][(t as usize - self.latency) % len]
            } else {
                0.0
            };
            let processed = self.sum[ch][write] / self.weight[write].max(1.0);
            let dry_squared = if dry.abs() >= 1.0e-15 { dry * dry } else { 0.0 };
            let processed_squared = if processed.abs() >= 1.0e-15 {
                processed * processed
            } else {
                0.0
            };
            let input_power =
                self.input_power[ch] + self.power_step * (dry_squared - self.input_power[ch]);
            let output_power = self.output_power[ch]
                + self.power_step * (processed_squared - self.output_power[ch]);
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
            // Limit gain and ramp it slowly: a weak grain must not amplify
            // without bound or pump at the pitch frequency.
            let target = if self.input_power[ch] > 1.0e-10 && self.output_power[ch] > 1.0e-10 {
                (self.input_power[ch] / self.output_power[ch])
                    .sqrt()
                    .clamp(0.5, 8.0)
            } else {
                1.0
            };
            self.compensation[ch] += self.gain_step * (target - self.compensation[ch]);
            direct[ch] = dry;
            transformed[ch] = processed * self.compensation[ch];
            *output = transformed[ch];
            self.sum[ch][write] = 0.0;
        }
        let entering = active && !self.output_active;
        if active {
            self.output_active = true;
            self.release_remaining = self.hangover_frames / 4;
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
        self.cursor = self.cursor.wrapping_add(1);
        out
    }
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
        for _ in 0..8 {
            assert!(psola.tick([0.0, 0.0], 2.0, 2.0, true)[0].is_finite());
        }
    }
}
