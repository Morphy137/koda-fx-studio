//! What the supervisor publishes for `Engine::status()`, and the status snapshot built from it.
//!
//! The supervisor (a non-real-time thread) is the only writer; the lock is held for a clone or a
//! swap, never across anything slow, and no real-time thread touches it.

use std::sync::{Mutex, PoisonError};

use crate::error::describe_hresult;
use crate::latency::path_latency_ms;
use crate::shared::SharedState;
use crate::status::{
    EngineStatus, FeedbackStatus, LatencyEstimate, MonitorAvailability, ReconnectReason,
    StreamFailure, StreamInfo, StreamRole,
};

/// Parameters of the opened streams, as last reported by their threads.
#[derive(Debug, Default, Clone)]
pub(crate) struct StreamInfos {
    pub capture: Option<StreamInfo>,
    pub cable: Option<StreamInfo>,
    pub monitor: Option<StreamInfo>,
}

impl StreamInfos {
    pub fn record(&mut self, info: StreamInfo) {
        match info.role {
            StreamRole::Capture => self.capture = Some(info),
            StreamRole::Cable => self.cable = Some(info),
            StreamRole::Monitor => self.monitor = Some(info),
        }
    }
}

/// The supervisor's view of the engine that is not an atomic.
#[derive(Debug, Default, Clone)]
pub(crate) struct PublishedState {
    pub infos: StreamInfos,
    pub monitor_availability: MonitorAvailability,
    pub reconnect_reason: Option<ReconnectReason>,
    /// Set only for the unrecoverable failure (the processor was lost).
    pub failure: Option<StreamFailure>,
}

#[derive(Debug, Default)]
pub(crate) struct Published {
    state: Mutex<PublishedState>,
}

impl Published {
    pub fn replace(&self, state: PublishedState) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }

    pub fn snapshot(&self) -> PublishedState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Builds the status from atomics and the published state (pure, hardware independent).
pub(crate) fn status_snapshot(shared: &SharedState, published: &PublishedState) -> EngineStatus {
    build_status(shared, published, false)
}

pub(crate) fn take_status_snapshot(
    shared: &SharedState,
    published: &PublishedState,
) -> EngineStatus {
    build_status(shared, published, true)
}

fn build_status(shared: &SharedState, published: &PublishedState, consume: bool) -> EngineStatus {
    let infos = &published.infos;
    let cable_path = shared.cable.snapshot();
    let monitor_path = shared.monitor.snapshot();
    let processor_latency_frames = shared.processor_latency_frames();
    let monitor_stream_open = shared.monitor_stream_open();

    let cable_ms = match (&infos.capture, &infos.cable) {
        (Some(capture), Some(cable)) => {
            path_latency_ms(capture, processor_latency_frames, cable, &cable_path)
        }
        _ => None,
    };
    let monitor_ms = match (&infos.capture, &infos.monitor) {
        (Some(capture), Some(monitor)) if monitor_stream_open => {
            path_latency_ms(capture, processor_latency_frames, monitor, &monitor_path)
        }
        _ => None,
    };

    EngineStatus {
        state: shared.engine_state(),
        failure: published.failure.clone(),
        capture: infos.capture.clone(),
        cable: infos.cable.clone(),
        monitor: infos.monitor.clone(),
        monitor_available: published.monitor_availability != MonitorAvailability::Unavailable,
        monitor_enabled: shared.monitor_enabled(),
        monitor_stream_open,
        monitor_gain_db: shared.monitor_gain_db(),
        input: if consume {
            shared.input_meter.take()
        } else {
            shared.input_meter.peek()
        },
        output: if consume {
            shared.output_meter.take()
        } else {
            shared.output_meter.peek()
        },
        hardware_muted: shared.hardware_muted(),
        cable_path,
        monitor_path,
        captured_frames: shared.captured_frames(),
        capture_discontinuities: shared.capture_discontinuities(),
        processor_latency_frames,
        latency: LatencyEstimate {
            cable_ms,
            monitor_ms,
        },
        reconnect_reason: published.reconnect_reason.clone(),
        reconnections: shared.reconnections(),
        monitor_availability: published.monitor_availability,
        feedback: FeedbackStatus {
            detected: shared.feedback_detected(),
            ducked: shared.feedback_ducked(),
            auto_duck: shared.feedback_auto_duck(),
        },
    }
}

