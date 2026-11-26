//! The real backend: spawns the real-time threads of a session and takes them down again.
//!
//! Streams are opened by the threads themselves (COM interfaces are apartment-bound and the
//! threads register with MMCSS); this module only spawns, supervises and joins them. All of it
//! runs on the supervisor thread, never on a real-time thread.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use fs_dsp::processor::Processor;
use rtrb::{Consumer, RingBuffer};
use windows::Win32::Media::Audio::IMMDeviceEnumerator;

use super::backend::{SessionBackend, StartFailure, StreamFault, VoiceOpened};
use crate::device_scan::list_devices_on;
use crate::devices::DeviceInfo;
use crate::drift::RING_CAPACITY_FRAMES;
use crate::error::{EngineError, Result};
use crate::plan::{RunningDevices, VoiceTargets};
use crate::published::StreamInfos;
use crate::shared::SharedState;
use crate::signals::{FatalRecord, StreamSignals};
use crate::status::{StreamMode, StreamRole};
use crate::threads::cable::{self, CableArgs, CableThread};
use crate::threads::capture::{self, CaptureArgs, CaptureThread};
use crate::threads::monitor::{self, MonitorArgs, MonitorThread};
use crate::threads::{E_FAIL_BITS, SetupMessage, SetupSender};

/// How long a session start waits for every stream to be opened.
const SETUP_TIMEOUT: Duration = Duration::from_secs(10);
/// Granularity at which the setup wait also checks for a failed thread.
const SETUP_POLL: Duration = Duration::from_millis(50);
/// Quiet voice needed before an exclusive-mode retry restarts the cable (300 ms at 48 kHz).
const CABLE_RETRY_QUIET_FRAMES: u64 = 14_400;

/// The capture and cable threads of a session, with the endpoints they run on.
struct VoiceSession {
    shared: Arc<SharedState>,
    capture: CaptureThread,
    capture_endpoint: DeviceInfo,
    /// `None` only while the cable path is being restarted or after it failed to restart.
    cable: Option<CableThread>,
    cable_endpoint: DeviceInfo,
    /// The monitor ring's consumer while no monitor thread owns it.
    monitor_ring: Option<Consumer<[f32; 2]>>,
    monitor: Option<RunningMonitor>,
    setup: Receiver<SetupMessage>,
    setup_sender: SetupSender,
    infos: StreamInfos,
    /// The last error a stream thread reported, for fault descriptions.
    monitor_error: Option<EngineError>,
}

struct RunningMonitor {
    thread: MonitorThread,
    endpoint: DeviceInfo,
}

pub struct WasapiBackend {
    enumerator: IMMDeviceEnumerator,
    shared: Arc<SharedState>,
    session: Option<VoiceSession>,
}

impl WasapiBackend {
    pub fn new(enumerator: IMMDeviceEnumerator, shared: Arc<SharedState>) -> Self {
        Self {
            enumerator,
            shared,
            session: None,
        }
    }
}

impl SessionBackend for WasapiBackend {
    fn list_devices(&mut self) -> Result<Vec<DeviceInfo>> {
        list_devices_on(&self.enumerator)
    }

    fn running_devices(&self) -> RunningDevices {
        let Some(session) = &self.session else {
            return RunningDevices::default();
        };
        RunningDevices {
            capture: Some(session.capture_endpoint.id.clone()),
            cable: Some(session.cable_endpoint.id.clone()),
            monitor: session
                .monitor
                .as_ref()
                .map(|monitor| monitor.endpoint.id.clone()),
        }
    }

