//! The feedback watcher: a plain (non real-time) thread that drains the [`FeedbackTap`], runs the
//! detector and raises the warning on the shared state.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::feedback::FeedbackDetector;
use crate::format::ENGINE_SAMPLE_RATE;
use crate::shared::SharedState;

/// How often the tap is drained.
const POLL: Duration = Duration::from_millis(25);

pub struct FeedbackWatcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl FeedbackWatcher {
    /// Starts the thread; failing to spawn it only means no live detection.
    pub fn spawn(shared: Arc<SharedState>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("fs-feedback".to_owned())
            .spawn(move || watch(&shared, &flag))
            .ok();
        Self { stop, handle }
    }
}

impl Drop for FeedbackWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}

fn watch(shared: &SharedState, stop: &AtomicBool) {
    let mut detector = FeedbackDetector::new(ENGINE_SAMPLE_RATE);
    let mut cursor = shared.feedback_tap.position();
    let mut samples = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        thread::park_timeout(POLL);
        let listening = shared.monitor_enabled() && shared.monitor_feed();
        if shared.take_feedback_ack() || !listening {
            detector.reset();
            if !listening {
                // Switching monitoring off ends the incident; the voice returns with it.
                shared.acknowledge_feedback();
                let _ = shared.take_feedback_ack();
            }
            cursor = shared.feedback_tap.position();
            continue;
        }
        samples.clear();
        if !shared.feedback_tap.read_since(&mut cursor, &mut samples) {
            detector.reset();
        }
        detector.push(&samples);
        if detector.detected() && !shared.feedback_detected() {
            shared.raise_feedback();
        }
    }
}
