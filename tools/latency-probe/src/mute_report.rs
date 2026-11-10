//! Pure bookkeeping and text formatting of the `mute-watch` command: change detection over the
//! endpoint state and the audio windows, run summary and timestamped event lines.

use std::time::Duration;

use crate::report::format_milliseconds;
use crate::wasapi::VolumeState;
use crate::window::WindowStats;

const MILLISECONDS_PER_SECOND: f64 = 1_000.0;

/// A value that differs from the previously observed one (or the very first value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change<T> {
    pub previous: Option<T>,
    pub current: T,
}

impl<T> Change<T> {
    pub fn is_initial(&self) -> bool {
        self.previous.is_none()
    }
}

/// Reports a value only when it differs from the last one seen.
#[derive(Debug, Clone, Copy)]
pub struct ChangeDetector<T> {
    last: Option<T>,
}

impl<T: PartialEq + Copy> ChangeDetector<T> {
    pub fn new() -> Self {
        Self { last: None }
    }

    pub fn observe(&mut self, value: T) -> Option<Change<T>> {
        if self.last == Some(value) {
            return None;
        }
        let change = Change {
            previous: self.last,
            current: value,
        };
        self.last = Some(value);
        Some(change)
    }
}

/// What a newly observed window changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowChanges {
    /// `current == true` means the audio went to digital silence.
    pub silence: Option<Change<bool>>,
    /// `current == true` means all channels are bit-identical.
    pub identical: Option<Change<bool>>,
}

/// Running totals over all windows seen during the run.
#[derive(Debug, Clone)]
pub struct SignalTally {
    windows: u64,
    silent_windows: u64,
    silence_transitions: u64,
    windows_with_differing_channels: u64,
    windows_with_identity_verdict: u64,
    min_peak: f32,
    max_peak: f32,
    silence: ChangeDetector<bool>,
    identical: ChangeDetector<bool>,
}

impl SignalTally {
    pub fn new() -> Self {
        Self {
            windows: 0,
            silent_windows: 0,
            silence_transitions: 0,
            windows_with_differing_channels: 0,
            windows_with_identity_verdict: 0,
            min_peak: f32::INFINITY,
            max_peak: 0.0,
            silence: ChangeDetector::new(),
            identical: ChangeDetector::new(),
        }
    }

    pub fn observe(&mut self, window: &WindowStats) -> WindowChanges {
        let silent = window.is_digital_silence();
        let peak = window.peak();
        self.windows += 1;
        self.silent_windows += u64::from(silent);
        self.min_peak = self.min_peak.min(peak);
        self.max_peak = self.max_peak.max(peak);

        let silence = self.silence.observe(silent);
        if silence.is_some_and(|change| !change.is_initial()) {
            self.silence_transitions += 1;
        }

        let identical = window.channels_identical.and_then(|identical| {
            self.windows_with_identity_verdict += 1;
            self.windows_with_differing_channels += u64::from(!identical);
            self.identical.observe(identical)
        });
        WindowChanges { silence, identical }
    }

    pub fn windows(&self) -> u64 {
        self.windows
    }

    pub fn silence_transitions(&self) -> u64 {
        self.silence_transitions
    }

    pub fn silent_windows(&self) -> u64 {
        self.silent_windows
    }

    /// Smallest and largest window peak seen, or `None` before the first window.
    pub fn peak_range(&self) -> Option<(f32, f32)> {
        (self.windows > 0).then_some((self.min_peak, self.max_peak))
    }

    /// Whether the channels were bit-identical in every window; `None` when no window had two
    /// or more channels.
    pub fn channels_always_identical(&self) -> Option<bool> {
        (self.windows_with_identity_verdict > 0)
            .then_some(self.windows_with_differing_channels == 0)
    }
}

/// Everything the end-of-run summary reports.
#[derive(Debug, Clone)]
pub struct MuteWatchSummary<'a> {
    pub elapsed_seconds: f64,
    pub window_ms: f64,
    pub tally: &'a SignalTally,
    pub mute_changes: u64,
    pub volume_changes: u64,
    pub volume_read_errors: u64,
    pub silent_flagged_packets: u64,
    pub discontinuities: u64,
    pub dropped_windows: u64,
}