    fn start_voice(
        &mut self,
        targets: &VoiceTargets,
        processor: Box<dyn Processor>,
    ) -> std::result::Result<VoiceOpened, StartFailure> {
        self.discard_session();
        self.shared.clear_cable_fallback();
        let (setup_sender, setup) = mpsc::channel();
        let (cable_producer, cable_ring) = RingBuffer::new(RING_CAPACITY_FRAMES);
        let (monitor_producer, monitor_ring) = RingBuffer::new(RING_CAPACITY_FRAMES);

        let capture = match capture::spawn(
            CaptureArgs {
                shared: Arc::clone(&self.shared),
                signals: Arc::new(StreamSignals::default()),
                endpoint: targets.capture.clone(),
                cable: cable_producer,
                monitor: Some(monitor_producer),
                setup: setup_sender.clone(),
            },
            processor,
        ) {
            Ok(thread) => thread,
            Err(failure) => {
                return Err(StartFailure {
                    error: failure.error,
                    processor: Some(failure.processor),
                });
            }
        };
        let cable = match cable::spawn(CableArgs {
            shared: Arc::clone(&self.shared),
            signals: Arc::new(StreamSignals::default()),
            endpoint: targets.cable.clone(),
            ring: cable_ring,
            setup: setup_sender.clone(),
        }) {
            Ok(thread) => thread,
            Err(error) => {
                return Err(StartFailure {
                    error,
                    processor: stop_capture(capture),
                });
            }
        };

        let mut session = VoiceSession {
            shared: Arc::clone(&self.shared),
            capture,
            capture_endpoint: targets.capture.clone(),
            cable: Some(cable),
            cable_endpoint: targets.cable.clone(),
            monitor_ring: Some(monitor_ring),
            monitor: None,
            setup,
            setup_sender,
            infos: StreamInfos::default(),
            monitor_error: None,
        };
        let expected = [StreamRole::Capture, StreamRole::Cable];
        if let Err(error) = session.wait_for_setup(&expected) {
            let processor = session.stop_all();
            return Err(StartFailure { error, processor });
        }
        session.open_start_gates();
        let opened = session.cable_opened();
        self.session = Some(session);
        Ok(opened)
    }

    fn poll_fault(&mut self) -> Option<StreamFault> {
        let session = self.session.as_mut()?;
        session.drain_setup_messages();
        session.voice_fault().or_else(|| session.monitor_fault())
    }

    fn infos(&mut self) -> StreamInfos {
        match self.session.as_mut() {
            Some(session) => {
                session.drain_setup_messages();
                session.infos.clone()
            }
            None => StreamInfos::default(),
        }
    }

    fn stop_voice(&mut self) -> Option<Box<dyn Processor>> {
        let session = self.session.take()?;
        let processor = session.stop_all();
        self.finish_monitor_bookkeeping();
        processor
    }

    fn cable_quiet(&mut self) -> bool {
        self.session.is_some() && self.shared.quiet_frames() >= CABLE_RETRY_QUIET_FRAMES
    }

    fn restart_cable(&mut self) -> Result<VoiceOpened> {
        let session = self.session.as_mut().ok_or(EngineError::ThreadEnded {
            role: StreamRole::Cable,
        })?;
        self.shared.clear_cable_fallback();
        session.restart_cable()?;
        Ok(session.cable_opened())
    }

    fn start_monitor(&mut self, device: &DeviceInfo) -> Result<()> {
        let session = self.session.as_mut().ok_or(EngineError::ThreadEnded {
            role: StreamRole::Monitor,
        })?;
        session.start_monitor(device)
    }

    fn stop_monitor(&mut self) -> bool {
        let Some(session) = self.session.as_mut() else {
            return true;
        };
        let ring_kept = session.stop_monitor();
        self.finish_monitor_bookkeeping();
        ring_kept
    }

    fn wake_monitor(&mut self) {
        if let Some(monitor) = self.session.as_ref().and_then(|s| s.monitor.as_ref()) {
            monitor.thread.handle.thread().unpark();
        }
    }
}

impl WasapiBackend {
    /// Ends a session that is still around (a start must never leak threads).
    fn discard_session(&mut self) {
        if let Some(session) = self.session.take() {
            let _ = session.stop_all();
        }
        self.finish_monitor_bookkeeping();
    }

