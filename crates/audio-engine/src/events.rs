//! Events delivered to the caller through a channel. They are only ever sent by the supervisor
//! thread, never by an audio thread.

use serde::Serialize;

use crate::error::describe_hresult;
use crate::status::{MonitorUnavailableReason, ReconnectReason, StreamRole};

/// `AUDCLNT_E_DEVICE_INVALIDATED`: the device was unplugged, disabled or taken over.
pub const DEVICE_INVALIDATED_HRESULT: u32 = 0x8889_0004;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineEvent {
    /// The cable could not be opened exclusively and runs in shared mode (visible warning:
    /// Discord's full-screen share may duplicate the voice).
    CableFellBackToShared { hresult: u32, reason: String },
    /// A stream failed. The engine tears the session down and recovers on its own (it then sends
    /// `Reconnecting`); it only stays failed when the processor is lost.
    StreamError {
        stream: StreamRole,
        hresult: u32,
        description: String,
    },
    /// A device disappeared (`AUDCLNT_E_DEVICE_INVALIDATED`); the engine recovers on its own.
    DeviceLost { stream: StreamRole, hresult: u32 },
    /// The microphone's hardware mute started or ended.
    HardwareMuteChanged { muted: bool },
    /// The voice session is down; the engine keeps trying to start a new one.
    Reconnecting { reason: ReconnectReason },
    /// A new voice session is running after `Reconnecting`.
    Reconnected,
    /// The monitor path cannot play. The voice path keeps running.
    MonitorUnavailable { reason: MonitorUnavailableReason },
    /// The monitor path is available again after `MonitorUnavailable`.
    MonitorRestored,
    /// The set of audio devices (or a default device) changed: refresh the device list.
    DevicesChanged,
    /// The cable is back in exclusive mode after running in the shared fallback.
    CableRestoredToExclusive,
}

/// The event describing a fatal stream failure.
pub fn failure_event(stream: StreamRole, hresult: u32) -> EngineEvent {
    if hresult == DEVICE_INVALIDATED_HRESULT {
        return EngineEvent::DeviceLost { stream, hresult };
    }
    EngineEvent::StreamError {
        stream,
        hresult,
        description: describe_hresult(hresult),
    }
}

/// The event announcing the shared-mode fallback of the cable.
pub fn fallback_event(hresult: u32) -> EngineEvent {
    EngineEvent::CableFellBackToShared {
        hresult,
        reason: describe_hresult(hresult),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalidated_devices_are_reported_as_lost() {
        let event = failure_event(StreamRole::Cable, DEVICE_INVALIDATED_HRESULT);
        assert_eq!(
            event,
            EngineEvent::DeviceLost {
                stream: StreamRole::Cable,
                hresult: DEVICE_INVALIDATED_HRESULT
            }
        );
    }

    #[test]
    fn other_failures_carry_the_description() {
        match failure_event(StreamRole::Capture, 0x8000_4005) {
            EngineEvent::StreamError {
                stream,
                hresult,
                description,
            } => {
                assert_eq!(stream, StreamRole::Capture);
                assert_eq!(hresult, 0x8000_4005);
                assert!(!description.is_empty());
            }
            other => panic!("unexpected event {other:?}"),
        }
    }

    #[test]
    fn fallback_event_keeps_the_hresult() {
        match fallback_event(0x8889_000A) {
            EngineEvent::CableFellBackToShared { hresult, reason } => {
                assert_eq!(hresult, 0x8889_000A);
                assert!(!reason.is_empty());
            }
            other => panic!("unexpected event {other:?}"),
        }
    }
}
