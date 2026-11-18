//! The voice gate of the hardware mute: while the microphone is muted on the device, the
//! processed voice sent to the cable is silent, whatever the effect chain still rings with.
//!
//! The device zeroes the signal itself, but the chain keeps running on those zeros: reverb and
//! delay tails, the denoiser's state and the gate's hold would otherwise leak into the virtual
//! microphone (and back out after the unmute). The gate ramps the voice linearly to silence,
//! then asks for a flush of the chain once, so nothing stale survives into the next unmute.
//!
//! Real-time rules for [`VoiceMuteGate::process`]: no allocation, no locks, no logging, no
//! panics.

use crate::format::ENGINE_SAMPLE_RATE;

/// Duration of a full fade to silence or back, in seconds. Short enough to be inaudible as a
/// delay, long enough to avoid a click.
pub const VOICE_GATE_RAMP_SECONDS: f32 = 0.010;

/// What the gate did with a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateOutcome {
    /// Nothing special: the voice passed, was fading, or stays silent.
    Steady,
    /// The fade-out finished inside this block: the chain should be flushed now.
    JustClosed,
}

/// A linear fade of the voice, driven by the hardware-mute flag.
#[derive(Debug, Clone)]
pub struct VoiceMuteGate {
    gain: f32,
    step_per_frame: f32,
}

impl VoiceMuteGate {
    /// An open gate (the voice passes untouched).
    pub fn new() -> Self {
        let ramp_frames = (VOICE_GATE_RAMP_SECONDS * ENGINE_SAMPLE_RATE as f32)
            .round()
            .max(1.0);
        Self {
            gain: 1.0,
            step_per_frame: 1.0 / ramp_frames,
        }
    }

    /// True while the voice is fully silenced.
    pub fn is_closed(&self) -> bool {
        self.gain == 0.0
    }

    /// Fades `block` towards silence when `muted`, towards unity otherwise. While open and not
    /// ramping the block is left bit-identical.
    pub fn process(&mut self, block: &mut [f32], muted: bool) -> GateOutcome {
        let target = if muted { 0.0 } else { 1.0 };
        if self.gain == target {
            if muted {
                block.fill(0.0);
            }
            return GateOutcome::Steady;
        }
        let was_open = self.gain > 0.0;
        for sample in block.iter_mut() {
            self.gain = if self.gain < target {
                (self.gain + self.step_per_frame).min(target)
            } else {
                (self.gain - self.step_per_frame).max(target)
            };
            *sample *= self.gain;
        }
        if muted && was_open && self.gain == 0.0 {
            GateOutcome::JustClosed
        } else {
            GateOutcome::Steady
        }
    }
}

impl Default for VoiceMuteGate {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: usize = 480;
    const MAX_STEP: f32 = 1.0 / 480.0 + 1e-6;

    #[test]
    fn an_open_gate_leaves_the_voice_bit_identical() {
        let mut gate = VoiceMuteGate::new();
        let original: Vec<f32> = (0..BLOCK).map(|i| (i as f32 * 0.37).sin() * 0.5).collect();
        let mut block = original.clone();
        assert_eq!(gate.process(&mut block, false), GateOutcome::Steady);
        assert_eq!(block, original);
    }

    #[test]
    fn muting_fades_out_without_a_step_and_closes_exactly_once() {
        let mut gate = VoiceMuteGate::new();
        let mut block = vec![1.0f32; BLOCK];
        assert_eq!(gate.process(&mut block, true), GateOutcome::JustClosed);
        assert!(gate.is_closed());
        let mut previous = 1.0f32;
        for sample in &block {
            assert!(previous - sample <= MAX_STEP, "click at {sample}");
            previous = *sample;
        }
        assert_eq!(*block.last().unwrap(), 0.0);
        let mut next = vec![1.0f32; BLOCK];
        assert_eq!(gate.process(&mut next, true), GateOutcome::Steady);
        assert!(next.iter().all(|s| *s == 0.0), "a closed gate is silent");
    }

    #[test]
    fn unmuting_fades_in_click_free() {
        let mut gate = VoiceMuteGate::new();
        gate.process(&mut vec![1.0f32; BLOCK], true);
        let mut block = vec![1.0f32; BLOCK];
        assert_eq!(gate.process(&mut block, false), GateOutcome::Steady);
        let mut previous = 0.0f32;
        for sample in &block {
            assert!(sample - previous <= MAX_STEP, "click at {sample}");
            previous = *sample;
        }
        assert_eq!(previous, 1.0);
        let mut after = vec![0.3f32; 8];
        gate.process(&mut after, false);
        assert!(after.iter().all(|s| *s == 0.3));
    }

    #[test]
    fn a_fade_interrupted_midway_reverses_from_where_it_is() {
        let mut gate = VoiceMuteGate::new();
        let mut half = vec![1.0f32; BLOCK / 2];
        assert_eq!(gate.process(&mut half, true), GateOutcome::Steady);
        let turning = *half.last().unwrap();
        let mut back = vec![1.0f32; 4];
        gate.process(&mut back, false);
        assert!(
            back[0] > turning,
            "the fade-in continues from the current gain"
        );
        assert!(!gate.is_closed());
    }
}
