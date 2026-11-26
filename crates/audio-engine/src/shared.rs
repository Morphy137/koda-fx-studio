//! State shared between the control side, the supervisor and the real-time threads.
//!
//! Everything here is an atomic: the real-time threads never lock, allocate or wait on it. It
//! lives as long as the engine and is reused by every session, so counters and meters keep
//! accumulating across reconnections. Per-thread lifecycle flags are in `signals`.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use crate::config::{clamp_monitor_gain_db, db_to_linear};
use crate::drift::{PullReport, producer_lead_frames};
use crate::error::E_FAIL_BITS;
use crate::feedback::FeedbackTap;
use crate::format::ENGINE_SAMPLE_RATE;
use crate::meter::AtomicMeter;
use crate::post_chain::{DuckSettings, PostChainConfig, PostMixSettings, PostSourceSlot};
use crate::status::{EngineState, PathStatus};

/// Peak above which a processed voice block counts as audible (about -50 dBFS).
pub const VOICE_ACTIVITY_PEAK: f32 = 0.003;

/// Counters and gauges of one output path, written by that path's thread.
#[derive(Debug, Default)]
pub struct PathCounters {
    primed: AtomicBool,
    smoothed_fill_bits: AtomicU32,
    ratio_bits: AtomicU64,
    underruns: AtomicU64,
    underrun_frames: AtomicU64,
    overrun_frames: AtomicU64,
}

impl PathCounters {
    /// Publishes the outcome of one `DriftCompensator::pull`.
    pub fn record_pull(&self, report: &PullReport, primed_now: bool) {
        self.primed.store(primed_now, Ordering::Relaxed);
        if report.audible {
            self.smoothed_fill_bits
                .store(report.smoothed_fill_frames.to_bits(), Ordering::Relaxed);
            self.ratio_bits
                .store(report.ratio.to_bits(), Ordering::Relaxed);
        }
        if report.underrun_frames > 0 {
            self.underruns.fetch_add(1, Ordering::Relaxed);
            self.underrun_frames
                .fetch_add(report.underrun_frames as u64, Ordering::Relaxed);
        }
        if report.resync_discarded_frames > 0 {
            self.record_overrun(report.resync_discarded_frames as u64);
        }
    }

    /// Counts frames dropped because the ring was full or had to be resynchronised.
    pub fn record_overrun(&self, frames: u64) {
        self.overrun_frames.fetch_add(frames, Ordering::Relaxed);
    }

