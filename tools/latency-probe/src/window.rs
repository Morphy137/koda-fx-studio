//! Fixed-length analysis windows over interleaved f32 audio: per-channel peak and whether the
//! channels are bit-identical.
//!
//! Real-time safe: no allocation, no locks, no panics; all state is preallocated inline.

/// Channels analysed per window; further channels of a wider stream are ignored.
pub const MAX_CHANNELS: usize = 8;

/// Result of one completed analysis window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowStats {
    pub channel_count: usize,
    /// Peak absolute sample value per channel (entries past `channel_count` are zero).
    pub peaks: [f32; MAX_CHANNELS],
    /// Whether every frame had bit-identical samples on all channels; `None` for mono.
    pub channels_identical: Option<bool>,
}

impl WindowStats {
    /// Whether channel `channel` had only samples exactly equal to zero.
    pub fn channel_is_silent(&self, channel: usize) -> bool {
        self.peaks.get(channel).is_some_and(|peak| *peak == 0.0)
    }

    /// Digital silence: every sample of every analysed channel is exactly zero.
    pub fn is_digital_silence(&self) -> bool {
        (0..self.channel_count).all(|channel| self.channel_is_silent(channel))
    }

    /// Highest peak over all channels.
    pub fn peak(&self) -> f32 {
        self.peaks
            .iter()
            .take(self.channel_count)
            .fold(0.0, |highest, peak| highest.max(*peak))
    }
}

/// Accumulates frames into windows of a fixed length and reports each completed window.
#[derive(Debug, Clone)]
pub struct WindowAnalyzer {
    channels: usize,
    tracked_channels: usize,
    window_frames: usize,
    frames_in_window: usize,
    peaks: [f32; MAX_CHANNELS],
    identical: bool,
}

impl WindowAnalyzer {
    /// `channels` is the interleaving stride of the pushed samples; `window_frames` is clamped
    /// to at least one frame.
    pub fn new(channels: usize, window_frames: usize) -> Self {
        let channels = channels.max(1);
        Self {
            channels,
            tracked_channels: channels.min(MAX_CHANNELS),
            window_frames: window_frames.max(1),
            frames_in_window: 0,
            peaks: [0.0; MAX_CHANNELS],
            identical: true,
        }
    }

    /// Consumes interleaved samples; a trailing partial frame is ignored.
    pub fn push(&mut self, interleaved: &[f32], on_window: &mut impl FnMut(WindowStats)) {
        for frame in interleaved.chunks_exact(self.channels) {
            self.accumulate(frame);
            self.frames_in_window += 1;
            if self.frames_in_window == self.window_frames {
                self.complete_window(on_window);
            }
        }
    }

    /// Consumes `frames` frames of exact zeros without touching any sample buffer (used for
    /// packets WASAPI flags as silent, whose data is undefined).
    pub fn push_silence(&mut self, frames: usize, on_window: &mut impl FnMut(WindowStats)) {
        let mut remaining = frames;
        while remaining > 0 {
            let room = self.window_frames - self.frames_in_window;
            let taken = remaining.min(room);
            self.frames_in_window += taken;
            remaining -= taken;
            if self.frames_in_window == self.window_frames {
                self.complete_window(on_window);
            }
        }
    }

    fn accumulate(&mut self, frame: &[f32]) {
        let tracked = &frame[..self.tracked_channels];
        for (peak, sample) in self.peaks.iter_mut().zip(tracked) {
            let magnitude = sample.abs();
            if magnitude > *peak {
                *peak = magnitude;
            }
        }
        let reference = tracked[0].to_bits();
        if tracked.iter().any(|sample| sample.to_bits() != reference) {
            self.identical = false;
        }
    }

