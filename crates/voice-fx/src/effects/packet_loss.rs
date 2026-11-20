//! VoIP / Wi-Fi packet loss and buffer freeze effect.
//!
//! [`PacketLoss`] simulates poor network conditions (Discord / VoIP packet
//! drops and jitter buffer underruns). Audio is segmented into packets of
//! `chunk_ms` milliseconds (`20.0..=120.0`). At each packet boundary, a
//! deterministic `xorshift64` PRNG decides whether the packet arrives intact
//! or is lost (`drop_rate`):
//!
//! * **Drop (silence):** the packet drops out to silence with 2 ms anti-click
//!   ramps at the boundaries.
//! * **Freeze / stutter (`freeze_chance`):** the jitter buffer repeats the last
//!   captured good chunk in a loop with 2 ms boundary crossfades, creating the
//!   classic robotic Discord/Wi-Fi lag stutter.
//!
//! # Signal flow
//!
//! ```text
//! input ─┬──────────────────────────────────────────────────────┬─► (mix) ─► output
//!        ├─► [rolling chunk capture] ──┐                        │
//!        └─► [pass / drop / freeze] ◄──┴─► [2 ms anti-click] ───┘
//! ```
//!
//! * **Latency:** `0` frames.
//! * **Silence guarantee:** silence in always yields silence out (a frozen
//!   chunk of silence is still silence).
//! * **Bypass:** when `mix == 0.0` and no ramp is active, the buffer is left
//!   untouched (bit-exact bypass).

use fs_dsp::param::FloatParam;
use fs_dsp::processor::{AudioBuffer, MAX_CHANNELS, ProcessSpec, Processor};
use fs_dsp::smoothing::SmoothedValue;

/// Minimum packet drop probability (`0.0` = no packet loss).
pub const DROP_RATE_MIN: f32 = 0.0;
/// Maximum packet drop probability (`1.0` = every packet lost/frozen).
pub const DROP_RATE_MAX: f32 = 1.0;
/// Default packet drop probability.
pub const DROP_RATE_DEFAULT: f32 = 0.45;

/// Shortest packet chunk length, in milliseconds.
pub const CHUNK_MIN_MS: f32 = 20.0;
/// Longest packet chunk length, in milliseconds.
pub const CHUNK_MAX_MS: f32 = 120.0;
/// Default packet chunk length, in milliseconds.
pub const CHUNK_DEFAULT_MS: f32 = 50.0;

/// Minimum probability that a lost packet freezes/repeats the previous chunk (`0.0` = always mute).
pub const FREEZE_CHANCE_MIN: f32 = 0.0;
/// Maximum probability that a lost packet freezes/repeats the previous chunk (`1.0` = always freeze).
pub const FREEZE_CHANCE_MAX: f32 = 1.0;
/// Default freeze probability on lost packets.
pub const FREEZE_CHANCE_DEFAULT: f32 = 0.6;

/// Default dry/wet mix (`0.0` = dry, `1.0` = full packet loss).
pub const DEFAULT_MIX: f32 = 1.0;

/// Time parameter changes take to glide to their targets, in seconds.
pub const SMOOTHING_SECONDS: f32 = 0.020;

const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
const MILLISECONDS_PER_SECOND: f32 = 1_000.0;
const FADE_MS: f32 = 2.0;
const DENORMAL_FLOOR: f32 = 1.0e-20;
const INPUT_LIMIT: f32 = 1_000.0;
const PRNG_SEED: u64 = 0xD15C_02D0_FA11_CAFE;

/// Lock-free parameters for [`PacketLoss`]. Cloneable for the control thread.
#[derive(Debug, Clone)]
pub struct PacketLossParams {
    /// Probability of losing each packet (`0.0..=1.0`).
    pub drop_rate: FloatParam,
    /// Packet duration in milliseconds (`CHUNK_MIN_MS..=CHUNK_MAX_MS`).
    pub chunk_ms: FloatParam,
    /// Probability that a lost packet repeats the last good chunk instead of muting (`0.0..=1.0`).
    pub freeze_chance: FloatParam,
    /// Dry/wet blend (`0.0..=1.0`).
    pub mix: FloatParam,
}