    /// Marks the path as not playing (stream closed).
    pub fn mark_idle(&self) {
        self.primed.store(false, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> PathStatus {
        PathStatus {
            primed: self.primed.load(Ordering::Relaxed),
            ring_fill_frames: f32::from_bits(self.smoothed_fill_bits.load(Ordering::Relaxed)),
            resample_ratio: f64::from_bits(self.ratio_bits.load(Ordering::Relaxed)),
            underruns: self.underruns.load(Ordering::Relaxed),
            underrun_frames: self.underrun_frames.load(Ordering::Relaxed),
            overrun_frames: self.overrun_frames.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug)]
pub struct SharedState {
    state: AtomicU8,
    reconnections: AtomicU64,
    cable_fallback_hresult: AtomicU32,

    monitor_enabled: AtomicBool,
    /// Written by the monitor thread: the capture thread feeds the monitor ring only while true.
    monitor_feed: AtomicBool,
    monitor_stream_open: AtomicBool,
    monitor_gain_db_bits: AtomicU32,
    monitor_gain_linear_bits: AtomicU32,

    post_monitor_enabled: AtomicBool,
    post_cable_gain_bits: AtomicU32,
    post_monitor_gain_bits: AtomicU32,
    duck_enabled: AtomicBool,
    duck_depth_db_bits: AtomicU32,
    duck_attack_ms_bits: AtomicU32,
    duck_release_ms_bits: AtomicU32,
    /// The external post-chain source while no capture thread owns it.
    pub post_source: PostSourceSlot,

    hardware_muted: AtomicBool,
    /// The application's software mute, mirrored here by the control side so the post-chain mix
    /// can apply the same soundboard policy to both mutes.
    software_muted: AtomicBool,
    /// Whether the source (soundboard) is silenced on the cable while the mic is muted.
    silence_source_when_muted: AtomicBool,
    capture_period_frames: AtomicU32,
    processor_latency_frames: AtomicU32,
    captured_frames: AtomicU64,
    /// `captured_frames` when the processed voice was last above [`VOICE_ACTIVITY_PEAK`].
    voice_activity_frame: AtomicU64,
    capture_discontinuities: AtomicU64,
    /// Reference point of the capture burst timestamps.
    capture_epoch: Instant,
    /// When the last capture burst was queued, in nanoseconds since `capture_epoch`.
    capture_burst_nanos: AtomicU64,
    capture_burst_frames: AtomicU32,

    /// Mono microphone samples for the feedback watcher, written while the voice is monitored.
    pub feedback_tap: FeedbackTap,
    feedback_auto_duck: AtomicBool,
    feedback_detected: AtomicBool,
    /// The voice is cut from the monitor until the user acknowledges the warning.
    feedback_ducked: AtomicBool,
    /// Set by the control side; the watcher resets its analysis and clears it.
    feedback_ack: AtomicBool,

    pub input_meter: AtomicMeter,
    pub output_meter: AtomicMeter,
    pub cable: PathCounters,
    pub monitor: PathCounters,
}

impl SharedState {
    pub fn new(monitor_enabled: bool, monitor_gain_db: f32) -> Self {
        let state = Self {
            state: AtomicU8::new(EngineState::Starting.code()),
            reconnections: AtomicU64::new(0),
            cable_fallback_hresult: AtomicU32::new(0),
            monitor_enabled: AtomicBool::new(monitor_enabled),
            monitor_feed: AtomicBool::new(false),
            monitor_stream_open: AtomicBool::new(false),
            monitor_gain_db_bits: AtomicU32::new(0),
            monitor_gain_linear_bits: AtomicU32::new(0),
            post_monitor_enabled: AtomicBool::new(false),
            post_cable_gain_bits: AtomicU32::new(0),
            post_monitor_gain_bits: AtomicU32::new(0),
            duck_enabled: AtomicBool::new(false),
            duck_depth_db_bits: AtomicU32::new(0),
            duck_attack_ms_bits: AtomicU32::new(0),
            duck_release_ms_bits: AtomicU32::new(0),
            post_source: PostSourceSlot::default(),
            hardware_muted: AtomicBool::new(false),
            software_muted: AtomicBool::new(false),
            silence_source_when_muted: AtomicBool::new(false),
            capture_period_frames: AtomicU32::new(0),
            processor_latency_frames: AtomicU32::new(0),
            captured_frames: AtomicU64::new(0),
            voice_activity_frame: AtomicU64::new(0),
            capture_discontinuities: AtomicU64::new(0),
            capture_epoch: Instant::now(),
            capture_burst_nanos: AtomicU64::new(0),
            capture_burst_frames: AtomicU32::new(0),
            feedback_tap: FeedbackTap::default(),
            feedback_auto_duck: AtomicBool::new(true),
            feedback_detected: AtomicBool::new(false),
            feedback_ducked: AtomicBool::new(false),
            feedback_ack: AtomicBool::new(false),
            input_meter: AtomicMeter::default(),
            output_meter: AtomicMeter::default(),
            cable: PathCounters::default(),
            monitor: PathCounters::default(),
        };
        state.set_monitor_gain_db(monitor_gain_db);
        state.set_post_chain_config(PostChainConfig::default());
        state
    }

    // --- lifecycle ---------------------------------------------------------------------------

    pub fn engine_state(&self) -> EngineState {
        EngineState::from_code(self.state.load(Ordering::Relaxed))
    }

    /// Publishes the lifecycle state computed by the supervisor.
    pub fn set_state(&self, state: EngineState) {
        self.state.store(state.code(), Ordering::Relaxed);
    }

    pub fn set_reconnections(&self, count: u64) {
        self.reconnections.store(count, Ordering::Relaxed);
    }

    pub fn reconnections(&self) -> u64 {
        self.reconnections.load(Ordering::Relaxed)
    }

    /// Notes that the cable could not be opened exclusively; the watcher turns it into an event.
    pub fn record_cable_fallback(&self, hresult: u32) {
        // Zero means "not recorded", so a (never used) zero HRESULT is stored as E_FAIL.
        let stored = if hresult == 0 { E_FAIL_BITS } else { hresult };
        self.cable_fallback_hresult.store(stored, Ordering::Release);
    }

    pub fn cable_fallback_hresult(&self) -> Option<u32> {
        match self.cable_fallback_hresult.load(Ordering::Acquire) {
            0 => None,
            hresult => Some(hresult),
        }
    }

    /// Forgets the recorded fallback; called before a new cable stream is opened.
    pub fn clear_cable_fallback(&self) {
        self.cable_fallback_hresult.store(0, Ordering::Release);
    }

    // --- monitor controls --------------------------------------------------------------------

    pub fn monitor_enabled(&self) -> bool {
        self.monitor_enabled.load(Ordering::Relaxed)
    }

    pub fn set_monitor_enabled(&self, enabled: bool) {
        self.monitor_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn monitor_feed(&self) -> bool {
        self.monitor_feed.load(Ordering::Relaxed)
    }

    pub fn set_monitor_feed(&self, feed: bool) {
        self.monitor_feed.store(feed, Ordering::Relaxed);
    }

    pub fn monitor_stream_open(&self) -> bool {
        self.monitor_stream_open.load(Ordering::Relaxed)
    }

    pub fn set_monitor_stream_open(&self, open: bool) {
        self.monitor_stream_open.store(open, Ordering::Relaxed);
    }

    pub fn set_monitor_gain_db(&self, gain_db: f32) {
        let clamped = clamp_monitor_gain_db(gain_db);
        self.monitor_gain_db_bits
            .store(clamped.to_bits(), Ordering::Relaxed);
        self.monitor_gain_linear_bits
            .store(db_to_linear(clamped).to_bits(), Ordering::Relaxed);
    }

    pub fn monitor_gain_db(&self) -> f32 {
        f32::from_bits(self.monitor_gain_db_bits.load(Ordering::Relaxed))
    }

    pub fn monitor_gain_linear(&self) -> f32 {
        f32::from_bits(self.monitor_gain_linear_bits.load(Ordering::Relaxed))
    }

    /// True while the monitor stream must be open: voice monitoring or source monitoring is on.
    pub fn monitor_needed(&self) -> bool {
        self.monitor_enabled() || self.post_monitor_enabled.load(Ordering::Relaxed)
    }

    // --- post-chain mix ----------------------------------------------------------------------

    pub fn set_post_chain_config(&self, config: PostChainConfig) {
        let config = config.sanitised();
        self.post_monitor_enabled
            .store(config.monitor_enabled, Ordering::Relaxed);
        self.post_cable_gain_bits
            .store(config.cable_gain.to_bits(), Ordering::Relaxed);
        self.post_monitor_gain_bits
            .store(config.monitor_gain.to_bits(), Ordering::Relaxed);
        self.duck_enabled
            .store(config.duck_enabled, Ordering::Relaxed);
        self.duck_depth_db_bits
            .store(config.duck_depth_db.to_bits(), Ordering::Relaxed);
        self.duck_attack_ms_bits
            .store(config.duck_attack_ms.to_bits(), Ordering::Relaxed);
        self.duck_release_ms_bits
            .store(config.duck_release_ms.to_bits(), Ordering::Relaxed);
    }

    pub fn post_chain_config(&self) -> PostChainConfig {
        let load = |bits: &AtomicU32| f32::from_bits(bits.load(Ordering::Relaxed));
        PostChainConfig {
            cable_gain: load(&self.post_cable_gain_bits),
            monitor_gain: load(&self.post_monitor_gain_bits),
            monitor_enabled: self.post_monitor_enabled.load(Ordering::Relaxed),
            duck_enabled: self.duck_enabled.load(Ordering::Relaxed),
            duck_depth_db: load(&self.duck_depth_db_bits),
            duck_attack_ms: load(&self.duck_attack_ms_bits),
            duck_release_ms: load(&self.duck_release_ms_bits),
        }
    }

    /// The mix settings for the next block: the monitor gains are zero for whatever is not
    /// being monitored.
    pub fn post_mix_settings(&self) -> PostMixSettings {
        let config = self.post_chain_config();
        PostMixSettings {
            cable_source_gain: config.cable_gain,
            monitor_source_gain: if config.monitor_enabled {
                config.monitor_gain
            } else {
                0.0
            },
            monitor_voice_gain: if self.monitor_enabled() && !self.feedback_ducked() {
                self.monitor_gain_linear()
            } else {
                0.0
            },
            cable_source_muted: self.silence_source_when_muted.load(Ordering::Relaxed)
                && (self.software_muted.load(Ordering::Relaxed) || self.hardware_muted()),
            duck: DuckSettings {
                enabled: config.duck_enabled,
                gain: db_to_linear(-config.duck_depth_db),
                attack_ms: config.duck_attack_ms,
                release_ms: config.duck_release_ms,
            },
        }
    }

    // --- feedback ----------------------------------------------------------------------------

    pub fn feedback_auto_duck(&self) -> bool {
        self.feedback_auto_duck.load(Ordering::Relaxed)
    }

    pub fn set_feedback_auto_duck(&self, enabled: bool) {
        self.feedback_auto_duck.store(enabled, Ordering::Relaxed);
    }

    pub fn feedback_detected(&self) -> bool {
        self.feedback_detected.load(Ordering::Relaxed)
    }

    pub fn feedback_ducked(&self) -> bool {
        self.feedback_ducked.load(Ordering::Relaxed)
    }

    /// Watcher side: feedback was recognised; cuts the monitored voice when auto-duck is on.
    pub fn raise_feedback(&self) {
        self.feedback_detected.store(true, Ordering::Relaxed);
        if self.feedback_auto_duck() {
            self.feedback_ducked.store(true, Ordering::Relaxed);
        }
    }

    /// Clears the warning and restores the monitored voice; the watcher restarts its analysis.
    pub fn acknowledge_feedback(&self) {
        self.feedback_detected.store(false, Ordering::Relaxed);
        self.feedback_ducked.store(false, Ordering::Relaxed);
        self.feedback_ack.store(true, Ordering::Relaxed);
    }

    /// Watcher side: true once after an acknowledgement.
    pub fn take_feedback_ack(&self) -> bool {
        self.feedback_ack.swap(false, Ordering::Relaxed)
    }

    // --- capture facts -----------------------------------------------------------------------

    pub fn hardware_muted(&self) -> bool {
        self.hardware_muted.load(Ordering::Relaxed)
    }

    pub fn set_hardware_muted(&self, muted: bool) {
        self.hardware_muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_software_muted(&self, muted: bool) {
        self.software_muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_silence_source_when_muted(&self, silence: bool) {
        self.silence_source_when_muted
            .store(silence, Ordering::Relaxed);
    }

    pub fn capture_period_frames(&self) -> u32 {
        self.capture_period_frames.load(Ordering::Acquire)
    }

    pub fn set_capture_period_frames(&self, frames: u32) {
        self.capture_period_frames.store(frames, Ordering::Release);
    }

    pub fn processor_latency_frames(&self) -> u32 {
        self.processor_latency_frames.load(Ordering::Relaxed)
    }

    pub fn set_processor_latency_frames(&self, frames: u32) {
        self.processor_latency_frames
            .store(frames, Ordering::Relaxed);
    }

    pub fn record_captured_frames(&self, frames: u64) {
        self.captured_frames.fetch_add(frames, Ordering::Relaxed);
    }

    pub fn captured_frames(&self) -> u64 {
        self.captured_frames.load(Ordering::Relaxed)
    }

    /// Notes that the processed voice was audible in the block just captured.
    pub fn mark_voice_activity(&self) {
        self.voice_activity_frame
            .store(self.captured_frames(), Ordering::Relaxed);
    }

    /// Captured frames since the processed voice was last audible.
    pub fn quiet_frames(&self) -> u64 {
        self.captured_frames()
            .saturating_sub(self.voice_activity_frame.load(Ordering::Relaxed))
    }

    pub fn record_capture_discontinuity(&self) {
        self.capture_discontinuities.fetch_add(1, Ordering::Relaxed);
    }

    pub fn capture_discontinuities(&self) -> u64 {
        self.capture_discontinuities.load(Ordering::Relaxed)
    }

    /// Notes that a capture burst of `frames` frames was queued on the output rings at `at`.
    pub fn record_capture_burst(&self, frames: u32, at: Instant) {
        let nanos = at.saturating_duration_since(self.capture_epoch).as_nanos();
        self.capture_burst_frames.store(frames, Ordering::Relaxed);
        self.capture_burst_nanos
            .store(u64::try_from(nanos).unwrap_or(u64::MAX), Ordering::Release);
    }

    /// Frames of the last capture burst a steady producer would not have delivered by `now`
    /// (zero before the first burst). The output threads leave them out of their fill level.
    pub fn capture_lead_frames(&self, now: Instant) -> f64 {
        let burst_nanos = self.capture_burst_nanos.load(Ordering::Acquire);
        let frames = self.capture_burst_frames.load(Ordering::Relaxed);
        let now_nanos = now.saturating_duration_since(self.capture_epoch).as_nanos();
        let elapsed_nanos = now_nanos.saturating_sub(u128::from(burst_nanos));
        let elapsed_seconds = elapsed_nanos as f64 / NANOS_PER_SECOND;
        producer_lead_frames(frames, elapsed_seconds, ENGINE_SAMPLE_RATE)
    }
}

const NANOS_PER_SECOND: f64 = 1.0e9;

#[cfg(test)]
mod tests {
    use super::*;

    fn audible_report() -> PullReport {
        PullReport {
            audible: true,
            just_primed: false,
            startup_discarded_frames: 0,
            resync_discarded_frames: 0,
            underrun_frames: 0,
            smoothed_fill_frames: 576.0,
            ratio: 1.0002,
        }
    }

    #[test]
    fn the_state_is_published_by_the_supervisor() {
        let shared = SharedState::new(false, 0.0);
        assert_eq!(shared.engine_state(), EngineState::Starting);
        shared.set_state(EngineState::Reconnecting);
        assert_eq!(shared.engine_state(), EngineState::Reconnecting);
        shared.set_reconnections(3);
        assert_eq!(shared.reconnections(), 3);
    }

    #[test]
    fn path_snapshot_reflects_pulls() {
        let counters = PathCounters::default();
        counters.record_pull(&audible_report(), true);
        let mut starved = audible_report();
        starved.underrun_frames = 12;
        starved.resync_discarded_frames = 30;
        counters.record_pull(&starved, false);
        counters.record_overrun(5);
        let snapshot = counters.snapshot();
        assert!(!snapshot.primed);
        assert_eq!(snapshot.ring_fill_frames, 576.0);
        assert!((snapshot.resample_ratio - 1.0002).abs() < 1e-12);
        assert_eq!(snapshot.underruns, 1);
        assert_eq!(snapshot.underrun_frames, 12);
        assert_eq!(snapshot.overrun_frames, 35);
    }

    #[test]
    fn priming_pulls_do_not_overwrite_the_gauges() {
        let counters = PathCounters::default();
        counters.record_pull(&audible_report(), true);
        let mut priming = audible_report();
        priming.audible = false;
        priming.smoothed_fill_frames = 0.0;
        counters.record_pull(&priming, false);
        assert_eq!(counters.snapshot().ring_fill_frames, 576.0);
    }

    #[test]
    fn monitor_gain_is_clamped_and_mirrored_in_linear() {
        let shared = SharedState::new(true, 100.0);
        assert_eq!(shared.monitor_gain_db(), crate::config::MAX_MONITOR_GAIN_DB);
        shared.set_monitor_gain_db(-6.0);
        assert!((shared.monitor_gain_linear() - 0.501_187).abs() < 1e-4);
        shared.set_monitor_gain_db(f32::NAN);
        assert_eq!(shared.monitor_gain_db(), crate::config::MIN_MONITOR_GAIN_DB);
    }

    #[test]
    fn the_capture_lead_follows_the_last_burst() {
        use std::time::Duration;
        let shared = SharedState::new(false, 0.0);
        let start = Instant::now();
        assert_eq!(shared.capture_lead_frames(start), 0.0, "no burst yet");
        shared.record_capture_burst(480, start);
        assert_eq!(shared.capture_lead_frames(start), 480.0);
        let half = shared.capture_lead_frames(start + Duration::from_millis(5));
        assert!((half - 240.0).abs() < 1e-6, "{half}");
        assert_eq!(
            shared.capture_lead_frames(start + Duration::from_millis(50)),
            0.0
        );
    }

    #[test]
    fn cable_fallback_is_recorded_once_set() {
        let shared = SharedState::new(false, 0.0);
        assert_eq!(shared.cable_fallback_hresult(), None);
        shared.record_cable_fallback(0x8889_000A);
        assert_eq!(shared.cable_fallback_hresult(), Some(0x8889_000A));
        shared.clear_cable_fallback();
        assert_eq!(shared.cable_fallback_hresult(), None);
    }

    #[test]
    fn the_monitor_is_needed_for_voice_or_source_monitoring() {
        let shared = SharedState::new(false, 0.0);
        assert!(!shared.monitor_needed());
        shared.set_post_chain_config(PostChainConfig {
            monitor_enabled: true,
            ..PostChainConfig::default()
        });
        assert!(shared.monitor_needed());
        assert!(!shared.monitor_enabled(), "voice monitoring stays off");
        shared.set_post_chain_config(PostChainConfig::default());
        assert!(!shared.monitor_needed());
        shared.set_monitor_enabled(true);
        assert!(shared.monitor_needed());
    }

    #[test]
    fn mix_settings_zero_the_gain_of_whatever_is_not_monitored() {
        let shared = SharedState::new(false, -6.0);
        shared.set_post_chain_config(PostChainConfig {
            cable_gain: 0.5,
            monitor_gain: 2.0,
            monitor_enabled: true,
            duck_enabled: true,
            duck_depth_db: 20.0,
            ..PostChainConfig::default()
        });
        let settings = shared.post_mix_settings();
        assert_eq!(settings.cable_source_gain, 0.5);
        assert_eq!(settings.monitor_source_gain, 2.0);
        assert_eq!(settings.monitor_voice_gain, 0.0);
        assert!(settings.duck.enabled);
        assert!((settings.duck.gain - 0.1).abs() < 1e-6);

        shared.set_monitor_enabled(true);
        shared.set_post_chain_config(PostChainConfig::default());
        let settings = shared.post_mix_settings();
        assert_eq!(settings.monitor_source_gain, 0.0);
        assert!((settings.monitor_voice_gain - 0.501_187).abs() < 1e-4);
        assert!(!settings.duck.enabled);
    }

    #[test]
    fn the_post_chain_config_is_clamped_when_stored() {
        let shared = SharedState::new(false, 0.0);
        shared.set_post_chain_config(PostChainConfig {
            cable_gain: 100.0,
            duck_depth_db: f32::NAN,
            ..PostChainConfig::default()
        });
        let stored = shared.post_chain_config();
        assert_eq!(stored.cable_gain, crate::post_chain::MAX_SOURCE_GAIN);
        assert_eq!(
            stored.duck_depth_db,
            PostChainConfig::default().duck_depth_db
        );
    }

    #[test]
    fn detected_feedback_cuts_the_monitored_voice_until_acknowledged() {
        let shared = SharedState::new(true, 0.0);
        assert!(shared.post_mix_settings().monitor_voice_gain > 0.0);
        shared.raise_feedback();
        assert!(shared.feedback_detected() && shared.feedback_ducked());
        assert_eq!(shared.post_mix_settings().monitor_voice_gain, 0.0);
        shared.acknowledge_feedback();
        assert!(!shared.feedback_detected() && !shared.feedback_ducked());
        assert!(shared.post_mix_settings().monitor_voice_gain > 0.0);
        assert!(shared.take_feedback_ack());
        assert!(!shared.take_feedback_ack());
    }

    #[test]
    fn without_auto_duck_the_warning_leaves_the_voice_audible() {
        let shared = SharedState::new(true, 0.0);
        shared.set_feedback_auto_duck(false);
        shared.raise_feedback();
        assert!(shared.feedback_detected() && !shared.feedback_ducked());
        assert!(shared.post_mix_settings().monitor_voice_gain > 0.0);
    }
}