    /// Flags the monitor path as idle once its thread is gone.
    fn finish_monitor_bookkeeping(&self) {
        self.shared.set_monitor_feed(false);
        self.shared.set_monitor_stream_open(false);
        self.shared.monitor.mark_idle();
    }
}

impl VoiceSession {
    /// Collects the setup reports of the threads; fails on the first error, timeout or dead
    /// thread.
    fn wait_for_setup(&mut self, expected: &[StreamRole]) -> Result<()> {
        let capture_signals = Arc::clone(&self.capture.signals);
        let cable_signals = self.cable.as_ref().map(|cable| Arc::clone(&cable.signals));
        let probe = move || {
            capture_signals.fatal_record().or_else(|| {
                cable_signals
                    .as_ref()
                    .and_then(|signals| signals.fatal_record())
            })
        };
        collect_setup(
            &self.setup,
            &probe,
            expected,
            SETUP_TIMEOUT,
            &mut self.infos,
        )
    }

    fn open_start_gates(&self) {
        self.capture.signals.open_start_gate();
        if let Some(cable) = &self.cable {
            cable.signals.open_start_gate();
        }
    }

    fn cable_opened(&self) -> VoiceOpened {
        VoiceOpened {
            cable_mode: self
                .infos
                .cable
                .as_ref()
                .map_or(StreamMode::Exclusive, |info| info.mode),
            cable_fallback_hresult: self.shared.cable_fallback_hresult(),
        }
    }

    /// Records the stream parameters reported since the last call. A failed monitor setup keeps
    /// its error to describe the fault the thread then flags.
    fn drain_setup_messages(&mut self) {
        for message in self.setup.try_iter() {
            match message {
                SetupMessage::Opened(info) => self.infos.record(info),
                SetupMessage::Failed { error } => self.monitor_error = Some(error),
            }
        }
    }

    fn voice_fault(&self) -> Option<StreamFault> {
        let capture = thread_fault(
            StreamRole::Capture,
            &self.capture.signals,
            self.capture.handle.is_finished(),
        );
        let cable = self.cable.as_ref().and_then(|cable| {
            thread_fault(
                StreamRole::Cable,
                &cable.signals,
                cable.handle.is_finished(),
            )
        });
        capture.or(cable)
    }

    fn monitor_fault(&self) -> Option<StreamFault> {
        let monitor = self.monitor.as_ref()?;
        let mut fault = thread_fault(
            StreamRole::Monitor,
            &monitor.thread.signals,
            monitor.thread.handle.is_finished(),
        )?;
        if let Some(hresult) = self.monitor_error.as_ref().and_then(EngineError::hresult) {
            fault.hresult = hresult;
        }
        Some(fault)
    }

    /// Stops and joins the cable thread, gets its ring back and starts a new cable thread on it.
    fn restart_cable(&mut self) -> Result<()> {
        let cable = self.cable.take().ok_or(EngineError::ThreadEnded {
            role: StreamRole::Cable,
        })?;
        cable.signals.request_stop();
        let ring = cable.handle.join().map_err(|_| EngineError::ThreadEnded {
            role: StreamRole::Cable,
        })?;
        let thread = cable::spawn(CableArgs {
            shared: Arc::clone(&self.shared),
            signals: Arc::new(StreamSignals::default()),
            endpoint: self.cable_endpoint.clone(),
            ring,
            setup: self.setup_sender.clone(),
        })?;
        self.cable = Some(thread);
        self.infos.cable = None;
        self.wait_for_setup(&[StreamRole::Cable])?;
        if let Some(cable) = &self.cable {
            cable.signals.open_start_gate();
        }
        Ok(())
    }

    fn start_monitor(&mut self, device: &DeviceInfo) -> Result<()> {
        self.stop_monitor();
        let ring = self.monitor_ring.take().ok_or(EngineError::ThreadEnded {
            role: StreamRole::Monitor,
        })?;
        self.monitor_error = None;
        self.shared.set_monitor_stream_open(false);
        let thread = monitor::spawn(MonitorArgs {
            shared: Arc::clone(&self.shared),
            signals: Arc::new(StreamSignals::default()),
            endpoint: device.clone(),
            ring,
            setup: self.setup_sender.clone(),
        })?;
        thread.signals.open_start_gate();
        self.monitor = Some(RunningMonitor {
            thread,
            endpoint: device.clone(),
        });
        Ok(())
    }

