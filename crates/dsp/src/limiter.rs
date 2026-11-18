//! Look-ahead brickwall peak limiter.
//!
//! # Design
//! Input frames enter a delay line of `lookahead` frames (`L`), so the output at
//! time `n` is the input of time `n - L` times a gain computed from the input
//! samples up to time `n`. Per frame:
//!
//! 1. The stereo-linked peak (larger magnitude of the channels) feeds a sliding
//!    window maximum over the last `L + 1` frames ([`SlidingMax`], a monotonic
//!    deque in a fixed ring).
//! 2. The required gain `M[t] = min(1, ceiling / window_peak)` is therefore
//!    already low `L` frames before the peak leaves the delay line (look-ahead
//!    and hold in one).
//! 3. Release: `M'[t]` follows `M[t]` down instantly and recovers towards 1
//!    exponentially with `release_ms` (computed on the deficit `1 - M'`). `M' <= M` always holds.
//! 4. Attack smoothing: the applied gain is the average of the last `L + 1`
//!    values of `M'` ([`BoxAverage`]), so the gain falls linearly and lands
//!    exactly on its target when the peak reaches the output.
//!
//! # Guarantee
//! For the sample leaving the delay line at time `n` (input index `j = n - L`),
//! every `M[t]` with `t` in `j..=j + L` includes the peak of `j` in its window,
//! so each is `<= ceiling / |x[j]|`; the average of values that are all that
//! small is as well. Hence `|output| <= ceiling` for **sample peaks**
//! (inter-sample / true peaks of the reconstructed waveform can still exceed
//! the ceiling by a fraction of a dB; leave headroom if that matters).
//! Two safety measures make the bound unconditional:
//!
//! - non-finite input counts as `0.0` and input is clamped to
//!   +/-[`INPUT_LIMIT`] (+60 dBFS) before limiting;
//! - a final hard clamp at the ceiling catches float rounding (about 1 ulp) and
//!   the few frames after the ceiling parameter is lowered, when the smoothing
//!   window still holds gains computed for the old ceiling.
//!
//! Below the ceiling the gain is exactly `1.0`, so the output is the input
//! delayed by [`Limiter::latency_frames`], bit for bit. The gain returns to
//! exactly `1.0` once the release is within [`UNITY_SNAP`] of unity.
//!
//! The look-ahead is fixed at construction ([`Limiter::with_lookahead_ms`]);
//! changing it changes the latency, so it is not a live parameter.

use crate::envelope::{TimeConstant, gain_to_reduction_db, one_pole};
use crate::param::{AtomicF32, FloatParam};
use crate::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use std::sync::Arc;

/// Lowest ceiling in dBFS.
pub const CEILING_MIN_DB: f32 = -12.0;
/// Default ceiling in dBFS.
pub const CEILING_DEFAULT_DB: f32 = -1.0;
/// Release range in milliseconds (`10..=500`).
pub const RELEASE_MIN_MS: f32 = 10.0;
/// Upper bound of the release in milliseconds.
pub const RELEASE_MAX_MS: f32 = 500.0;
/// Default release in milliseconds.
pub const RELEASE_DEFAULT_MS: f32 = 80.0;
/// Default look-ahead in milliseconds.
pub const LOOKAHEAD_DEFAULT_MS: f32 = 2.5;
/// Shortest accepted look-ahead in milliseconds.
pub const LOOKAHEAD_MIN_MS: f32 = 0.5;
/// Longest accepted look-ahead in milliseconds.
pub const LOOKAHEAD_MAX_MS: f32 = 10.0;
/// Input magnitude limit (linear, +60 dBFS) applied before limiting.
pub const INPUT_LIMIT: f32 = 1_000.0;
/// A release this close to unity gain snaps to exactly `1.0`.
pub const UNITY_SNAP: f32 = 1.0e-6;

const SAMPLE_RATE_DEFAULT_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;

/// Lock-free control and metering handle of a [`Limiter`].
///
/// Cloneable; all clones share the same values.
#[derive(Debug, Clone)]
pub struct LimiterParams {
    /// Output ceiling in dBFS (sample peak), `-12..=0`, default `-1`.
    pub ceiling_db: FloatParam,
    /// Time constant of the gain recovery, `10..=500` ms, default `80`.
    pub release_ms: FloatParam,
    gain_reduction_db: Arc<AtomicF32>,
}