impl PacketLossParams {
    /// Creates parameters with default values. Allocates.
    pub fn new() -> Self {
        Self {
            drop_rate: FloatParam::new(DROP_RATE_DEFAULT, DROP_RATE_MIN, DROP_RATE_MAX),
            chunk_ms: FloatParam::new(CHUNK_DEFAULT_MS, CHUNK_MIN_MS, CHUNK_MAX_MS),
            freeze_chance: FloatParam::new(
                FREEZE_CHANCE_DEFAULT,
                FREEZE_CHANCE_MIN,
                FREEZE_CHANCE_MAX,
            ),
            mix: FloatParam::new(DEFAULT_MIX, 0.0, 1.0),
        }
    }
}

impl Default for PacketLossParams {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy)]
struct XorShift64 {
    seed: u64,
    state: u64,
}

impl XorShift64 {
    fn new(seed: u64) -> Self {
        let non_zero = if seed == 0 { 1 } else { seed };
        Self {
            seed: non_zero,
            state: non_zero,
        }
    }

    fn reset(&mut self) {
        self.state = self.seed;
    }

    #[inline]
    fn next_unipolar(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        ((x >> 40) as f32) * (1.0 / 16_777_216.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PacketState {
    Normal,
    Dropped,
    Frozen,
}

#[inline]
fn flush_denormal(value: f32) -> f32 {
    if value.abs() < DENORMAL_FLOOR {
        0.0
    } else {
        value
    }
}

#[inline]
fn sanitize_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-INPUT_LIMIT, INPUT_LIMIT)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_sample_rate(sample_rate: f32) -> f32 {
    if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate
    } else {
        DEFAULT_SAMPLE_RATE_HZ
    }
}

#[inline]
fn max_chunk_frames_for(sample_rate: f32) -> usize {
    ((CHUNK_MAX_MS * sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize).max(4)
}

#[inline]
fn fade_frames_for(sample_rate: f32) -> usize {
    ((FADE_MS * sample_rate / MILLISECONDS_PER_SECOND).round() as usize).max(1)
}

/// VoIP packet loss and buffer freeze processor implementing [`Processor`].
///
/// Works on 1 or 2 channels at any block size with zero allocations on the
/// audio thread.
#[derive(Debug)]
pub struct PacketLoss {
    params: PacketLossParams,
    sample_rate: f32,
    history: [Vec<f32>; MAX_CHANNELS],
    frozen: [Vec<f32>; MAX_CHANNELS],
    max_chunk_frames: usize,
    history_write_pos: usize,
    frozen_len: usize,
    frozen_read_pos: usize,
    chunk_frames: usize,
    chunk_pos: usize,
    fade_frames: usize,
    fade_pos: usize,
    state: PacketState,
    prev_out: [f32; MAX_CHANNELS],
    transition_start: [f32; MAX_CHANNELS],
    gate_gain: f32,
    gate_step: f32,
    rng: XorShift64,
    drop_rate: SmoothedValue,
    chunk_ms: SmoothedValue,
    freeze_chance: SmoothedValue,
    mix: SmoothedValue,
}

impl PacketLoss {
    /// Creates a packet-loss processor with default parameters at 48 kHz. Allocates.
    pub fn new() -> Self {
        Self::with_params(PacketLossParams::new())
    }

    /// Creates a packet-loss processor controlled by `params`. Allocates.
    pub fn with_params(params: PacketLossParams) -> Self {
        let drop_rate = params.drop_rate.get();
        let chunk_ms = params.chunk_ms.get();
        let freeze_chance = params.freeze_chance.get();
        let mix = params.mix.get();
        let max_chunk_frames = max_chunk_frames_for(DEFAULT_SAMPLE_RATE_HZ);
        let fade_frames = fade_frames_for(DEFAULT_SAMPLE_RATE_HZ);
        let initial_chunk = ((chunk_ms * DEFAULT_SAMPLE_RATE_HZ / MILLISECONDS_PER_SECOND).round()
            as usize)
            .clamp(fade_frames * 2, max_chunk_frames);

        Self {
            params,
            sample_rate: DEFAULT_SAMPLE_RATE_HZ,
            history: [vec![0.0; max_chunk_frames], vec![0.0; max_chunk_frames]],
            frozen: [vec![0.0; max_chunk_frames], vec![0.0; max_chunk_frames]],
            max_chunk_frames,
            history_write_pos: 0,
            frozen_len: initial_chunk,
            frozen_read_pos: 0,
            chunk_frames: initial_chunk,
            chunk_pos: 0,
            fade_frames,
            fade_pos: fade_frames,
            state: PacketState::Normal,
            prev_out: [0.0; MAX_CHANNELS],
            transition_start: [0.0; MAX_CHANNELS],
            gate_gain: 1.0,
            gate_step: 1.0 / fade_frames as f32,
            rng: XorShift64::new(PRNG_SEED),
            drop_rate: SmoothedValue::new(drop_rate, SMOOTHING_SECONDS),
            chunk_ms: SmoothedValue::new(chunk_ms, SMOOTHING_SECONDS),
            freeze_chance: SmoothedValue::new(freeze_chance, SMOOTHING_SECONDS),
            mix: SmoothedValue::new(mix, SMOOTHING_SECONDS),
        }
    }

    /// Returns a clone of the parameter handle for the control thread.
    pub fn params(&self) -> PacketLossParams {
        self.params.clone()
    }

    fn follow_parameters(&mut self) {
        self.drop_rate.set_target(self.params.drop_rate.get());
        self.chunk_ms.set_target(self.params.chunk_ms.get());
        self.freeze_chance
            .set_target(self.params.freeze_chance.get());
        self.mix.set_target(self.params.mix.get());
    }

    #[inline]
    fn capture_frozen_chunk(&mut self, len: usize) {
        let clamped_len = len.clamp(1, self.max_chunk_frames);
        self.frozen_len = clamped_len;
        self.frozen_read_pos = 0;
        for ch in 0..MAX_CHANNELS {
            let mut read_idx = (self.history_write_pos + self.max_chunk_frames - clamped_len)
                % self.max_chunk_frames;
            for dst in self.frozen[ch].iter_mut().take(clamped_len) {
                *dst = self.history[ch][read_idx];
                read_idx += 1;
                if read_idx >= self.max_chunk_frames {
                    read_idx = 0;
                }
            }
        }
    }

    #[inline]
    fn advance_packet_boundary(&mut self, drop_rate: f32, chunk_ms: f32, freeze_chance: f32) {
        let target_frames = ((chunk_ms * self.sample_rate / MILLISECONDS_PER_SECOND).round()
            as usize)
            .clamp(self.fade_frames * 2, self.max_chunk_frames);
        self.chunk_frames = target_frames;
        self.chunk_pos = 0;

        let roll_drop = self.rng.next_unipolar();
        let roll_freeze = self.rng.next_unipolar();
        let next_state = if roll_drop < drop_rate {
            if roll_freeze < freeze_chance {
                PacketState::Frozen
            } else {
                PacketState::Dropped
            }
        } else {
            PacketState::Normal
        };

        if next_state == PacketState::Frozen && self.state != PacketState::Frozen {
            self.capture_frozen_chunk(target_frames);
        } else if next_state == PacketState::Frozen {
            self.frozen_read_pos = 0;
        }

        if next_state != self.state || next_state == PacketState::Frozen {
            self.transition_start = self.prev_out;
            self.fade_pos = 0;
        }
        self.state = next_state;
    }
}

impl Default for PacketLoss {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for PacketLoss {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.sample_rate = sanitize_sample_rate(spec.sample_rate);
        self.max_chunk_frames = max_chunk_frames_for(self.sample_rate);
        self.fade_frames = fade_frames_for(self.sample_rate);
        self.gate_step = 1.0 / self.fade_frames as f32;
        self.history = [
            vec![0.0; self.max_chunk_frames],
            vec![0.0; self.max_chunk_frames],
        ];
        self.frozen = [
            vec![0.0; self.max_chunk_frames],
            vec![0.0; self.max_chunk_frames],
        ];

        self.drop_rate.prepare(self.sample_rate);
        self.chunk_ms.prepare(self.sample_rate);
        self.freeze_chance.prepare(self.sample_rate);
        self.mix.prepare(self.sample_rate);

        self.drop_rate.set_target(self.params.drop_rate.get());
        self.chunk_ms.set_target(self.params.chunk_ms.get());
        self.freeze_chance
            .set_target(self.params.freeze_chance.get());
        self.mix.set_target(self.params.mix.get());

        self.drop_rate.snap_to_target();
        self.chunk_ms.snap_to_target();
        self.freeze_chance.snap_to_target();
        self.mix.snap_to_target();

        self.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.follow_parameters();
        let frames = buffer.frames();
        if !self.mix.is_smoothing() && self.mix.current() == 0.0 {
            self.drop_rate.skip(frames);
            self.chunk_ms.skip(frames);
            self.freeze_chance.skip(frames);
            return;
        }

        let (left, right) = buffer.split_stereo_mut();
        let has_right = !right.is_empty();

        for frame in 0..frames {
            let drop_rate = self.drop_rate.next().clamp(DROP_RATE_MIN, DROP_RATE_MAX);
            let chunk_ms = self.chunk_ms.next().clamp(CHUNK_MIN_MS, CHUNK_MAX_MS);
            let freeze_chance = self
                .freeze_chance
                .next()
                .clamp(FREEZE_CHANCE_MIN, FREEZE_CHANCE_MAX);
            let mix = self.mix.next();

            if self.chunk_pos >= self.chunk_frames {
                self.advance_packet_boundary(drop_rate, chunk_ms, freeze_chance);
            }
            self.chunk_pos += 1;

            let dry_left = sanitize_sample(left[frame]);
            let dry_right = if has_right {
                sanitize_sample(right[frame])
            } else {
                0.0
            };

            // Only record clean incoming speech into the rolling capture buffer while not dropped/frozen,
            // or keep updating so silence clears it naturally.
            self.history[0][self.history_write_pos] = flush_denormal(dry_left);
            self.history[1][self.history_write_pos] = flush_denormal(dry_right);
            self.history_write_pos += 1;
            if self.history_write_pos >= self.max_chunk_frames {
                self.history_write_pos = 0;
            }

            let (raw_left, raw_right) = match self.state {
                PacketState::Normal => {
                    self.gate_gain = (self.gate_gain + self.gate_step).min(1.0);
                    (dry_left * self.gate_gain, dry_right * self.gate_gain)
                }
                PacketState::Dropped => {
                    self.gate_gain = (self.gate_gain - self.gate_step).max(0.0);
                    (dry_left * self.gate_gain, dry_right * self.gate_gain)
                }
                PacketState::Frozen => {
                    self.gate_gain = 1.0;
                    let idx = self.frozen_read_pos;
                    self.frozen_read_pos += 1;
                    if self.frozen_read_pos >= self.frozen_len {
                        self.frozen_read_pos = 0;
                    }
                    // Loop edge anti-click envelope inside frozen slice.
                    let loop_env = if idx < self.fade_frames {
                        idx as f32 / self.fade_frames as f32
                    } else if self.frozen_len - idx <= self.fade_frames {
                        (self.frozen_len - idx) as f32 / self.fade_frames as f32
                    } else {
                        1.0
                    };
                    (
                        self.frozen[0][idx] * loop_env,
                        self.frozen[1][idx] * loop_env,
                    )
                }
            };

            // 2 ms smooth transition crossfade from the sample preceding a packet boundary change.
            let (wet_left, wet_right) = if self.fade_pos < self.fade_frames {
                let alpha = (self.fade_pos + 1) as f32 / (self.fade_frames + 1) as f32;
                self.fade_pos += 1;
                (
                    flush_denormal(self.transition_start[0] * (1.0 - alpha) + raw_left * alpha),
                    flush_denormal(self.transition_start[1] * (1.0 - alpha) + raw_right * alpha),
                )
            } else {
                (flush_denormal(raw_left), flush_denormal(raw_right))
            };

            self.prev_out[0] = wet_left;
            self.prev_out[1] = wet_right;

            if mix > 0.0 {
                left[frame] = if mix >= 1.0 {
                    wet_left
                } else {
                    dry_left * (1.0 - mix) + wet_left * mix
                };
                if has_right {
                    right[frame] = if mix >= 1.0 {
                        wet_right
                    } else {
                        dry_right * (1.0 - mix) + wet_right * mix
                    };
                }
            }
        }
    }

    fn reset(&mut self) {
        for ch in 0..MAX_CHANNELS {
            self.history[ch].fill(0.0);
            self.frozen[ch].fill(0.0);
        }
        self.history_write_pos = 0;
        self.chunk_ms.snap_to_target();
        self.drop_rate.snap_to_target();
        self.freeze_chance.snap_to_target();
        self.mix.snap_to_target();

        let initial_chunk = ((self.chunk_ms.current() * self.sample_rate / MILLISECONDS_PER_SECOND)
            .round() as usize)
            .clamp(self.fade_frames * 2, self.max_chunk_frames);
        self.chunk_frames = initial_chunk;
        self.frozen_len = initial_chunk;
        self.frozen_read_pos = 0;
        self.chunk_pos = 0;
        self.fade_pos = self.fade_frames;
        self.state = PacketState::Normal;
        self.prev_out = [0.0; MAX_CHANNELS];
        self.transition_start = [0.0; MAX_CHANNELS];
        self.gate_gain = 1.0;
        self.rng.reset();
    }

    fn latency_frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const SAMPLE_RATE_HZ: f32 = 48_000.0;
    const MAX_FRAMES: usize = 480;
    const SPEC: ProcessSpec = ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: MAX_FRAMES,
        channels: 1,
    };

    fn make_packet_loss(
        drop_rate: f32,
        chunk_ms: f32,
        freeze_chance: f32,
        mix: f32,
        channels: usize,
    ) -> PacketLoss {
        let params = PacketLossParams::new();
        params.drop_rate.set(drop_rate);
        params.chunk_ms.set(chunk_ms);
        params.freeze_chance.set(freeze_chance);
        params.mix.set(mix);
        let mut processor = PacketLoss::with_params(params);
        processor.prepare(&ProcessSpec { channels, ..SPEC });
        processor
    }

    fn run_mono(processor: &mut PacketLoss, input: &[f32], block_size: usize) -> Vec<f32> {
        let mut buffer = AudioBuffer::new(1, MAX_FRAMES);
        let mut output = Vec::with_capacity(input.len());
        for chunk in input.chunks(block_size) {
            buffer.set_frames(chunk.len());
            buffer.channel_mut(0).copy_from_slice(chunk);
            processor.process(&mut buffer);
            output.extend_from_slice(buffer.channel(0));
        }
        output
    }

    fn sine(frequency_hz: f32, peak: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| {
                let phase = TAU * f64::from(frequency_hz) * i as f64 / f64::from(SAMPLE_RATE_HZ);
                peak * phase.sin() as f32
            })
            .collect()
    }