    /// Stops the monitor thread and keeps its ring. False when the ring was lost.
    fn stop_monitor(&mut self) -> bool {
        let Some(monitor) = self.monitor.take() else {
            return self.monitor_ring.is_some();
        };
        monitor.thread.signals.request_stop();
        monitor.thread.handle.thread().unpark();
        self.infos.monitor = None;
        match monitor.thread.handle.join() {
            Ok(ring) => {
                self.monitor_ring = Some(ring);
                true
            }
            Err(_) => false,
        }
    }

    /// Stops every thread and returns the processor (`None` when it was lost).
    fn stop_all(mut self) -> Option<Box<dyn Processor>> {
        self.stop_monitor();
        if let Some(cable) = self.cable.take() {
            cable.signals.request_stop();
            let _ = cable.handle.join();
        }
        stop_capture(self.capture)
    }
}

/// A fault when the thread flagged one, or ended without flagging (which the exit guard makes
/// impossible, but a finished thread is never healthy).
fn thread_fault(role: StreamRole, signals: &StreamSignals, finished: bool) -> Option<StreamFault> {
    if let Some(FatalRecord { role, hresult }) = signals.fatal_record() {
        return Some(StreamFault { role, hresult });
    }
    finished.then_some(StreamFault {
        role,
        hresult: E_FAIL_BITS,
    })
}