impl LimiterParams {
    /// Creates the parameter set with the documented defaults. Allocates.
    pub fn new() -> Self {
        Self {
            ceiling_db: FloatParam::new(CEILING_DEFAULT_DB, CEILING_MIN_DB, 0.0),
            release_ms: FloatParam::new(RELEASE_DEFAULT_MS, RELEASE_MIN_MS, RELEASE_MAX_MS),
            gain_reduction_db: Arc::new(AtomicF32::new(0.0)),
        }
    }

    /// Gain reduction in dB (`>= 0`; 0 means the limiter is idle): the largest
    /// reduction applied during the last processed block.
    pub fn gain_reduction_db(&self) -> f32 {
        self.gain_reduction_db.load()
    }
}

impl Default for LimiterParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Sliding-window maximum over the last `window` values, `O(1)` amortised.
///
/// A monotonic deque (decreasing values) stored in a fixed ring; the window
/// length is the ring capacity, so pushing never allocates.
#[derive(Debug)]
struct SlidingMax {
    values: Vec<f32>,
    stamps: Vec<u64>,
    head: usize,
    len: usize,
    time: u64,
}

impl SlidingMax {
    fn new(window: usize) -> Self {
        let window = window.max(1);
        Self {
            values: vec![0.0; window],
            stamps: vec![0; window],
            head: 0,
            len: 0,
            time: 0,
        }
    }

    fn capacity(&self) -> usize {
        self.values.len()
    }

    /// Pushes a value and returns the maximum of the last `window` values.
    fn push(&mut self, value: f32) -> f32 {
        let capacity = self.capacity();
        self.time = self.time.wrapping_add(1);
        self.expire_old(capacity);
        self.drop_dominated(value, capacity);
        let tail = (self.head + self.len) % capacity;
        self.values[tail] = value;
        self.stamps[tail] = self.time;
        self.len += 1;
        self.values[self.head]
    }

    fn expire_old(&mut self, capacity: usize) {
        while self.len > 0 && self.stamps[self.head].wrapping_add(capacity as u64) <= self.time {
            self.head = (self.head + 1) % capacity;
            self.len -= 1;
        }
    }

    fn drop_dominated(&mut self, value: f32, capacity: usize) {
        while self.len > 0 {
            let back = (self.head + self.len - 1) % capacity;
            if self.values[back] > value {
                break;
            }
            self.len -= 1;
        }
    }

    fn reset(&mut self) {
        self.head = 0;
        self.len = 0;
        self.time = 0;
    }
}

/// Moving average over the last `len` values, kept as a running sum.
///
/// The sum is `f64`: every `f32` added or removed is exactly representable, so
/// the sum stays exact for the value ranges used here and an all-ones window
/// averages to exactly `1.0`.
#[derive(Debug)]
struct BoxAverage {
    ring: Vec<f32>,
    index: usize,
    sum: f64,
}

impl BoxAverage {
    /// A window of `len` values, all `1.0` (unity gain).
    fn new(len: usize) -> Self {
        let len = len.max(1);
        Self {
            ring: vec![1.0; len],
            index: 0,
            sum: len as f64,
        }
    }

    fn push(&mut self, value: f32) -> f32 {
        let len = self.ring.len();
        if let Some(slot) = self.ring.get_mut(self.index) {
            self.sum += f64::from(value) - f64::from(*slot);
            *slot = value;
        }
        self.index = (self.index + 1) % len;
        ((self.sum / len as f64) as f32).min(1.0)
    }

    fn reset(&mut self) {
        self.ring.fill(1.0);
        self.index = 0;
        self.sum = self.ring.len() as f64;
    }
}

/// Look-ahead brickwall peak limiter. See the module documentation.
///
/// Stereo-linked, works on 1 or 2 channels at any block size.
#[derive(Debug)]
pub struct Limiter {
    params: LimiterParams,
    lookahead_ms: f32,
    sample_rate: f32,
    release: TimeConstant,
    ceiling_db_applied: f32,
    ceiling_linear: f32,
    delay_lines: [Vec<f32>; MAX_CHANNELS],
    delay_index: usize,
    peak_window: SlidingMax,
    gain_average: BoxAverage,
    released_deficit: f32,
}

