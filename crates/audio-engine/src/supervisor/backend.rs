//! The seam between the supervisor's decisions and the machinery that opens streams.
//!
//! The real implementation ([`super::wasapi::WasapiBackend`]) owns the threads of the current
//! session; tests use a fake that never touches hardware.

use fs_dsp::processor::Processor;

use crate::devices::DeviceInfo;
use crate::error::{EngineError, Result};
use crate::plan::{RunningDevices, VoiceTargets};
use crate::published::StreamInfos;
use crate::status::{StreamMode, StreamRole};

/// A session that is up: how the cable was opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceOpened {
    pub cable_mode: StreamMode,
    /// Why exclusive mode was not obtained, when the cable runs in the shared fallback.
    pub cable_fallback_hresult: Option<u32>,
}

/// A session that could not start. The processor is handed back whenever it still exists.
pub struct StartFailure {
    pub error: EngineError,
    pub processor: Option<Box<dyn Processor>>,
}

/// A stream that ended on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFault {
    pub role: StreamRole,
    pub hresult: u32,
}

impl StreamFault {
    pub fn is_monitor(&self) -> bool {
        self.role == StreamRole::Monitor
    }
}

/// Opens, watches and closes the streams of the current session.
pub trait SessionBackend {
    /// The active endpoints right now.
    fn list_devices(&mut self) -> Result<Vec<DeviceInfo>>;

    /// The endpoints the current session runs on.
    fn running_devices(&self) -> RunningDevices;

    /// Starts capture and cable on `targets`; the processor moves into the session and comes
    /// back through [`SessionBackend::stop_voice`] or the failure.
    fn start_voice(
        &mut self,
        targets: &VoiceTargets,
        processor: Box<dyn Processor>,
    ) -> std::result::Result<VoiceOpened, StartFailure>;

    /// The first stream that ended on its own, voice streams before the monitor.
    fn poll_fault(&mut self) -> Option<StreamFault>;

    /// Parameters of the streams opened so far.
    fn infos(&mut self) -> StreamInfos;

    /// Stops every stream (monitor included) and returns the processor, or `None` when it was
    /// lost (the capture thread panicked).
    fn stop_voice(&mut self) -> Option<Box<dyn Processor>>;

    /// Whether the voice has been quiet long enough that a short cable gap would not be heard.
    fn cable_quiet(&mut self) -> bool;

    /// Restarts only the cable path; capture keeps running. The new stream tries exclusive mode
    /// first and falls back to shared again when exclusive mode is still unavailable. Our own
    /// stream must be closed before trying: an exclusive `Initialize` next to it always fails
    /// with `AUDCLNT_E_DEVICE_IN_USE`, so exclusive mode cannot be probed while it runs.
    fn restart_cable(&mut self) -> Result<VoiceOpened>;

    /// Starts the monitor path on `device` (its stream opens while monitoring is on).
    fn start_monitor(&mut self, device: &DeviceInfo) -> Result<()>;

    /// Stops the monitor path only. False when its ring was lost, which needs a new session.
    fn stop_monitor(&mut self) -> bool;

    /// Nudges the monitor thread after monitoring was switched on or off.
    fn wake_monitor(&mut self);
}