/// Collects the setup reports of the threads; fails on the first error, timeout or dead thread.
pub(crate) fn collect_setup(
    messages: &Receiver<SetupMessage>,
    fatal_probe: &dyn Fn() -> Option<FatalRecord>,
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
            Ok(SetupMessage::Failed { error }) => return Err(error),
            Err(RecvTimeoutError::Timeout) => {
                if let Some(record) = fatal_probe() {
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

/// Stops the capture thread; the processor comes back through its join handle.
fn stop_capture(capture: CaptureThread) -> Option<Box<dyn Processor>> {
    capture.signals.request_stop();
    capture.handle.join().ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::{SampleFormat, StreamInfo};

    fn opened(role: StreamRole) -> SetupMessage {
        SetupMessage::Opened(StreamInfo {
            role,
            device_id: "id".to_owned(),
            device_name: "name".to_owned(),
            mode: StreamMode::Shared,
            sample_rate: 48_000,
            channels: 2,
            sample_format: SampleFormat::Float32,
            period_frames: 480,
            buffer_frames: 960,
        })
    }

    fn no_fatal() -> Option<FatalRecord> {
        None
    }

    #[test]
    fn setup_succeeds_when_every_expected_stream_reports() {
        let (sender, receiver) = mpsc::channel();
        sender.send(opened(StreamRole::Cable)).unwrap();
        sender.send(opened(StreamRole::Capture)).unwrap();
        let mut infos = StreamInfos::default();
        collect_setup(
            &receiver,
            &no_fatal,
            &[StreamRole::Capture, StreamRole::Cable],
            Duration::from_secs(1),
            &mut infos,
        )
        .unwrap();
        assert!(infos.capture.is_some() && infos.cable.is_some());
    }

    #[test]
    fn setup_returns_the_first_thread_error() {
        let (sender, receiver) = mpsc::channel();
        sender
            .send(SetupMessage::Failed {
                error: EngineError::NoCableDevice,
            })
            .unwrap();
        let result = collect_setup(
            &receiver,
            &no_fatal,
            &[StreamRole::Capture, StreamRole::Cable],
            Duration::from_secs(1),
            &mut StreamInfos::default(),
        );
        assert!(matches!(result, Err(EngineError::NoCableDevice)));
    }

    #[test]
    fn setup_times_out_naming_the_missing_stream() {
        let (_sender, receiver) = mpsc::channel();
        let result = collect_setup(
            &receiver,
            &no_fatal,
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
        let (_sender, receiver) = mpsc::channel();
        let dead = || {
            Some(FatalRecord {
                role: StreamRole::Capture,
                hresult: 0x8000_4005,
            })
        };
        let result = collect_setup(
            &receiver,
            &dead,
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
        let (sender, receiver) = mpsc::channel::<SetupMessage>();
        drop(sender);
        let result = collect_setup(
            &receiver,
            &no_fatal,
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

    /// Pass-through that leaves the audio untouched (hardware test only).
    struct Silent;

    impl Processor for Silent {
        fn prepare(&mut self, _spec: &fs_dsp::processor::ProcessSpec) {}
        fn process(&mut self, _buffer: &mut fs_dsp::processor::AudioBuffer) {}
        fn reset(&mut self) {}
    }

    /// Runs against the real K688 and VB-Cable: feeds only "CABLE Input" (inaudible) and keeps
    /// monitoring OFF, so the headphones are never opened. Run it explicitly:
    /// `cargo test -p fs-audio-engine hardware -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the K688 and VB-Cable; renders only into CABLE Input"]
    fn hardware_cable_restart_keeps_capture_running_and_returns_the_processor() {
        use crate::config::EngineConfig;
        use crate::plan::plan_devices;
        use crate::sys::{ComGuard, create_enumerator};

        let _com = ComGuard::init_mta().unwrap();
        let shared = Arc::new(SharedState::new(false, 0.0));
        let mut backend = WasapiBackend::new(create_enumerator().unwrap(), Arc::clone(&shared));
        let devices = backend.list_devices().unwrap();
        let plan = plan_devices(&EngineConfig::default(), &devices);
        let monitor = plan.monitor.clone().ok();
        let targets = plan.voice_targets().unwrap();

        let opened = match backend.start_voice(&targets, Box::new(Silent)) {
            Ok(opened) => opened,
            Err(failure) => panic!("start failed: {}", failure.error),
        };
        println!("started: cable {:?}", opened.cable_mode);
        std::thread::sleep(Duration::from_secs(1));
        let before = shared.captured_frames();
        assert!(before > 0);

        // Restart only the cable path, twice, while capture keeps running.
        for round in 1..=2 {
            let reopened = backend.restart_cable().unwrap();
            println!("cable restart {round}: {:?}", reopened.cable_mode);
            std::thread::sleep(Duration::from_secs(1));
            assert!(backend.poll_fault().is_none());
            assert!(backend.infos().cable.is_some());
            assert!(shared.captured_frames() > before);
        }

        // The idle monitor thread (monitoring is off) can be started and stopped repeatedly.
        if let Some(device) = monitor {
            for _ in 0..2 {
                backend.start_monitor(&device).unwrap();
                std::thread::sleep(Duration::from_millis(300));
                assert!(backend.poll_fault().is_none());
                assert!(!shared.monitor_stream_open());
                assert!(backend.stop_monitor());
            }
        }

        let underruns = shared.cable.snapshot().underruns;
        println!("cable underruns across the restarts: {underruns}");
        assert!(
            backend.stop_voice().is_some(),
            "the processor must come back"
        );
        assert!(backend.poll_fault().is_none());
    }

    #[test]
    fn a_flagged_thread_is_a_fault_and_a_finished_one_too() {
        let signals = StreamSignals::default();
        assert!(thread_fault(StreamRole::Cable, &signals, false).is_none());
        let finished = thread_fault(StreamRole::Cable, &signals, true).unwrap();
        assert_eq!(finished.role, StreamRole::Cable);
        signals.record_fatal(StreamRole::Cable, 0x8889_0004);
        let flagged = thread_fault(StreamRole::Cable, &signals, false).unwrap();
        assert_eq!(flagged.hresult, 0x8889_0004);
    }
}