    fn complete_window(&mut self, on_window: &mut impl FnMut(WindowStats)) {
        on_window(WindowStats {
            channel_count: self.tracked_channels,
            peaks: self.peaks,
            channels_identical: (self.tracked_channels > 1).then_some(self.identical),
        });
        self.frames_in_window = 0;
        self.peaks = [0.0; MAX_CHANNELS];
        self.identical = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(analyzer: &mut WindowAnalyzer, samples: &[f32]) -> Vec<WindowStats> {
        let mut windows = Vec::new();
        analyzer.push(samples, &mut |window| windows.push(window));
        windows
    }

    #[test]
    fn reports_peaks_per_channel() {
        let mut analyzer = WindowAnalyzer::new(2, 2);
        let windows = collect(&mut analyzer, &[0.1, -0.5, -0.3, 0.2]);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].channel_count, 2);
        assert!((windows[0].peaks[0] - 0.3).abs() < 1e-9);
        assert!((windows[0].peaks[1] - 0.5).abs() < 1e-9);
        assert!((windows[0].peak() - 0.5).abs() < 1e-9);
        assert!(!windows[0].is_digital_silence());
    }

    #[test]
    fn exact_zeros_are_digital_silence() {
        let mut analyzer = WindowAnalyzer::new(2, 2);
        let windows = collect(&mut analyzer, &[0.0, -0.0, 0.0, 0.0]);
        assert!(windows[0].is_digital_silence());
        assert!(windows[0].channel_is_silent(0));
        assert!(windows[0].channel_is_silent(1));
    }

    #[test]
    fn a_tiny_sample_is_not_silence() {
        let mut analyzer = WindowAnalyzer::new(2, 2);
        let windows = collect(&mut analyzer, &[0.0, 0.0, 0.0, 1e-30]);
        assert!(!windows[0].is_digital_silence());
        assert!(windows[0].channel_is_silent(0));
        assert!(!windows[0].channel_is_silent(1));
    }

    #[test]
    fn identical_channels_are_detected_bit_for_bit() {
        let mut analyzer = WindowAnalyzer::new(2, 2);
        let same = collect(&mut analyzer, &[0.25, 0.25, -0.5, -0.5]);
        assert_eq!(same[0].channels_identical, Some(true));
        let different = collect(&mut analyzer, &[0.25, 0.25, -0.5, -0.499_999_97]);
        assert_eq!(different[0].channels_identical, Some(false));
    }

    #[test]
    fn positive_and_negative_zero_are_not_bit_identical() {
        let mut analyzer = WindowAnalyzer::new(2, 1);
        let windows = collect(&mut analyzer, &[0.0, -0.0]);
        assert_eq!(windows[0].channels_identical, Some(false));
        assert!(windows[0].is_digital_silence());
    }

    #[test]
    fn mono_has_no_identity_verdict() {
        let mut analyzer = WindowAnalyzer::new(1, 2);
        let windows = collect(&mut analyzer, &[0.1, 0.2]);
        assert_eq!(windows[0].channels_identical, None);
        assert_eq!(windows[0].channel_count, 1);
    }

    #[test]
    fn windows_span_pushes_and_reset_between_windows() {
        let mut analyzer = WindowAnalyzer::new(1, 3);
        assert!(collect(&mut analyzer, &[0.9, 0.0]).is_empty());
        let completed = collect(&mut analyzer, &[0.0, 0.0, 0.0, 0.0]);
        assert_eq!(completed.len(), 2);
        assert!((completed[0].peak() - 0.9).abs() < 1e-9);
        assert!(completed[1].is_digital_silence());
        assert!(collect(&mut analyzer, &[0.0, 0.0]).is_empty());
    }

    #[test]
    fn silent_frames_complete_windows_without_samples() {
        let mut analyzer = WindowAnalyzer::new(2, 4);
        let mut windows = Vec::new();
        analyzer.push_silence(10, &mut |window| windows.push(window));
        assert_eq!(windows.len(), 2);
        assert!(windows.iter().all(WindowStats::is_digital_silence));
        assert_eq!(windows[0].channels_identical, Some(true));
        // Two frames are pending; two real frames finish the third window.
        let mut tail = Vec::new();
        analyzer.push(&[0.5, 0.5, 0.5, 0.5], &mut |window| tail.push(window));
        assert_eq!(tail.len(), 1);
        assert!((tail[0].peak() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn channels_beyond_the_limit_are_ignored() {
        let mut analyzer = WindowAnalyzer::new(MAX_CHANNELS + 2, 1);
        let mut frame = vec![0.0; MAX_CHANNELS + 2];
        frame[MAX_CHANNELS + 1] = 1.0;
        let windows = collect(&mut analyzer, &frame);
        assert_eq!(windows[0].channel_count, MAX_CHANNELS);
        assert!(windows[0].is_digital_silence());
    }
}
