//! The software mute: a pass-through stage after the output gain that silences everything sent
//! to the virtual cable and the monitor, independently of the microphone's hardware mute.
//!
//! It is always inserted and never bypassed. While neither muted nor ramping it does not touch
//! the audio (bit-exact); switching ramps the gain linearly over [`MUTE_RAMP_SECONDS`], so there
//! is no click. The mute flag is an atomic, written by the control side only.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use fs_dsp::chain::ProcessorId;
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};

/// Stable id of the stage inside the chain (see [`crate::modules`] for the other ids).
pub const MUTE_STAGE_ID: ProcessorId = ProcessorId(13);

/// Duration of a full mute or unmute ramp, in seconds.
pub const MUTE_RAMP_SECONDS: f32 = 0.010;
/// Sample rate assumed until the chain is prepared, in hertz.
const INITIAL_SAMPLE_RATE_HZ: f32 = 48_000.0;
const GAIN_PASS: f32 = 1.0;
const GAIN_SILENT: f32 = 0.0;

/// Control-side switch of the mute stage.
#[derive(Debug, Clone, Default)]
pub struct MuteHandle(Arc<AtomicBool>);

impl MuteHandle {
    pub fn set(&self, muted: bool) {
        self.0.store(muted, Ordering::Relaxed);
    }

    pub fn is_muted(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Ramps the signal to silence and back according to its [`MuteHandle`].
pub struct MuteStage {
    handle: MuteHandle,
    gain: f32,
    step_per_frame: f32,
}

impl MuteStage {
    pub fn new() -> Self {
        Self {
            handle: MuteHandle::default(),
            gain: GAIN_PASS,
            step_per_frame: step_for(INITIAL_SAMPLE_RATE_HZ),
        }
    }

    /// The handle that mutes and unmutes this stage.
    pub fn handle(&self) -> MuteHandle {
        self.handle.clone()
    }

    fn target_gain(&self) -> f32 {
        if self.handle.is_muted() {
            GAIN_SILENT
        } else {
            GAIN_PASS
        }
    }
}

impl Default for MuteStage {
    fn default() -> Self {
        Self::new()
    }
}

fn step_for(sample_rate: f32) -> f32 {
    1.0 / (MUTE_RAMP_SECONDS * sample_rate).round().max(1.0)
}

/// Moves `gain` one step towards `target` without overshooting.
fn approach(gain: f32, target: f32, step: f32) -> f32 {
    if gain < target {
        (gain + step).min(target)
    } else {
        (gain - step).max(target)
    }
}

impl Processor for MuteStage {
    /// Re-sizes the ramp and snaps to the current state: a chain that starts muted starts silent.
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.step_per_frame = step_for(spec.sample_rate);
        self.gain = self.target_gain();
    }

    fn process(&mut self, buffer: &mut AudioBuffer) {
        let target = self.target_gain();
        if self.gain == target {
            if target == GAIN_SILENT {
                buffer.clear();
            }
            return;
        }
        let start = self.gain;
        let mut end = start;
        for channel in 0..buffer.channel_count() {
            let mut gain = start;
            for sample in buffer.channel_mut(channel) {
                gain = approach(gain, target, self.step_per_frame);
                *sample *= gain;
            }
            end = gain;
        }
        self.gain = end;
    }

    fn reset(&mut self) {
        self.gain = self.target_gain();
    }

    fn latency_frames(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;
    const BLOCK_FRAMES: usize = 480;
    const RAMP_FRAMES: usize = 480;
    /// A full-scale signal may change by at most one ramp step per sample, plus rounding.
    const MAX_STEP: f32 = 1.0 / RAMP_FRAMES as f32 + 1e-6;

    fn prepared() -> MuteStage {
        let mut stage = MuteStage::new();
        stage.prepare(&ProcessSpec {
            sample_rate: SAMPLE_RATE,
            max_block_frames: BLOCK_FRAMES,
            channels: 1,
        });
        stage
    }

    fn constant_block(value: f32) -> AudioBuffer {
        let mut buffer = AudioBuffer::new(1, BLOCK_FRAMES);
        buffer.channel_mut(0).fill(value);
        buffer
    }

    fn varied_block() -> AudioBuffer {
        let mut buffer = AudioBuffer::new(1, BLOCK_FRAMES);
        for (index, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = ((index as f32) * 0.37).sin() * 0.8;
        }
        buffer
    }

    #[test]
    fn unmuted_audio_passes_bit_exact() {
        let mut stage = prepared();
        let mut buffer = varied_block();
        let before = buffer.channel(0).to_vec();
        for _ in 0..3 {
            stage.process(&mut buffer);
        }
        assert_eq!(buffer.channel(0), before.as_slice());
        assert_eq!(stage.latency_frames(), 0);
    }

    #[test]
    fn muting_ramps_to_exact_silence_and_stays_there() {
        let mut stage = prepared();
        stage.handle().set(true);
        let mut buffer = constant_block(1.0);
        stage.process(&mut buffer);
        let samples = buffer.channel(0);
        assert!(samples[0] > 0.9, "the ramp starts from the current level");
        assert!(*samples.last().unwrap() < 1e-3, "silent after one ramp");
        let mut later = varied_block();
        stage.process(&mut later);
        assert!(later.channel(0).iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn ramps_never_step_by_more_than_the_ramp_slope() {
        let mut stage = prepared();
        let handle = stage.handle();
        let mut previous = 1.0_f32;
        for muted in [true, false, true, false] {
            handle.set(muted);
            for _ in 0..2 {
                let mut buffer = constant_block(1.0);
                stage.process(&mut buffer);
                for sample in buffer.channel(0) {
                    assert!(
                        (sample - previous).abs() <= MAX_STEP,
                        "step {} -> {sample}",
                        previous
                    );
                    previous = *sample;
                }
            }
        }
    }

    #[test]
    fn unmuting_restores_the_signal_bit_exact_after_the_ramp() {
        let mut stage = prepared();
        let handle = stage.handle();
        handle.set(true);
        stage.process(&mut constant_block(1.0));
        stage.process(&mut constant_block(1.0));
        handle.set(false);
        stage.process(&mut constant_block(1.0));
        stage.process(&mut constant_block(1.0));
        let mut buffer = varied_block();
        let before = buffer.channel(0).to_vec();
        stage.process(&mut buffer);
        assert_eq!(buffer.channel(0), before.as_slice());
    }

    #[test]
    fn a_stage_prepared_while_muted_starts_silent() {
        let mut stage = MuteStage::new();
        stage.handle().set(true);
        stage.prepare(&ProcessSpec {
            sample_rate: SAMPLE_RATE,
            max_block_frames: BLOCK_FRAMES,
            channels: 1,
        });
        let mut buffer = varied_block();
        stage.process(&mut buffer);
        assert!(buffer.channel(0).iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn muting_silences_non_finite_samples_too() {
        let mut stage = prepared();
        stage.handle().set(true);
        stage.process(&mut constant_block(1.0));
        let mut buffer = constant_block(f32::NAN);
        stage.process(&mut buffer);
        assert!(buffer.channel(0).iter().all(|sample| *sample == 0.0));
    }
}
