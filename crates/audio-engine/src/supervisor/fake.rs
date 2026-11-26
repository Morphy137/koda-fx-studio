//! A backend that never touches hardware, and a processor that counts what happens to it.
//! Used to test the supervisor end to end (state machine, device planning, processor reuse).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};

use super::backend::{SessionBackend, StartFailure, StreamFault, VoiceOpened};
use crate::devices::DeviceInfo;
use crate::error::{EngineError, Result};
use crate::pipeline::prepare_processor;
use crate::plan::{RunningDevices, VoiceTargets};
use crate::published::StreamInfos;
use crate::status::StreamMode;

/// Capture period the fake session pretends to have (frames).
pub const FAKE_CAPTURE_PERIOD_FRAMES: u32 = 480;
/// HRESULT reported when the fake cable cannot be opened exclusively (`DEVICE_IN_USE`).
pub const FAKE_EXCLUSIVE_FAILURE: u32 = 0x8889_000A;

/// How often each lifecycle call reached a processor.
#[derive(Debug, Default)]
pub struct ProcessorCounters {
    pub prepares: AtomicU32,
    pub resets: AtomicU32,
    pub drops: AtomicU32,
    pub last_spec: Mutex<Option<ProcessSpec>>,
    /// The id of the instance each `prepare` call reached.
    pub prepared_ids: Mutex<Vec<u32>>,
}

impl ProcessorCounters {
    pub fn prepares(&self) -> u32 {
        self.prepares.load(Ordering::Relaxed)
    }

    pub fn resets(&self) -> u32 {
        self.resets.load(Ordering::Relaxed)
    }

    pub fn drops(&self) -> u32 {
        self.drops.load(Ordering::Relaxed)
    }
}

/// A processor with an identity, so tests can tell instances apart.
pub struct CountingProcessor {
    pub id: u32,
    counters: Arc<ProcessorCounters>,
}

impl CountingProcessor {
    pub fn new(id: u32, counters: Arc<ProcessorCounters>) -> Self {
        Self { id, counters }
    }
}

impl Processor for CountingProcessor {
    fn prepare(&mut self, spec: &ProcessSpec) {
        self.counters.prepares.fetch_add(1, Ordering::Relaxed);
        self.counters
            .prepared_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(self.id);
        *self
            .counters
            .last_spec
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(*spec);
    }

    fn process(&mut self, _buffer: &mut AudioBuffer) {}

    fn reset(&mut self) {
        self.counters.resets.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for CountingProcessor {
    fn drop(&mut self) {
        self.counters.drops.fetch_add(1, Ordering::Relaxed);
    }
}

/// What the fake world looks like, and what happened to it.
pub struct FakeState {
    pub devices: Vec<DeviceInfo>,
    pub voice: Option<VoiceTargets>,
    pub monitor: Option<DeviceInfo>,
    /// The processor while a session "holds" it.
    pub processor: Option<Box<dyn Processor>>,
    pub voice_fault: Option<StreamFault>,
    pub monitor_fault: Option<StreamFault>,
    /// The next this-many session starts fail to open.
    pub start_failures: u32,
    /// Whether the cable can currently be opened exclusively.
    pub exclusive_available: bool,
    /// Whether the voice is currently quiet (a cable retry may run).
    pub quiet: bool,
    /// Whether the running cable is in the shared fallback.
    pub cable_in_fallback: bool,
    /// Makes the next session end lose the processor (a panicked capture thread).
    pub lose_processor: bool,
    pub voice_starts: u32,
    pub voice_stops: u32,
    pub monitor_starts: u32,
    pub monitor_stops: u32,
    pub cable_restarts: u32,
}

impl FakeState {
    pub fn new(devices: Vec<DeviceInfo>) -> Self {
        Self {
            devices,
            voice: None,
            monitor: None,
            processor: None,
            voice_fault: None,
            monitor_fault: None,
            start_failures: 0,
            exclusive_available: true,
            quiet: true,
            cable_in_fallback: false,
            lose_processor: false,
            voice_starts: 0,
            voice_stops: 0,
            monitor_starts: 0,
            monitor_stops: 0,
            cable_restarts: 0,
        }
    }
}

/// Shared handle to the fake world: the supervisor owns the backend, the test keeps this.
#[derive(Clone)]
pub struct FakeWorld(Arc<Mutex<FakeState>>);

impl FakeWorld {
    pub fn new(devices: Vec<DeviceInfo>) -> Self {
        Self(Arc::new(Mutex::new(FakeState::new(devices))))
    }

    pub fn state(&self) -> MutexGuard<'_, FakeState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn backend(&self) -> FakeBackend {
        FakeBackend(self.clone())
    }
}

pub struct FakeBackend(FakeWorld);

impl FakeBackend {
    fn cable_opened(state: &FakeState) -> VoiceOpened {
        if state.cable_in_fallback {
            return VoiceOpened {
                cable_mode: StreamMode::SharedFallback,
                cable_fallback_hresult: Some(FAKE_EXCLUSIVE_FAILURE),
            };
        }
        VoiceOpened {
            cable_mode: StreamMode::Exclusive,
            cable_fallback_hresult: None,
        }
    }
}

impl SessionBackend for FakeBackend {
    fn list_devices(&mut self) -> Result<Vec<DeviceInfo>> {
        Ok(self.0.state().devices.clone())
    }

