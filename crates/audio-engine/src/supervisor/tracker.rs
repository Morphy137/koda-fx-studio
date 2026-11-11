//! Turns the hardware-mute flag (written by the capture thread) into events.

use crate::events::EngineEvent;
use crate::shared::SharedState;

/// Remembers the last announced mute state, so each change is sent once.
#[derive(Debug, Default)]
pub struct MuteTracker {
    last_muted: bool,
}

impl MuteTracker {
    pub fn poll(&mut self, shared: &SharedState) -> Option<EngineEvent> {
        let muted = shared.hardware_muted();
        if muted == self.last_muted {
            return None;
        }
        self.last_muted = muted;
        Some(EngineEvent::HardwareMuteChanged { muted })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_reported_while_the_mute_state_is_unchanged() {
        let shared = SharedState::new(false, 0.0);
        assert!(MuteTracker::default().poll(&shared).is_none());
    }

    #[test]
    fn mute_changes_are_reported_once_in_both_directions() {
        let shared = SharedState::new(false, 0.0);
        let mut tracker = MuteTracker::default();
        shared.set_hardware_muted(true);
        assert_eq!(
            tracker.poll(&shared),
            Some(EngineEvent::HardwareMuteChanged { muted: true })
        );
        assert!(tracker.poll(&shared).is_none());
        shared.set_hardware_muted(false);
        assert_eq!(
            tracker.poll(&shared),
            Some(EngineEvent::HardwareMuteChanged { muted: false })
        );
    }
}
