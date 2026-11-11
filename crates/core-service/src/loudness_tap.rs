//! A pass-through processor that measures the loudness of whatever flows through it.
//!
//! It is inserted as the last slot of the voice chain (after the output gain), so its readings
//! describe what is sent to the virtual cable. It is a meter, not a module: it has no parameters,
//! no on/off switch, and is never bypassed.

use fs_dsp::chain::ProcessorId;
use fs_dsp::loudness::{LoudnessMeter, LoudnessReader};
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};

/// Stable id of the tap inside the chain (module ids are 1..=9, see [`crate::modules`]).
pub const LOUDNESS_TAP_ID: ProcessorId = ProcessorId(10);

/// Sample rate assumed until the chain is prepared, in hertz.
const INITIAL_SAMPLE_RATE_HZ: f32 = 48_000.0;

/// Feeds a [`LoudnessMeter`] with every block and leaves the audio untouched.
pub struct LoudnessTap {
    meter: LoudnessMeter,
}

impl LoudnessTap {
    pub fn new() -> Self {
        Self {
            meter: LoudnessMeter::new(INITIAL_SAMPLE_RATE_HZ),
        }
    }

    /// Control-thread handle that reads the measured loudness.
    pub fn reader(&self) -> LoudnessReader {
        self.meter.reader()
    }
}

impl Default for LoudnessTap {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for LoudnessTap {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.meter.prepare(spec.sample_rate);
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.meter.process_buffer(buffer);
    }

    fn reset(&mut self) {
        self.meter.reset();
    }

    fn latency_frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use fs_dsp::loudness::SILENCE_FLOOR_LUFS;

    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;
    const BLOCK_FRAMES: usize = 480;
    const SECONDS: usize = 5;
    const SINE_HZ: f32 = 1_000.0;
    const SINE_DBFS: f32 = -20.0;
    /// A -20 dBFS 1 kHz sine measures -23.0 LUFS (-20 dB, -0.691 offset, +0.69 K-weighting at 1 kHz).
    const EXPECTED_LUFS: f32 = -23.0;
    const LUFS_TOLERANCE: f32 = 0.2;

    fn spec() -> ProcessSpec {
        ProcessSpec {
            sample_rate: SAMPLE_RATE,
            max_block_frames: BLOCK_FRAMES,
            channels: 1,
        }
    }

    fn sine_block(buffer: &mut AudioBuffer, first_frame: usize) {
        let amplitude = 10.0_f32.powf(SINE_DBFS / 20.0);
        buffer.set_frames(BLOCK_FRAMES);
        for (index, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            let time = (first_frame + index) as f32 / SAMPLE_RATE;
            *sample = amplitude * (std::f32::consts::TAU * SINE_HZ * time).sin();
        }
    }

    #[test]
    fn it_leaves_the_audio_bit_exact_and_adds_no_latency() {
        let mut tap = LoudnessTap::new();
        tap.prepare(&spec());
        let mut buffer = AudioBuffer::new(1, BLOCK_FRAMES);
        sine_block(&mut buffer, 0);
        let before = buffer.channel(0).to_vec();
        tap.process(&mut buffer);
        assert_eq!(buffer.channel(0), before.as_slice());
        assert_eq!(tap.latency_frames(), 0);
    }

    #[test]
    fn a_minus_20_dbfs_sine_reads_about_minus_23_lufs() {
        let mut tap = LoudnessTap::new();
        tap.prepare(&spec());
        let reader = tap.reader();
        let mut buffer = AudioBuffer::new(1, BLOCK_FRAMES);
        for block in 0..SECONDS * SAMPLE_RATE as usize / BLOCK_FRAMES {
            sine_block(&mut buffer, block * BLOCK_FRAMES);
            tap.process(&mut buffer);
        }
        for lufs in [reader.momentary_lufs(), reader.short_term_lufs()] {
            assert!((lufs - EXPECTED_LUFS).abs() < LUFS_TOLERANCE, "{lufs}");
        }
    }

    #[test]
    fn preparing_again_clears_the_readings() {
        let mut tap = LoudnessTap::new();
        tap.prepare(&spec());
        let reader = tap.reader();
        let mut buffer = AudioBuffer::new(1, BLOCK_FRAMES);
        for block in 0..SAMPLE_RATE as usize / BLOCK_FRAMES {
            sine_block(&mut buffer, block * BLOCK_FRAMES);
            tap.process(&mut buffer);
        }
        assert!(reader.short_term_lufs() > SILENCE_FLOOR_LUFS);
        tap.prepare(&spec());
        assert_eq!(reader.short_term_lufs(), SILENCE_FLOOR_LUFS);
    }
}