/// The failure published when the processor is lost.
pub(crate) fn processor_lost_failure(hresult: u32) -> StreamFailure {
    StreamFailure {
        stream: StreamRole::Capture,
        hresult,
        description: format!(
            "the audio processor was lost with the capture thread ({})",
            describe_hresult(hresult)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drift::PullReport;
    use crate::status::{EngineState, SampleFormat, StreamMode};

    fn info(role: StreamRole, mode: StreamMode, period: u32, buffer: u32) -> StreamInfo {
        StreamInfo {
            role,
            device_id: "id".to_owned(),
            device_name: "name".to_owned(),
            mode,
            sample_rate: 48_000,
            channels: 2,
            sample_format: SampleFormat::Float32,
            period_frames: period,
            buffer_frames: buffer,
        }
    }

    fn running_state(monitor_availability: MonitorAvailability) -> PublishedState {
        PublishedState {
            infos: StreamInfos {
                capture: Some(info(StreamRole::Capture, StreamMode::Shared, 480, 960)),
                cable: Some(info(StreamRole::Cable, StreamMode::Exclusive, 96, 96)),
                monitor: None,
            },
            monitor_availability,
            ..PublishedState::default()
        }
    }

    fn primed_report(fill: f32) -> PullReport {
        PullReport {
            audible: true,
            just_primed: false,
            startup_discarded_frames: 0,
            resync_discarded_frames: 0,
            underrun_frames: 0,
            smoothed_fill_frames: fill,
            ratio: 1.0001,
        }
    }

    #[test]
    fn observation_does_not_consume_meter_window() {
        let shared = SharedState::new(false, 0.0);
        shared.input_meter.record(&[0.5, -0.5]);
        shared.output_meter.record(&[0.25, -0.25]);
        let state = running_state(MonitorAvailability::Available);
        for _ in 0..3 {
            let observed = status_snapshot(&shared, &state);
            assert_eq!(observed.input.peak, 0.5);
            assert_eq!(observed.input.rms, 0.5);
            assert_eq!(observed.output.peak, 0.25);
            assert_eq!(observed.output.rms, 0.25);
        }
        let drained = take_status_snapshot(&shared, &state);
        assert_eq!(drained.input.peak, 0.5);
        assert_eq!(drained.input.rms, 0.5);
        assert_eq!(drained.output.peak, 0.25);
        assert_eq!(drained.output.rms, 0.25);
        assert_eq!(take_status_snapshot(&shared, &state).input.peak, 0.0);
    }

    #[test]
    fn snapshot_combines_atomics_and_stream_info() {
        let shared = SharedState::new(false, -6.0);
        shared.set_state(EngineState::Running);
        shared.cable.record_pull(&primed_report(576.0), true);
        shared.set_hardware_muted(true);
        shared.record_captured_frames(4_800);
        shared.set_processor_latency_frames(0);
        shared.input_meter.record(&[0.5, -0.5]);

        let status = status_snapshot(&shared, &running_state(MonitorAvailability::Available));
        assert_eq!(status.state, EngineState::Running);
        assert!(status.failure.is_none());
        assert!(status.reconnect_reason.is_none());
        assert_eq!(status.reconnections, 0);
        assert!(status.hardware_muted);
        assert_eq!(status.captured_frames, 4_800);
        assert_eq!(status.input.peak, 0.5);
        assert_eq!(status.cable_path.ring_fill_frames, 576.0);
        assert!((status.monitor_gain_db + 6.0).abs() < 1e-6);
        // 480 + 576 + 96 frames at 48 kHz = 24 ms.
        assert!((status.latency.cable_ms.unwrap() - 24.0).abs() < 1e-9);
        assert!(status.latency.monitor_ms.is_none());
        assert!(status.monitor_available);
    }

    #[test]
    fn snapshot_reports_the_unrecoverable_failure() {
        let shared = SharedState::new(false, 0.0);
        shared.set_state(EngineState::Failed);
        let mut state = running_state(MonitorAvailability::Unavailable);
        state.failure = Some(processor_lost_failure(0x8000_4005));
        let status = status_snapshot(&shared, &state);
        assert_eq!(status.state, EngineState::Failed);
        let failure = status.failure.unwrap();
        assert_eq!(failure.stream, StreamRole::Capture);
        assert_eq!(failure.hresult, 0x8000_4005);
        assert!(!status.monitor_available);
    }

    #[test]
    fn snapshot_reports_reconnecting_with_the_reason_and_the_counter() {
        let shared = SharedState::new(false, 0.0);
        shared.set_state(EngineState::Reconnecting);
        shared.set_reconnections(2);
        let state = PublishedState {
            reconnect_reason: Some(ReconnectReason::DevicesChanged),
            ..PublishedState::default()
        };
        let status = status_snapshot(&shared, &state);
        assert_eq!(status.state, EngineState::Reconnecting);
        assert_eq!(
            status.reconnect_reason,
            Some(ReconnectReason::DevicesChanged)
        );
        assert_eq!(status.reconnections, 2);
        assert!(status.capture.is_none() && status.cable.is_none());
    }

    #[test]
    fn a_recovering_monitor_still_counts_as_available() {
        let shared = SharedState::new(false, 0.0);
        let status = status_snapshot(&shared, &running_state(MonitorAvailability::Recovering));
        assert!(status.monitor_available);
        assert_eq!(status.monitor_availability, MonitorAvailability::Recovering);
    }

    #[test]
    fn monitor_latency_needs_an_open_primed_stream() {
        let shared = SharedState::new(true, 0.0);
        let mut state = running_state(MonitorAvailability::Available);
        state.infos.monitor = Some(info(StreamRole::Monitor, StreamMode::Shared, 480, 1_056));
        shared.monitor.record_pull(&primed_report(576.0), true);
        assert!(
            status_snapshot(&shared, &state)
                .latency
                .monitor_ms
                .is_none()
        );
        shared.set_monitor_stream_open(true);
        // 480 + 576 + 480 frames = 32 ms.
        let latency = status_snapshot(&shared, &state).latency.monitor_ms;
        assert!((latency.unwrap() - 32.0).abs() < 1e-9);
    }

    #[test]
    fn the_published_state_is_replaced_and_read_back() {
        let published = Published::default();
        published.replace(running_state(MonitorAvailability::Available));
        let state = published.snapshot();
        assert_eq!(state.monitor_availability, MonitorAvailability::Available);
        assert!(state.infos.capture.is_some());
    }
}