impl Limiter {
    /// Creates a limiter with default parameters and [`LOOKAHEAD_DEFAULT_MS`]
    /// of look-ahead, prepared for 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_lookahead_ms(LOOKAHEAD_DEFAULT_MS)
    }

    /// Creates a limiter with `lookahead_ms` of look-ahead (clamped to
    /// `0.5..=10` ms). The look-ahead is the latency of the processor.
    pub fn with_lookahead_ms(lookahead_ms: f32) -> Self {
        Self::with_params(LimiterParams::new(), lookahead_ms)
    }

    /// Creates a limiter controlled by an existing parameter set.
    pub fn with_params(params: LimiterParams, lookahead_ms: f32) -> Self {
        let lookahead_ms = lookahead_ms.clamp(LOOKAHEAD_MIN_MS, LOOKAHEAD_MAX_MS);
        let frames = lookahead_frames(lookahead_ms, SAMPLE_RATE_DEFAULT_HZ);
        let ceiling_db = params.ceiling_db.get();
        Self {
            release: TimeConstant::new(params.release_ms.get(), SAMPLE_RATE_DEFAULT_HZ),
            ceiling_db_applied: ceiling_db,
            ceiling_linear: crate::gain::db_to_linear(ceiling_db),
            delay_lines: [vec![0.0; frames], vec![0.0; frames]],
            delay_index: 0,
            peak_window: SlidingMax::new(frames + 1),
            gain_average: BoxAverage::new(frames + 1),
            released_deficit: 0.0,
            sample_rate: SAMPLE_RATE_DEFAULT_HZ,
            lookahead_ms,
            params,
        }
    }

    /// Handle to the parameters and the gain-reduction meter.
    pub fn params(&self) -> LimiterParams {
        self.params.clone()
    }

    /// Look-ahead in milliseconds (fixed at construction).
    pub fn lookahead_ms(&self) -> f32 {
        self.lookahead_ms
    }

    /// Reallocates the delay line and windows for `sample_rate`. Not real-time safe.
    fn resize_for(&mut self, sample_rate: f32) {
        let frames = lookahead_frames(self.lookahead_ms, sample_rate);
        self.sample_rate = sample_rate;
        self.delay_lines = [vec![0.0; frames], vec![0.0; frames]];
        self.peak_window = SlidingMax::new(frames + 1);
        self.gain_average = BoxAverage::new(frames + 1);
        self.release.set_sample_rate(sample_rate);
    }

    fn refresh_settings(&mut self) {
        self.release.set_time_ms(self.params.release_ms.get());
        let ceiling_db = self.params.ceiling_db.get();
        if ceiling_db != self.ceiling_db_applied {
            self.ceiling_db_applied = ceiling_db;
            self.ceiling_linear = crate::gain::db_to_linear(ceiling_db);
        }
    }

    /// Advances one frame: returns the delayed input frame and the gain to apply to it.
    fn step(&mut self, input: [f32; MAX_CHANNELS]) -> ([f32; MAX_CHANNELS], f32) {
        let input = input.map(sanitize_sample);
        let peak = input[0].abs().max(input[1].abs());
        let window_peak = self.peak_window.push(peak);
        let required = required_gain(window_peak, self.ceiling_linear);
        let released = self.advance_release(required);
        let gain = self.gain_average.push(released);
        (self.swap_delay(input), gain)
    }

    /// Release stage on the *deficit* `1 - gain`: it jumps up at once and decays
    /// exponentially. Working on the deficit keeps full float resolution near
    /// unity (a gain of `1 - 1e-4` would stall against the f32 grid).
    fn advance_release(&mut self, required_gain: f32) -> f32 {
        let required_deficit = 1.0 - required_gain;
        let deficit = if required_deficit > self.released_deficit {
            required_deficit
        } else {
            one_pole(
                self.released_deficit,
                required_deficit,
                self.release.coefficient(),
            )
        };
        self.released_deficit = if deficit < UNITY_SNAP { 0.0 } else { deficit };
        1.0 - self.released_deficit
    }

    fn swap_delay(&mut self, input: [f32; MAX_CHANNELS]) -> [f32; MAX_CHANNELS] {
        let mut delayed = [0.0; MAX_CHANNELS];
        let mut length = 1;
        for (channel, line) in self.delay_lines.iter_mut().enumerate() {
            length = line.len().max(1);
            if let Some(slot) = line.get_mut(self.delay_index) {
                delayed[channel] = *slot;
                *slot = input[channel];
            }
        }
        self.delay_index = (self.delay_index + 1) % length;
        delayed
    }
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new()
    }
}

