//! The engine: starts the real-time threads, exposes runtime controls and a status snapshot.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

use fs_dsp::processor::Processor;
use rtrb::RingBuffer;

use crate::config::{EngineConfig, resolve_devices};
use crate::device_scan::list_devices;
use crate::drift::RING_CAPACITY_FRAMES;
use crate::error::{EngineError, Result, describe_hresult};
use crate::events::EngineEvent;
use crate::latency::path_latency_ms;
use crate::shared::SharedState;
use crate::status::{EngineStatus, LatencyEstimate, StreamFailure, StreamInfo, StreamRole};
use crate::threads::cable::{self, CableArgs};
use crate::threads::capture::{self, CaptureArgs};
use crate::threads::monitor::{self, MonitorArgs};
use crate::threads::{SetupMessage, watcher};

/// How long `Engine::start` waits for every stream to be opened.
const SETUP_TIMEOUT: Duration = Duration::from_secs(10);
/// Granularity at which the setup wait also checks for a failed thread.
const SETUP_POLL: Duration = Duration::from_millis(50);

/// Parameters of the opened streams, as last reported by their threads.
#[derive(Debug, Default, Clone)]
pub(crate) struct StreamInfos {
    pub capture: Option<StreamInfo>,
    pub cable: Option<StreamInfo>,
    pub monitor: Option<StreamInfo>,
}

impl StreamInfos {
    fn record(&mut self, info: StreamInfo) {
        match info.role {
            StreamRole::Capture => self.capture = Some(info),
            StreamRole::Cable => self.cable = Some(info),
            StreamRole::Monitor => self.monitor = Some(info),
        }
    }
}

struct Control {
    setup_messages: Receiver<SetupMessage>,
    infos: StreamInfos,
}

/// A running audio engine. Dropping it stops every stream cleanly.
pub struct Engine {
    shared: Arc<SharedState>,
    threads: Vec<JoinHandle<()>>,
    monitor_thread: Option<Thread>,
    monitor_available: bool,
    events: Receiver<EngineEvent>,
    control: Mutex<Control>,
}

impl Engine {
    /// Opens the devices, starts the real-time threads and returns once every stream is open.
    ///
    /// The monitor stream is only opened here when `config.monitor_enabled` is set; otherwise it
    /// opens the first time monitoring is switched on.
    pub fn start(config: EngineConfig, processor: Box<dyn Processor>) -> Result<Self> {
        config.validate()?;
        let devices = list_devices()?;
        let resolved = resolve_devices(&config, &devices)?;
        let monitor_available = resolved.monitor.is_some();
        let monitor_at_start = config.monitor_enabled && monitor_available;
        let shared = Arc::new(SharedState::new(monitor_at_start, config.monitor_gain_db));

        let (setup_sender, setup_messages) = mpsc::channel();
        let (event_sender, events) = mpsc::channel();
        let mut engine = Self {
            shared: Arc::clone(&shared),
            threads: Vec::new(),
            monitor_thread: None,
            monitor_available,
            events,
            control: Mutex::new(Control {
                setup_messages,
                infos: StreamInfos::default(),
            }),
        };

        let (cable_producer, cable_ring) = RingBuffer::new(RING_CAPACITY_FRAMES);
        let monitor_ring = resolved
            .monitor
            .as_ref()
            .map(|_| RingBuffer::new(RING_CAPACITY_FRAMES));
        let (monitor_producer, monitor_consumer) = match monitor_ring {
            Some((producer, consumer)) => (Some(producer), Some(consumer)),
            None => (None, None),
        };

        engine.threads.push(cable::spawn(CableArgs {
            shared: Arc::clone(&shared),
            endpoint: resolved.cable.clone(),
            ring: cable_ring,
            setup: setup_sender.clone(),
        })?);
        if let (Some(endpoint), Some(ring)) = (resolved.monitor.clone(), monitor_consumer) {
            let handle = monitor::spawn(MonitorArgs {
                shared: Arc::clone(&shared),
                endpoint,
                ring,
                setup: setup_sender.clone(),
            })?;
            engine.monitor_thread = Some(handle.thread().clone());
            engine.threads.push(handle);
        }
        engine.threads.push(capture::spawn(CaptureArgs {
            shared: Arc::clone(&shared),
            endpoint: resolved.capture.clone(),
            processor,
            cable: cable_producer,
            monitor: monitor_producer,
            setup: setup_sender,
        })?);
        engine
            .threads
            .push(watcher::spawn(Arc::clone(&shared), event_sender)?);

        let mut expected = vec![StreamRole::Capture, StreamRole::Cable];
        if monitor_at_start {
            expected.push(StreamRole::Monitor);
        }
        engine.wait_for_setup(&expected)?;

        shared.mark_running();
        shared.open_start_gate();
        Ok(engine)
    }

