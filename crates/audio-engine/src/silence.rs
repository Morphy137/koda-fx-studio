//! Detection of the hardware mute: the K688's touch-mute makes the capture stream exact zeros.

/// How long the stream must be exact zeros before it counts as hardware-muted.
pub const HARDWARE_MUTE_MIN_MS: u32 = 100;

/// Counts consecutive exact-zero samples across blocks.
#[derive(Debug, Clone)]
pub struct DigitalSilenceDetector {
    required_frames: usize,
    zero_run_frames: usize,
}

impl DigitalSilenceDetector {
    /// Creates a detector that reports silence after `HARDWARE_MUTE_MIN_MS` of exact zeros.
    pub fn new(sample_rate: u32) -> Self {
        let required = u64::from(sample_rate) * u64::from(HARDWARE_MUTE_MIN_MS) / 1_000;
        Self::with_required_frames(usize::try_from(required).unwrap_or(usize::MAX))
    }

    pub fn with_required_frames(required_frames: usize) -> Self {
        Self {
            required_frames: required_frames.max(1),
            zero_run_frames: 0,
        }
    }

    /// Feeds one block and returns whether the stream is currently digitally silent.
    pub fn update(&mut self, block: &[f32]) -> bool {
        let trailing_zeros = block
            .iter()
            .rev()
            .take_while(|sample| **sample == 0.0)
            .count();
        if trailing_zeros == block.len() {
            self.zero_run_frames = self.zero_run_frames.saturating_add(block.len());
        } else {
            self.zero_run_frames = trailing_zeros;
        }
        self.is_silent()
    }

    pub fn is_silent(&self) -> bool {
        self.zero_run_frames >= self.required_frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: usize = 480;

    #[test]
    fn real_audio_is_never_silent() {
        let mut detector = DigitalSilenceDetector::new(48_000);
        let noise = vec![1e-6f32; BLOCK];
        for _ in 0..50 {
            assert!(!detector.update(&noise));
        }
    }

    #[test]
    fn exact_zeros_become_silent_after_the_minimum_duration() {
        let mut detector = DigitalSilenceDetector::new(48_000);
        let zeros = vec![0.0f32; BLOCK];
        // 100 ms at 48 kHz is 4800 frames: ten blocks.
        for _ in 0..9 {
            assert!(!detector.update(&zeros));
        }
        assert!(detector.update(&zeros));
        assert!(detector.update(&zeros));
    }

    #[test]
    fn a_single_non_zero_sample_ends_the_silence() {
        let mut detector = DigitalSilenceDetector::new(48_000);
        let zeros = vec![0.0f32; BLOCK];
        for _ in 0..12 {
            detector.update(&zeros);
        }
        assert!(detector.is_silent());
        let mut blip = vec![0.0f32; BLOCK];
        blip[100] = 1e-9;
        assert!(!detector.update(&blip));
    }

    #[test]
    fn zeros_after_a_non_zero_sample_start_a_new_run() {
        let mut detector = DigitalSilenceDetector::with_required_frames(10);
        let mut block = vec![0.0f32; 8];
        block[2] = 0.5;
        assert!(!detector.update(&block));
        // Five trailing zeros so far; five more complete the run.
        assert!(detector.update(&[0.0; 5]));
    }

    #[test]
    fn negative_zero_counts_as_zero() {
        let mut detector = DigitalSilenceDetector::with_required_frames(4);
        assert!(detector.update(&[-0.0, 0.0, -0.0, 0.0]));
    }

    #[test]
    fn empty_blocks_do_not_change_the_state() {
        let mut detector = DigitalSilenceDetector::with_required_frames(4);
        assert!(!detector.update(&[]));
        assert!(detector.update(&[0.0; 4]));
        assert!(detector.update(&[]));
    }

    #[test]
    fn run_length_saturates_instead_of_overflowing() {
        let mut detector = DigitalSilenceDetector::with_required_frames(4);
        detector.zero_run_frames = usize::MAX - 1;
        assert!(detector.update(&[0.0; 8]));
    }
}
