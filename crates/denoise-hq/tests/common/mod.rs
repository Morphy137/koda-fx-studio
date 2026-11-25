//! Shared helpers: a real-time-paced driver, because the worker thread only keeps up when the
//! test feeds audio at (roughly) the speed of a sound card.

#![allow(dead_code)]

use fs_denoise_hq::HqHandle;
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use std::f32::consts::TAU;
use std::thread;
use std::time::{Duration, Instant};

pub const SAMPLE_RATE_HZ: f32 = 48_000.0;
pub const BLOCK: usize = 480;

pub fn spec(channels: usize) -> ProcessSpec {
    ProcessSpec {
        sample_rate: SAMPLE_RATE_HZ,
        max_block_frames: BLOCK,
        channels,
    }
}

/// Small deterministic xorshift generator, uniform in `-1.0..1.0`.
pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1_u32 << 23) as f32 - 1.0
    }
}

/// Waits (bounded) until the model has loaded.
pub fn wait_until_ready(handle: &HqHandle) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !handle.is_ready() {
        assert!(Instant::now() < deadline, "the model did not load in time");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Processes `input` (one `Vec` per channel) in `BLOCK`-sized blocks, pacing at a bit under real
/// time so the worker keeps up, and returns the output per channel.
pub fn run(processor: &mut dyn Processor, input: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let channels = input.len();
    let total = input.first().map_or(0, Vec::len);
    let mut buffer = AudioBuffer::new(channels, BLOCK);
    let mut output = vec![Vec::with_capacity(total); channels];
    for start in (0..total).step_by(BLOCK) {
        let frames = BLOCK.min(total - start);
        buffer.set_frames(frames);
        for (channel, samples) in input.iter().enumerate() {
            buffer
                .channel_mut(channel)
                .copy_from_slice(&samples[start..start + frames]);
        }
        processor.process(&mut buffer);
        for (channel, out) in output.iter_mut().enumerate() {
            out.extend_from_slice(buffer.channel(channel));
        }
        thread::sleep(Duration::from_millis(10));
    }
    output
}

pub fn sine(frames: usize, frequency_hz: f32, amplitude: f32) -> Vec<f32> {
    (0..frames)
        .map(|index| amplitude * (TAU * frequency_hz * index as f32 / SAMPLE_RATE_HZ).sin())
        .collect()
}

pub fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}