/// Look-ahead in whole frames (at least one).
fn lookahead_frames(lookahead_ms: f32, sample_rate: f32) -> usize {
    ((lookahead_ms * sample_rate / MILLISECONDS_PER_SECOND).round() as usize).max(1)
}

/// Non-finite input becomes silence; magnitude is limited to [`INPUT_LIMIT`].
#[inline]
fn sanitize_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-INPUT_LIMIT, INPUT_LIMIT)
    } else {
        0.0
    }
}

/// Gain that brings `peak` down to `ceiling`; exactly `1.0` when it fits.
#[inline]
fn required_gain(peak: f32, ceiling: f32) -> f32 {
    if peak <= ceiling { 1.0 } else { ceiling / peak }
}

/// Final safety clamp; written with `max`/`min` so it can never panic.
#[inline]
fn limit_to_ceiling(sample: f32, ceiling: f32) -> f32 {
    sample.max(-ceiling).min(ceiling)
}

impl Processor for Limiter {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.resize_for(spec.sample_rate);
        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.refresh_settings();
        let ceiling = self.ceiling_linear;
        let (left, right) = buffer.split_stereo_mut();
        let mut lowest_gain = 1.0_f32;
        for (index, left_sample) in left.iter_mut().enumerate() {
            let right_input = right.get(index).copied().unwrap_or(0.0);
            let (delayed, gain) = self.step([*left_sample, right_input]);
            lowest_gain = lowest_gain.min(gain);
            *left_sample = limit_to_ceiling(delayed[0] * gain, ceiling);
            if let Some(right_sample) = right.get_mut(index) {
                *right_sample = limit_to_ceiling(delayed[1] * gain, ceiling);
            }
        }
        self.params
            .gain_reduction_db
            .store(gain_to_reduction_db(lowest_gain));
    }

    fn reset(&mut self) {
        for line in &mut self.delay_lines {
            line.fill(0.0);
        }
        self.delay_index = 0;
        self.peak_window.reset();
        self.gain_average.reset();
        self.released_deficit = 0.0;
        self.params.gain_reduction_db.store(0.0);
    }

    fn latency_frames(&self) -> usize {
        self.delay_lines.first().map_or(0, Vec::len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::test_support::{
        MAX_BLOCK_FRAMES, Noise, SAMPLE_RATE, max_difference, run_blocks, sine, spec,
    };
    use crate::gain::{db_to_linear, linear_to_db};

    const BLOCK: usize = 480;
    const ONE_SECOND: usize = SAMPLE_RATE as usize;
    const LATENCY_48K: usize = 120;
    /// Float slack on the ceiling: a couple of ulps.
    const CEILING_SLACK: f32 = 1.0 + 4.0e-7;

    fn limiter(channels: usize) -> Limiter {
        let mut limiter = Limiter::new();
        limiter.prepare(&spec(channels, SAMPLE_RATE));
        limiter
    }

    fn mono(samples: Vec<f32>) -> Vec<Vec<f32>> {
        vec![samples]
    }

    fn ceiling() -> f32 {
        db_to_linear(CEILING_DEFAULT_DB)
    }

    fn square(frames: usize, amplitude: f32, half_period: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| {
                if (n / half_period).is_multiple_of(2) {
                    amplitude
                } else {
                    -amplitude
                }
            })
            .collect()
    }

    fn impulses(frames: usize, amplitude: f32, spacing: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| if n % spacing == 0 { amplitude } else { 0.0 })
            .collect()
    }

    fn noise_bursts(frames: usize, amplitude: f32, seed: u32) -> Vec<f32> {
        let mut noise = Noise::new(seed);
        (0..frames)
            .map(|n| {
                let loud = (n / 777) % 3 == 0;
                noise.next_unit() * if loud { amplitude } else { amplitude * 0.01 }
            })
            .collect()
    }

    fn adversarial_inputs() -> Vec<Vec<f32>> {
        let frames = ONE_SECOND / 2;
        vec![
            square(frames, 1.0, 1),
            square(frames, 1.0, 37),
            square(frames, 4.0, 240),
            impulses(frames, db_to_linear(12.0), 211),
            impulses(frames, db_to_linear(12.0), 1),
            noise_bursts(frames, 1.0, 1),
            noise_bursts(frames, 8.0, 2),
            sine(frames, 3.0, 997.0, SAMPLE_RATE),
        ]
    }

    #[test]
    fn defaults_latency_and_ranges() {
        let params = LimiterParams::new();
        assert_eq!(params.ceiling_db.get(), -1.0);
        assert_eq!(params.release_ms.get(), 80.0);
        params.ceiling_db.set(5.0);
        params.release_ms.set(1.0);
        assert_eq!(params.ceiling_db.get(), 0.0);
        assert_eq!(params.release_ms.get(), 10.0);
        params.ceiling_db.set(-50.0);
        assert_eq!(params.ceiling_db.get(), -12.0);
        assert_eq!(limiter(1).latency_frames(), LATENCY_48K);
        assert_eq!(limiter(2).latency_frames(), LATENCY_48K);
    }

    #[test]
    fn latency_follows_lookahead_and_sample_rate() {
        let mut limiter = Limiter::with_lookahead_ms(3.0);
        assert_eq!(limiter.lookahead_ms(), 3.0);
        limiter.prepare(&spec(1, 96_000.0));
        assert_eq!(limiter.latency_frames(), 288);
        limiter.prepare(&spec(1, 44_100.0));
        assert_eq!(limiter.latency_frames(), 132);
        assert_eq!(
            Limiter::with_lookahead_ms(100.0).lookahead_ms(),
            LOOKAHEAD_MAX_MS
        );
        assert_eq!(
            Limiter::with_lookahead_ms(0.0).lookahead_ms(),
            LOOKAHEAD_MIN_MS
        );
    }

    #[test]
    fn sliding_max_matches_a_brute_force_window() {
        let window = 9;
        let mut sliding = SlidingMax::new(window);
        let mut noise = Noise::new(4);
        let values: Vec<f32> = (0..2_000).map(|_| noise.next_unit().abs()).collect();
        for (index, &value) in values.iter().enumerate() {
            let start = (index + 1).saturating_sub(window);
            let expected = values[start..=index].iter().copied().fold(0.0, f32::max);
            assert_eq!(sliding.push(value), expected, "index {index}");
        }
    }

    #[test]
    fn ceiling_is_never_exceeded_for_adversarial_inputs() {
        for ceiling_db in [-12.0, -1.0, 0.0] {
            let limit = db_to_linear(ceiling_db);
            for input in adversarial_inputs() {
                for channels in [1, 2] {
                    let mut limiter = limiter(channels);
                    limiter.params().ceiling_db.set(ceiling_db);
                    let stereo: Vec<Vec<f32>> = (0..channels)
                        .map(|channel| {
                            input
                                .iter()
                                .map(|s| if channel == 1 { -s * 0.5 } else { *s })
                                .collect()
                        })
                        .collect();
                    let output = run_blocks(&mut limiter, &stereo, BLOCK);
                    let peak = output.iter().flatten().fold(0.0_f32, |m, s| m.max(s.abs()));
                    assert!(peak <= limit * CEILING_SLACK, "{peak} > {limit}");
                    assert!(output.iter().flatten().all(|s| s.is_finite()));
                }
            }
        }
    }

    #[test]
    fn ceiling_holds_at_other_sample_rates_and_block_sizes() {
        let limit = ceiling();
        for sample_rate in [44_100.0, 96_000.0] {
            for block in [1, 7, 64, 480] {
                let mut limiter = Limiter::new();
                limiter.prepare(&spec(2, sample_rate));
                let input = noise_bursts(sample_rate as usize / 4, 6.0, 9);
                let output = run_blocks(&mut limiter, &[input.clone(), input], block);
                let peak = output.iter().flatten().fold(0.0_f32, |m, s| m.max(s.abs()));
                assert!(peak <= limit * CEILING_SLACK);
            }
        }
    }

    #[test]
    fn gain_computation_alone_respects_the_ceiling() {
        // Without the final safety clamp: delayed input times the computed gain.
        let mut limiter = limiter(2);
        let limit = ceiling();
        for input in adversarial_inputs() {
            limiter.reset();
            for &sample in &input {
                let (delayed, gain) = limiter.step([sample, -0.7 * sample]);
                for value in delayed {
                    assert!((value * gain).abs() <= limit * CEILING_SLACK);
                }
            }
        }
    }

    #[test]
    fn non_finite_and_huge_input_stays_below_the_ceiling() {
        let mut limiter = limiter(1);
        let input = mono(
            [
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::MAX,
                -f32::MAX,
                1.0e30,
                0.5,
            ]
            .into_iter()
            .cycle()
            .take(4_800)
            .collect(),
        );
        let output = run_blocks(&mut limiter, &input, BLOCK);
        assert!(
            output[0]
                .iter()
                .all(|s| s.is_finite() && s.abs() <= ceiling() * CEILING_SLACK)
        );
    }

    #[test]
    fn impulse_is_scaled_to_exactly_the_ceiling_without_clipping() {
        let mut limiter = limiter(1);
        let mut input = vec![0.0; 2_000];
        input[500] = 4.0;
        let output = run_blocks(&mut limiter, &mono(input), BLOCK);
        let peak_index = 500 + LATENCY_48K;
        assert!((output[0][peak_index] - ceiling()).abs() < 1.0e-6);
        assert!(limiter.params().gain_reduction_db() >= 0.0);
        // The gain ramps down before the peak (no abrupt step).
        assert!(output[0][..peak_index].iter().all(|s| *s == 0.0));
    }

    #[test]
    fn below_the_ceiling_output_is_the_input_delayed_bit_exact() {
        for channels in [1, 2] {
            let mut limiter = limiter(channels);
            let mut noise = Noise::new(13);
            let input: Vec<Vec<f32>> = (0..channels)
                .map(|_| noise.samples(ONE_SECOND / 2, 0.85))
                .collect();
            let output = run_blocks(&mut limiter, &input, BLOCK);
            for (out, inp) in output.iter().zip(&input) {
                assert!(out[..LATENCY_48K].iter().all(|s| *s == 0.0));
                assert!(
                    out[LATENCY_48K..]
                        .iter()
                        .zip(inp.iter())
                        .all(|(a, b)| a.to_bits() == b.to_bits())
                );
            }
            assert_eq!(limiter.params().gain_reduction_db(), 0.0);
        }
    }

    #[test]
    fn steady_overload_reports_the_applied_gain_reduction() {
        let mut limiter = limiter(1);
        let input = mono(vec![2.0; ONE_SECOND / 2]);
        let output = run_blocks(&mut limiter, &input, BLOCK);
        let expected = linear_to_db(2.0 / ceiling());
        assert!((limiter.params().gain_reduction_db() - expected).abs() < 0.01);
        let last = *output[0].last().expect("output is not empty");
        assert!((last - ceiling()).abs() < 1.0e-5);
        let applied = linear_to_db(2.0 / last);
        assert!((applied - limiter.params().gain_reduction_db()).abs() < 0.01);
    }

    #[test]
    fn idle_limiter_reports_zero_reduction() {
        let mut limiter = limiter(1);
        run_blocks(&mut limiter, &mono(vec![0.1; 4_800]), BLOCK);
        assert_eq!(limiter.params().gain_reduction_db(), 0.0);
    }

    #[test]
    fn gain_recovers_with_the_release_time_constant() {
        let mut limiter = limiter(1);
        let release_frames = (limiter.params().release_ms.get() * 48.0) as usize;
        let impulse_at = 1_000;
        for n in 0..impulse_at + LATENCY_48K + release_frames + 1 {
            let sample = if n == impulse_at { 4.0 } else { 0.0 };
            let (_, gain) = limiter.step([sample, 0.0]);
            if n == impulse_at + LATENCY_48K {
                let target = ceiling() / 4.0;
                assert!((gain - target).abs() < 1.0e-5, "attack ends on the target");
            }
            if n == impulse_at + LATENCY_48K + release_frames {
                // 63 % of the way back to unity, give or take the window smear.
                assert!(gain > 0.69 && gain < 0.74, "gain {gain}");
            }
        }
    }

    #[test]
    fn gain_returns_to_exactly_unity() {
        let mut limiter = limiter(1);
        let mut input = vec![0.0; 3 * ONE_SECOND];
        input[100] = 8.0;
        let output = run_blocks(&mut limiter, &mono(input), BLOCK);
        assert_eq!(limiter.released_deficit, 0.0);
        assert_eq!(limiter.params().gain_reduction_db(), 0.0);
        assert_eq!(output[0].last().copied(), Some(0.0));
    }

    #[test]
    fn stereo_channels_share_one_gain() {
        let mut limiter = limiter(2);
        let loud = sine(ONE_SECOND / 4, 2.0, 300.0, SAMPLE_RATE);
        let quiet: Vec<f32> = loud.iter().map(|s| s * 0.01).collect();
        let output = run_blocks(&mut limiter, &[loud.clone(), quiet.clone()], BLOCK);
        let settled = ONE_SECOND / 8;
        for index in (settled..ONE_SECOND / 4).step_by(53) {
            let source = index - LATENCY_48K;
            if loud[source].abs() > 0.5 {
                let left_gain = output[0][index] / loud[source];
                let right_gain = output[1][index] / quiet[source];
                assert!((left_gain - right_gain).abs() < 1.0e-5);
            }
        }
    }

    #[test]
    fn mono_and_stereo_produce_the_same_channel_output() {
        let input = noise_bursts(ONE_SECOND / 4, 3.0, 17);
        let mono_out = run_blocks(&mut limiter(1), &mono(input.clone()), BLOCK);
        let stereo_out = run_blocks(&mut limiter(2), &[input.clone(), input], BLOCK);
        assert_eq!(mono_out[0], stereo_out[0]);
        assert_eq!(stereo_out[0], stereo_out[1]);
    }

    #[test]
    fn output_is_independent_of_block_size() {
        let input = mono(noise_bursts(ONE_SECOND / 2, 5.0, 23));
        let reference = run_blocks(&mut limiter(1), &input, MAX_BLOCK_FRAMES);
        for block in [1, 7, 64, 480] {
            let output = run_blocks(&mut limiter(1), &input, block);
            assert!(
                max_difference(&reference[0], &output[0]) < 1.0e-6,
                "block {block}"
            );
        }
    }

    #[test]
    fn long_silence_leaves_no_denormal_state() {
        let mut limiter = limiter(2);
        let burst = noise_bursts(ONE_SECOND / 4, 9.0, 31);
        run_blocks(&mut limiter, &[burst.clone(), burst], BLOCK);
        let silence = vec![vec![0.0; BLOCK]; 2];
        // The first block flushes the burst still sitting in the delay line.
        run_blocks(&mut limiter, &silence, BLOCK);
        for _ in 0..(5 * ONE_SECOND / BLOCK) {
            let output = run_blocks(&mut limiter, &silence, BLOCK);
            assert!(output.iter().flatten().all(|s| *s == 0.0));
        }
        assert_eq!(limiter.released_deficit, 0.0);
        assert!(limiter.delay_lines.iter().flatten().all(|s| *s == 0.0));
    }

    #[test]
    fn reset_clears_delay_line_and_gain() {
        let mut limiter = limiter(1);
        run_blocks(&mut limiter, &mono(vec![4.0; 2_000]), BLOCK);
        assert!(limiter.params().gain_reduction_db() > 0.0);
        limiter.reset();
        assert_eq!(limiter.params().gain_reduction_db(), 0.0);
        let quiet = mono(vec![0.25; 1_000]);
        let output = run_blocks(&mut limiter, &quiet, BLOCK);
        assert!(output[0][..LATENCY_48K].iter().all(|s| *s == 0.0));
        assert!(output[0][LATENCY_48K..].iter().all(|s| *s == 0.25));
    }

    #[test]
    fn lowering_the_ceiling_takes_effect_and_is_still_respected() {
        let mut limiter = limiter(1);
        let tone = mono(sine(ONE_SECOND / 2, 0.9, 440.0, SAMPLE_RATE));
        run_blocks(&mut limiter, &tone, BLOCK);
        limiter.params().ceiling_db.set(-12.0);
        let output = run_blocks(&mut limiter, &tone, BLOCK);
        let peak = output[0].iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!(peak <= db_to_linear(-12.0) * CEILING_SLACK);
        assert!(limiter.params().gain_reduction_db() > 6.0);
    }
}