    /// Waits until every expected stream reported its parameters.
    fn wait_for_setup(&self, expected: &[StreamRole]) -> Result<()> {
        let mut control = self.control.lock().unwrap_or_else(PoisonError::into_inner);
        let Control {
            setup_messages,
            infos,
        } = &mut *control;
        collect_setup(setup_messages, &self.shared, expected, SETUP_TIMEOUT, infos)
    }

    /// Turns monitoring on or off without clicks. A no-op when there is no monitor device.
    pub fn set_monitor_enabled(&self, enabled: bool) {
        if !self.monitor_available {
            return;
        }
        self.shared.set_monitor_enabled(enabled);
        if let Some(thread) = &self.monitor_thread {
            thread.unpark();
        }
    }

    /// Sets the monitor gain, clamped to the accepted range.
    pub fn set_monitor_gain_db(&self, gain_db: f32) {
        self.shared.set_monitor_gain_db(gain_db);
    }

    /// Events from the watcher thread; poll with `try_recv` or `recv_timeout`.
    pub fn events(&self) -> &Receiver<EngineEvent> {
        &self.events
    }

    /// Snapshot of the engine. Levels cover the time since the previous call.
    pub fn status(&self) -> EngineStatus {
        let infos = {
            let mut control = self.control.lock().unwrap_or_else(PoisonError::into_inner);
            let Control {
                setup_messages,
                infos,
            } = &mut *control;
            for message in setup_messages.try_iter() {
                if let SetupMessage::Opened(info) = message {
                    infos.record(info);
                }
            }
            infos.clone()
        };
        status_snapshot(&self.shared, &infos, self.monitor_available)
    }

    /// Stops every stream and waits for the threads to finish.
    pub fn stop(self) {
        drop(self);
    }