pub fn format_summary(summary: &MuteWatchSummary<'_>) -> String {
    let tally = summary.tally;
    let silence_ms = tally.silent_windows() as f64 * summary.window_ms;
    let peaks = match tally.peak_range() {
        Some((min, max)) => {
            format!("min {min:.6}, max {max:.6} (per-window peak over all channels)")
        }
        None => "no complete window was analysed".to_owned(),
    };
    let identical = match tally.channels_always_identical() {
        Some(true) => "yes, bit-identical in every window".to_owned(),
        Some(false) => "NO, they differed in at least one window".to_owned(),
        None => "not applicable (mono stream)".to_owned(),
    };
    [
        format!("=== mute-watch summary after {:.1} s ===", summary.elapsed_seconds),
        format!(
            "mute-state changes (IAudioEndpointVolume::GetMute): {}",
            summary.mute_changes
        ),
        format!(
            "volume changes (scalar or dB, mute excluded): {}",
            summary.volume_changes
        ),
        format!(
            "digital-silence transitions: {} (signal <-> exact zeros)",
            tally.silence_transitions()
        ),
        format!(
            "time in digital silence: {} ({} of {} windows of {})",
            format_milliseconds(silence_ms),
            tally.silent_windows(),
            tally.windows(),
            format_milliseconds(summary.window_ms)
        ),
        format!("peak: {peaks}"),
        format!("left and right identical for the whole run: {identical}"),
        format!(
            "packets WASAPI flagged as silent (AUDCLNT_BUFFERFLAGS_SILENT): {}",
            summary.silent_flagged_packets
        ),
        format!(
            "capture data discontinuities: {}   windows dropped (event queue full): {}   volume read errors: {}",
            summary.discontinuities, summary.dropped_windows, summary.volume_read_errors
        ),
    ]
    .join("\n")
}

fn timestamp(elapsed: Duration) -> String {
    format!("[{:>8.3}s]", elapsed.as_secs_f64())
}

fn mute_label(muted: bool) -> &'static str {
    if muted { "ON" } else { "off" }
}

/// Line printed when the endpoint mute flag or master volume changes (or at start-up).
pub fn format_volume_line(elapsed: Duration, change: &Change<VolumeState>) -> String {
    let state = change.current;
    let what = match change.previous {
        None => "initial state".to_owned(),
        Some(previous) if previous.muted != state.muted => format!(
            "MUTE {} -> {}",
            mute_label(previous.muted),
            mute_label(state.muted)
        ),
        Some(_) => "volume changed".to_owned(),
    };
    format!(
        "{} endpoint  {what}: mute {}, volume {:.0}% (scalar {:.4}, {:.2} dB)",
        timestamp(elapsed),
        mute_label(state.muted),
        f64::from(state.scalar) * 100.0,
        state.scalar,
        state.decibels
    )
}

