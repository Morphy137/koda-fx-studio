//! Watcher thread (not real time): turns atomic flags into [`EngineEvent`]s.

use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::spawn_error;
use crate::error::Result;
use crate::events::{EngineEvent, failure_event, fallback_event};
use crate::shared::SharedState;
use crate::status::StreamRole;

/// How often the flags are inspected.
const WATCH_INTERVAL: Duration = Duration::from_millis(25);

/// Remembers what was already announced, so each event is sent once.
#[derive(Debug, Default)]
pub struct EventTracker {
    fallback_sent: bool,
    failure_sent: bool,
    last_muted: bool,
}

impl EventTracker {
    /// Events that became due since the previous call.
    pub fn poll(&mut self, shared: &SharedState) -> Vec<EngineEvent> {
        let mut events = Vec::new();
        if !self.fallback_sent
            && let Some(hresult) = shared.cable_fallback_hresult()
        {
            self.fallback_sent = true;
            events.push(fallback_event(hresult));
        }
        let muted = shared.hardware_muted();
        if muted != self.last_muted {
            self.last_muted = muted;
            events.push(EngineEvent::HardwareMuteChanged { muted });
        }
        if !self.failure_sent
            && let Some(record) = shared.fatal_record()
        {
            self.failure_sent = true;
            events.push(failure_event(record.role, record.hresult));
        }
        events
    }
}

pub fn spawn(shared: Arc<SharedState>, events: Sender<EngineEvent>) -> Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("fs-watcher".to_owned())
        .spawn(move || run(&shared, &events))
        .map_err(|error| spawn_error(StreamRole::Capture, &error))
}

fn run(shared: &SharedState, events: &Sender<EngineEvent>) {
    let mut tracker = EventTracker::default();
    loop {
        for event in tracker.poll(shared) {
            // The receiver may be gone (the caller ignores events); that is fine.
            let _ = events.send(event);
        }
        // The failure is recorded before the stop flag, so the pass above has seen it.
        if shared.stop_requested() {
            break;
        }
        thread::sleep(WATCH_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_reported_while_everything_is_fine() {
        let shared = SharedState::new(false, 0.0);
        assert!(EventTracker::default().poll(&shared).is_empty());
    }

    #[test]
    fn the_fallback_is_reported_once() {
        let shared = SharedState::new(false, 0.0);
        shared.record_cable_fallback(0x8889_000A);
        let mut tracker = EventTracker::default();
        let first = tracker.poll(&shared);
        assert!(matches!(
            first.as_slice(),
            [EngineEvent::CableFellBackToShared {
                hresult: 0x8889_000A,
                ..
            }]
        ));
        assert!(tracker.poll(&shared).is_empty());
    }

    #[test]
    fn a_failure_is_reported_once_with_its_stream() {
        let shared = SharedState::new(false, 0.0);
        shared.record_fatal(StreamRole::Cable, 0x8889_0004);
        let mut tracker = EventTracker::default();
        let events = tracker.poll(&shared);
        assert_eq!(
            events,
            vec![EngineEvent::DeviceLost {
                stream: StreamRole::Cable,
                hresult: 0x8889_0004
            }]
        );
        assert!(tracker.poll(&shared).is_empty());
    }

    #[test]
    fn mute_changes_are_reported_in_both_directions() {
        let shared = SharedState::new(false, 0.0);
        let mut tracker = EventTracker::default();
        shared.set_hardware_muted(true);
        assert_eq!(
            tracker.poll(&shared),
            vec![EngineEvent::HardwareMuteChanged { muted: true }]
        );
        shared.set_hardware_muted(false);
        assert_eq!(
            tracker.poll(&shared),
            vec![EngineEvent::HardwareMuteChanged { muted: false }]
        );
    }

    #[test]
    fn the_watcher_thread_delivers_a_failure_event_and_exits() {
        let shared = Arc::new(SharedState::new(false, 0.0));
        let (sender, receiver) = std::sync::mpsc::channel();
        let handle = spawn(Arc::clone(&shared), sender).unwrap();
        shared.record_fatal(StreamRole::Capture, 0x8000_4005);
        let event = receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(
            event,
            EngineEvent::StreamError {
                stream: StreamRole::Capture,
                ..
            }
        ));
        handle.join().unwrap();
    }
}