    fn running_devices(&self) -> RunningDevices {
        let state = self.0.state();
        RunningDevices {
            capture: state.voice.as_ref().map(|voice| voice.capture.id.clone()),
            cable: state.voice.as_ref().map(|voice| voice.cable.id.clone()),
            monitor: state.monitor.as_ref().map(|device| device.id.clone()),
        }
    }

    fn start_voice(
        &mut self,
        targets: &VoiceTargets,
        mut processor: Box<dyn Processor>,
    ) -> std::result::Result<VoiceOpened, StartFailure> {
        let mut state = self.0.state();
        if state.start_failures > 0 {
            state.start_failures -= 1;
            return Err(StartFailure {
                error: EngineError::Windows {
                    step: "fake open".to_owned(),
                    hresult: 0x8000_4005,
                    message: "fake failure".to_owned(),
                },
                processor: Some(processor),
            });
        }
        // The real capture pipeline prepares the processor the same way.
        prepare_processor(processor.as_mut(), FAKE_CAPTURE_PERIOD_FRAMES);
        state.processor = Some(processor);
        state.voice = Some(targets.clone());
        state.voice_starts += 1;
        state.cable_in_fallback = !state.exclusive_available;
        Ok(Self::cable_opened(&state))
    }

    fn poll_fault(&mut self) -> Option<StreamFault> {
        let mut state = self.0.state();
        state
            .voice_fault
            .take()
            .or_else(|| state.monitor_fault.take())
    }

    fn infos(&mut self) -> StreamInfos {
        StreamInfos::default()
    }

    fn stop_voice(&mut self) -> Option<Box<dyn Processor>> {
        let mut state = self.0.state();
        state.monitor = None;
        if state.voice.take().is_some() {
            state.voice_stops += 1;
        }
        if state.lose_processor {
            state.processor = None;
            return None;
        }
        state.processor.take()
    }

    fn cable_quiet(&mut self) -> bool {
        self.0.state().quiet
    }

    fn restart_cable(&mut self) -> Result<VoiceOpened> {
        let mut state = self.0.state();
        state.cable_restarts += 1;
        state.cable_in_fallback = !state.exclusive_available;
        Ok(Self::cable_opened(&state))
    }

    fn start_monitor(&mut self, device: &DeviceInfo) -> Result<()> {
        let mut state = self.0.state();
        state.monitor = Some(device.clone());
        state.monitor_starts += 1;
        Ok(())
    }

    fn stop_monitor(&mut self) -> bool {
        let mut state = self.0.state();
        if state.monitor.take().is_some() {
            state.monitor_stops += 1;
        }
        true
    }

    fn wake_monitor(&mut self) {}
}