    #[test]
    fn mix_zero_is_bit_exact_bypass() {
        let mut processor = make_packet_loss(1.0, 40.0, 0.5, 0.0, 1);
        assert_eq!(processor.latency_frames(), 0);
        let mut input = sine(440.0, 0.8, 1_000);
        input[0] = -0.0;
        let output = run_mono(&mut processor, &input, 128);
        for (out, inp) in output.iter().zip(&input) {
            assert_eq!(out.to_bits(), inp.to_bits());
        }
    }

    #[test]
    fn drop_rate_zero_passes_audio_unchanged() {
        let mut processor = make_packet_loss(0.0, 50.0, 0.8, 1.0, 1);
        let input = sine(330.0, 0.7, 9_600);
        let output = run_mono(&mut processor, &input, 240);
        for (out, inp) in output.iter().zip(&input) {
            assert!((out - inp).abs() < 1e-6);
        }
    }

    #[test]
    fn full_drop_with_zero_freeze_mutes_packets_smoothly() {
        // First 50 ms chunk (2400 frames) is Normal; at frame 2400 it transitions to Dropped.
        let mut processor = make_packet_loss(1.0, 50.0, 0.0, 1.0, 1);
        let input = sine(400.0, 0.6, 7_200);
        let output = run_mono(&mut processor, &input, 240);

        // First chunk has signal.
        assert!(output[..2_000].iter().any(|&s| s.abs() > 0.4));
        // After the 2 ms fade-out inside the second chunk, signal is completely silent.
        assert!(output[2_600..].iter().all(|&s| s == 0.0));

        // Check anti-click transition smoothness.
        let max_step = output
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.08, "largest step was {max_step}");
    }

    #[test]
    fn full_drop_with_full_freeze_repeats_captured_chunk() {
        let mut processor = make_packet_loss(1.0, 30.0, 1.0, 1.0, 1);
        // Active signal in first chunk (1440 frames at 30 ms), then zero input afterwards.
        let mut input = sine(500.0, 0.7, 1_440);
        input.resize(5_000, 0.0);
        let output = run_mono(&mut processor, &input, 240);

        // Even though the live input after frame 1440 is silent, the frozen buffer keeps repeating!
        let frozen_energy: f32 = output[1_600..4_200].iter().map(|&s| s * s).sum();
        assert!(
            frozen_energy > 50.0,
            "expected frozen stutter energy in second/third chunks, got {frozen_energy}"
        );
    }

    #[test]
    fn silence_in_gives_silence_out() {
        let mut processor = make_packet_loss(0.8, 40.0, 0.7, 1.0, 1);
        let silence = vec![0.0_f32; 12_000];
        let output = run_mono(&mut processor, &silence, 240);
        assert!(output.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn deterministic_prng_repeats_after_reset() {
        let mut processor = make_packet_loss(0.55, 35.0, 0.6, 1.0, 1);
        let input = sine(440.0, 0.5, 12_000);
        let first = run_mono(&mut processor, &input, 300);
        processor.reset();
        let second = run_mono(&mut processor, &input, 300);
        assert_eq!(first, second);
    }

    #[test]
    fn extreme_inputs_stay_finite_and_bounded() {
        let mut processor = make_packet_loss(0.7, 25.0, 0.5, 1.0, 1);
        let input: Vec<f32> = [
            1.0,
            -1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1.0e20,
            -1.0e20,
        ]
        .into_iter()
        .cycle()
        .take(4_000)
        .collect();
        let output = run_mono(&mut processor, &input, 200);
        assert!(
            output
                .iter()
                .all(|s| s.is_finite() && s.abs() <= INPUT_LIMIT)
        );
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(380.0, 0.6, 6_000);
        let reference = run_mono(&mut make_packet_loss(0.5, 30.0, 0.5, 0.85, 1), &input, 480);
        for block in [1, 7, 64, 333] {
            let output = run_mono(
                &mut make_packet_loss(0.5, 30.0, 0.5, 0.85, 1),
                &input,
                block,
            );
            assert_eq!(output, reference, "block size {block}");
        }
    }

    #[test]
    fn stereo_processes_both_channels_synchronously() {
        let mut stereo = make_packet_loss(0.6, 30.0, 0.5, 1.0, 2);
        let sig_l = sine(400.0, 0.6, 480);
        let sig_r = sine(800.0, 0.4, 480);
        let mut buf = AudioBuffer::new(2, 480);
        buf.channel_mut(0).copy_from_slice(&sig_l);
        buf.channel_mut(1).copy_from_slice(&sig_r);
        stereo.process(&mut buf);

        assert!(buf.channel(0).iter().any(|&s| s.abs() > 0.1));
        assert!(buf.channel(1).iter().any(|&s| s.abs() > 0.1));
    }
}