fn format_peaks(window: &WindowStats) -> String {
    (0..window.channel_count)
        .map(|channel| format!("ch{channel}={:.6}", window.peaks[channel]))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Line printed when the window state flips between signal and digital silence.
pub fn format_silence_line(
    elapsed: Duration,
    change: &Change<bool>,
    window: &WindowStats,
) -> String {
    let state = if change.current {
        "DIGITAL SILENCE (every sample exactly 0.0)"
    } else {
        "signal"
    };
    let origin = if change.is_initial() {
        "initial"
    } else {
        "changed"
    };
    format!(
        "{} audio     {origin}: {state}, peaks {}",
        timestamp(elapsed),
        format_peaks(window)
    )
}

/// Line printed when the channels become bit-identical or start to differ.
pub fn format_identical_line(elapsed: Duration, change: &Change<bool>) -> String {
    let state = if change.current {
        "channels bit-identical"
    } else {
        "channels DIFFER"
    };
    let origin = if change.is_initial() {
        "initial"
    } else {
        "changed"
    };
    format!("{} channels  {origin}: {state}", timestamp(elapsed))
}

/// Window length in milliseconds for the given frame count and sample rate.
pub fn window_ms(window_frames: usize, sample_rate: u32) -> f64 {
    if sample_rate == 0 {
        return 0.0;
    }
    window_frames as f64 * MILLISECONDS_PER_SECOND / f64::from(sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::MAX_CHANNELS;

    fn window(peaks: [f32; 2], identical: Option<bool>) -> WindowStats {
        let mut all = [0.0; MAX_CHANNELS];
        all[0] = peaks[0];
        all[1] = peaks[1];
        WindowStats {
            channel_count: 2,
            peaks: all,
            channels_identical: identical,
        }
    }

    fn silence() -> WindowStats {
        window([0.0, 0.0], Some(true))
    }

    fn signal(peak: f32) -> WindowStats {
        window([peak, peak], Some(true))
    }

    #[test]
    fn detector_reports_first_value_then_only_changes() {
        let mut detector = ChangeDetector::new();
        assert_eq!(
            detector.observe(1),
            Some(Change {
                previous: None,
                current: 1
            })
        );
        assert_eq!(detector.observe(1), None);
        assert_eq!(
            detector.observe(2),
            Some(Change {
                previous: Some(1),
                current: 2
            })
        );
        assert_eq!(detector.observe(2), None);
    }

    #[test]
    fn tally_counts_transitions_but_not_the_initial_state() {
        let mut tally = SignalTally::new();
        let first = tally.observe(&signal(0.1));
        assert!(first.silence.unwrap().is_initial());
        assert_eq!(tally.silence_transitions(), 0);

        assert!(tally.observe(&signal(0.2)).silence.is_none());
        let to_silence = tally.observe(&silence());
        assert!(to_silence.silence.unwrap().current);
        assert!(tally.observe(&silence()).silence.is_none());
        let back = tally.observe(&signal(0.3));
        assert!(!back.silence.unwrap().current);

        assert_eq!(tally.silence_transitions(), 2);
        assert_eq!(tally.silent_windows(), 2);
        assert_eq!(tally.windows(), 5);
    }

    #[test]
    fn tally_tracks_peak_range() {
        let mut tally = SignalTally::new();
        assert_eq!(tally.peak_range(), None);
        tally.observe(&signal(0.5));
        tally.observe(&silence());
        tally.observe(&signal(0.9));
        assert_eq!(tally.peak_range(), Some((0.0, 0.9)));
    }

    #[test]
    fn identity_changes_are_reported_once() {
        let mut tally = SignalTally::new();
        assert!(tally.observe(&signal(0.1)).identical.unwrap().is_initial());
        assert!(tally.observe(&signal(0.2)).identical.is_none());
        let differ = tally.observe(&window([0.1, 0.2], Some(false)));
        assert!(!differ.identical.unwrap().current);
        assert_eq!(tally.channels_always_identical(), Some(false));
    }

    #[test]
    fn identity_verdict_is_absent_for_mono() {
        let mut tally = SignalTally::new();
        let mut mono = signal(0.1);
        mono.channels_identical = None;
        assert!(tally.observe(&mono).identical.is_none());
        assert_eq!(tally.channels_always_identical(), None);
    }

    #[test]
    fn always_identical_when_no_window_differs() {
        let mut tally = SignalTally::new();
        tally.observe(&signal(0.1));
        tally.observe(&silence());
        assert_eq!(tally.channels_always_identical(), Some(true));
    }

    #[test]
    fn window_length_in_milliseconds() {
        assert!((window_ms(4_800, 48_000) - 100.0).abs() < 1e-9);
        assert_eq!(window_ms(10, 0), 0.0);
    }

    #[test]
    fn summary_lists_every_requested_figure() {
        let mut tally = SignalTally::new();
        tally.observe(&signal(0.25));
        tally.observe(&silence());
        tally.observe(&silence());
        let text = format_summary(&MuteWatchSummary {
            elapsed_seconds: 30.0,
            window_ms: 100.0,
            tally: &tally,
            mute_changes: 2,
            volume_changes: 1,
            volume_read_errors: 0,
            silent_flagged_packets: 7,
            discontinuities: 0,
            dropped_windows: 0,
        });
        assert!(text.contains("mute-state changes (IAudioEndpointVolume::GetMute): 2"));
        assert!(text.contains("digital-silence transitions: 1"));
        assert!(text.contains("time in digital silence: 200.000 ms (2 of 3 windows"));
        assert!(text.contains("min 0.000000, max 0.250000"));
        assert!(text.contains("identical for the whole run: yes"));
        assert!(text.contains("flagged as silent (AUDCLNT_BUFFERFLAGS_SILENT): 7"));
    }

    #[test]
    fn volume_line_names_a_mute_flip() {
        let before = VolumeState {
            muted: false,
            scalar: 1.0,
            decibels: 0.0,
        };
        let after = VolumeState {
            muted: true,
            ..before
        };
        let line = format_volume_line(
            Duration::from_millis(1_500),
            &Change {
                previous: Some(before),
                current: after,
            },
        );
        assert!(line.starts_with("[   1.500s] endpoint"));
        assert!(line.contains("MUTE off -> ON"));
        assert!(line.contains("volume 100%"));
    }

    #[test]
    fn initial_volume_line_says_so() {
        let state = VolumeState {
            muted: false,
            scalar: 0.5,
            decibels: -6.0,
        };
        let line = format_volume_line(
            Duration::ZERO,
            &Change {
                previous: None,
                current: state,
            },
        );
        assert!(line.contains("initial state"));
        assert!(line.contains("-6.00 dB"));
    }

    #[test]
    fn silence_line_shows_state_and_peaks() {
        let change = Change {
            previous: Some(false),
            current: true,
        };
        let line = format_silence_line(Duration::from_secs(2), &change, &silence());
        assert!(line.contains("changed: DIGITAL SILENCE"));
        assert!(line.contains("ch0=0.000000 ch1=0.000000"));
    }

    #[test]
    fn identical_line_shows_state() {
        let change = Change {
            previous: Some(true),
            current: false,
        };
        let line = format_identical_line(Duration::from_secs(2), &change);
        assert!(line.contains("channels DIFFER"));
    }
}