    fn shutdown(&mut self) {
        self.shared.request_stop();
        if let Some(thread) = &self.monitor_thread {
            thread.unpark();
        }
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Collects the setup reports of the threads; fails on the first error, timeout or dead thread.
pub(crate) fn collect_setup(
    messages: &Receiver<SetupMessage>,
    shared: &SharedState,
    expected: &[StreamRole],
    timeout: Duration,
    infos: &mut StreamInfos,
) -> Result<()> {
    let deadline = Instant::now() + timeout;
    let mut pending: Vec<StreamRole> = expected.to_vec();
    while let Some(&waiting_for) = pending.first() {
        let slice = deadline
            .saturating_duration_since(Instant::now())
            .min(SETUP_POLL);
        match messages.recv_timeout(slice) {
            Ok(SetupMessage::Opened(info)) => {
                pending.retain(|role| *role != info.role);
                infos.record(info);
            }
            Ok(SetupMessage::Failed { error, .. }) => return Err(error),
            Err(RecvTimeoutError::Timeout) => {
                if let Some(record) = shared.fatal_record() {
                    return Err(EngineError::ThreadEnded { role: record.role });
                }
                if Instant::now() >= deadline {
                    return Err(EngineError::SetupTimeout { role: waiting_for });
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(EngineError::ThreadEnded { role: waiting_for });
            }
        }
    }
    Ok(())
}

/// Builds the status from atomics and the known stream parameters (pure, hardware independent).
pub(crate) fn status_snapshot(
    shared: &SharedState,
    infos: &StreamInfos,
    monitor_available: bool,
) -> EngineStatus {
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
        failure: shared.fatal_record().map(|record| StreamFailure {
            stream: record.role,
            hresult: record.hresult,
            description: describe_hresult(record.hresult),
        }),
        capture: infos.capture.clone(),
        cable: infos.cable.clone(),
        monitor: infos.monitor.clone(),
        monitor_available,
        monitor_enabled: shared.monitor_enabled(),
        monitor_stream_open,
        monitor_gain_db: shared.monitor_gain_db(),
        input: shared.input_meter.take(),
        output: shared.output_meter.take(),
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

    fn infos() -> StreamInfos {
        StreamInfos {
            capture: Some(info(StreamRole::Capture, StreamMode::Shared, 480, 960)),
            cable: Some(info(StreamRole::Cable, StreamMode::Exclusive, 96, 96)),
            monitor: None,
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
    fn snapshot_combines_atomics_and_stream_info() {
        let shared = SharedState::new(false, -6.0);
        shared.mark_running();
        shared.cable.record_pull(&primed_report(576.0), true);
        shared.set_hardware_muted(true);
        shared.record_captured_frames(4_800);
        shared.set_processor_latency_frames(0);
        shared.input_meter.record(&[0.5, -0.5]);

        let status = status_snapshot(&shared, &infos(), true);
        assert_eq!(status.state, EngineState::Running);
        assert!(status.failure.is_none());
        assert!(status.hardware_muted);
        assert_eq!(status.captured_frames, 4_800);
        assert_eq!(status.input.peak, 0.5);
        assert_eq!(status.cable_path.ring_fill_frames, 576.0);
        assert!((status.monitor_gain_db + 6.0).abs() < 1e-6);
        // 480 + 576 + 96 frames at 48 kHz = 24 ms.
        assert!((status.latency.cable_ms.unwrap() - 24.0).abs() < 1e-9);
        assert!(status.latency.monitor_ms.is_none());
    }

    #[test]
    fn snapshot_reports_the_failure() {
        let shared = SharedState::new(false, 0.0);
        shared.record_fatal(StreamRole::Cable, 0x8889_0004);
        let status = status_snapshot(&shared, &infos(), false);
        assert_eq!(status.state, EngineState::Failed);
        let failure = status.failure.unwrap();
        assert_eq!(failure.stream, StreamRole::Cable);
        assert_eq!(failure.hresult, 0x8889_0004);
        assert!(!status.monitor_available);
    }

    #[test]
    fn monitor_latency_needs_an_open_primed_stream() {
        let shared = SharedState::new(true, 0.0);
        let mut known = infos();
        known.monitor = Some(info(StreamRole::Monitor, StreamMode::Shared, 480, 1_056));
        shared.monitor.record_pull(&primed_report(576.0), true);
        assert!(
            status_snapshot(&shared, &known, true)
                .latency
                .monitor_ms
                .is_none()
        );
        shared.set_monitor_stream_open(true);
        // 480 + 576 + 480 frames = 32 ms.
        let latency = status_snapshot(&shared, &known, true).latency.monitor_ms;
        assert!((latency.unwrap() - 32.0).abs() < 1e-9);
    }

    #[test]
    fn setup_succeeds_when_every_expected_stream_reports() {
        let shared = SharedState::new(false, 0.0);
        let (sender, receiver) = mpsc::channel();
        sender
            .send(SetupMessage::Opened(info(
                StreamRole::Cable,
                StreamMode::Exclusive,
                96,
                96,
            )))
            .unwrap();
        sender
            .send(SetupMessage::Opened(info(
                StreamRole::Capture,
                StreamMode::Shared,
                480,
                960,
            )))
            .unwrap();
        let mut collected = StreamInfos::default();
        collect_setup(
            &receiver,
            &shared,
            &[StreamRole::Capture, StreamRole::Cable],
            Duration::from_secs(1),
            &mut collected,
        )
        .unwrap();
        assert!(collected.capture.is_some() && collected.cable.is_some());
    }

    #[test]
    fn setup_returns_the_first_thread_error() {
        let shared = SharedState::new(false, 0.0);
        let (sender, receiver) = mpsc::channel();
        sender
            .send(SetupMessage::Failed {
                error: EngineError::NoCableDevice,
            })
            .unwrap();
        let result = collect_setup(
            &receiver,
            &shared,
            &[StreamRole::Capture, StreamRole::Cable],
            Duration::from_secs(1),
            &mut StreamInfos::default(),
        );
        assert!(matches!(result, Err(EngineError::NoCableDevice)));
    }

    #[test]
    fn setup_times_out_naming_the_missing_stream() {
        let shared = SharedState::new(false, 0.0);
        let (_sender, receiver) = mpsc::channel();
        let result = collect_setup(
            &receiver,
            &shared,
            &[StreamRole::Capture],
            Duration::from_millis(60),
            &mut StreamInfos::default(),
        );
        assert!(matches!(
            result,
            Err(EngineError::SetupTimeout {
                role: StreamRole::Capture
            })
        ));
    }

    #[test]
    fn setup_notices_a_thread_that_died() {
        let shared = SharedState::new(false, 0.0);
        shared.record_fatal(StreamRole::Capture, 0x8000_4005);
        let (_sender, receiver) = mpsc::channel();
        let result = collect_setup(
            &receiver,
            &shared,
            &[StreamRole::Cable],
            Duration::from_secs(5),
            &mut StreamInfos::default(),
        );
        assert!(matches!(
            result,
            Err(EngineError::ThreadEnded {
                role: StreamRole::Capture
            })
        ));
    }

    #[test]
    fn setup_fails_when_every_sender_is_gone() {
        let shared = SharedState::new(false, 0.0);
        let (sender, receiver) = mpsc::channel::<SetupMessage>();
        drop(sender);
        let result = collect_setup(
            &receiver,
            &shared,
            &[StreamRole::Cable],
            Duration::from_secs(5),
            &mut StreamInfos::default(),
        );
        assert!(matches!(
            result,
            Err(EngineError::ThreadEnded {
                role: StreamRole::Cable
            })
        ));
    }
}
