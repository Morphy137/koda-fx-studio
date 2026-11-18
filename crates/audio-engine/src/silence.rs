//! Detection of the hardware mute: the K688's touch-mute makes the capture stream exact zeros.

/// How long the stream must be exact zeros before it counts as hardware-muted.
pub const HARDWARE_MUTE_MIN_MS: u32 = 100;
/// How long live audio must flow again before the hardware mute is considered released. A
/// stray non-zero sample during the mute (dither, a USB hiccup) is far shorter than this, so it
/// cannot flicker the state.
pub const HARDWARE_UNMUTE_MIN_MS: u32 = 10;

/// Detects the mute with hysteresis: entering takes [`HARDWARE_MUTE_MIN_MS`] of exact zeros,
/// leaving takes [`HARDWARE_UNMUTE_MIN_MS`] of blocks that are mostly non-zero.
#[derive(Debug, Clone)]
pub struct DigitalSilenceDetector {
    required_frames: usize,
    release_frames: usize,
    zero_run_frames: usize,
    live_run_frames: usize,
    muted: bool,
}

impl DigitalSilenceDetector {
    /// Creates a detector with the default entry and release durations.
    pub fn new(sample_rate: u32) -> Self {
        let frames = |ms: u32| {
            usize::try_from(u64::from(sample_rate) * u64::from(ms) / 1_000).unwrap_or(usize::MAX)
        };
        Self::with_frames(frames(HARDWARE_MUTE_MIN_MS), frames(HARDWARE_UNMUTE_MIN_MS))
    }

    /// A detector that releases as soon as a block is live (no release hold).
    #[cfg(test)]
    pub fn with_required_frames(required_frames: usize) -> Self {
        Self::with_frames(required_frames, 0)
    }

    pub fn with_frames(required_frames: usize, release_frames: usize) -> Self {
        Self {
            required_frames: required_frames.max(1),
            release_frames,
            zero_run_frames: 0,
            live_run_frames: 0,
            muted: false,
        }
    }

    /// Feeds one block and returns whether the stream is currently digitally silent.
    pub fn update(&mut self, block: &[f32]) -> bool {
        if block.is_empty() {
            return self.muted;
        }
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
        if !self.muted {
            self.muted = self.zero_run_frames >= self.required_frames;
            self.live_run_frames = 0;
            return self.muted;
        }
        // Muted: only a mostly live block counts towards the release.
        let live = block.iter().filter(|sample| **sample != 0.0).count();
        if live * 2 >= block.len() {
            self.live_run_frames = self.live_run_frames.saturating_add(block.len());
        } else {
            self.live_run_frames = 0;
        }
        if self.live_run_frames > 0 && self.live_run_frames >= self.release_frames {
            self.muted = false;
            self.live_run_frames = 0;
        }
        self.muted
    }

    #[cfg(test)]
    pub fn is_silent(&self) -> bool {
        self.muted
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
    fn a_stray_sample_does_not_end_the_silence_but_live_audio_does() {
        let mut detector = DigitalSilenceDetector::new(48_000);
        let zeros = vec![0.0f32; BLOCK];
        for _ in 0..12 {
            detector.update(&zeros);
        }
        assert!(detector.is_silent());
        let mut blip = vec![0.0f32; BLOCK];
        blip[100] = 1e-9;
        assert!(detector.update(&blip), "one stray sample must not flicker");
        // 10 ms of live audio is one 480-frame block.
        assert!(!detector.update(&vec![1e-4f32; BLOCK]));
    }

    #[test]
    fn a_single_non_zero_sample_ends_the_silence_without_a_release_hold() {
        let mut detector = DigitalSilenceDetector::with_required_frames(4);
        assert!(detector.update(&[0.0; 4]));
        assert!(!detector.update(&[0.0, 0.0, 1e-9, 0.5]));
    }

    #[test]
    fn short_live_bursts_separated_by_zeros_never_release_the_mute() {
        let mut detector = DigitalSilenceDetector::new(48_000);
        for _ in 0..12 {
            detector.update(&vec![0.0f32; BLOCK]);
        }
        let mut burst = vec![0.0f32; BLOCK];
        burst[..100].fill(0.3);
        for _ in 0..20 {
            assert!(detector.update(&burst));
        }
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
