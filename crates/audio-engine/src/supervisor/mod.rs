//! The supervisor: a non-real-time control thread that owns the audio session.
//!
//! It starts the real-time threads, notices when a stream fails or a device changes, tears the
//! session down and starts a new one, keeping the caller's processor alive across all of it.
//!
//! * [`machine`]: the pure decision logic (backoff, debouncing, what restarts what).
//! * [`core`]: feeds the machine and executes its actions against a [`backend::SessionBackend`].
//! * [`wasapi`]: the real backend that spawns and joins the real-time threads.

mod backend;
mod core;
#[cfg(test)]
mod core_tests;
#[cfg(test)]
mod fake;
mod machine;
mod tracker;
mod wasapi;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fs_dsp::processor::Processor;

use self::core::Supervisor;
use self::wasapi::WasapiBackend;
use crate::config::EngineConfig;
use crate::error::{EngineError, Result};
use crate::events::EngineEvent;
use crate::published::Published;
use crate::shared::SharedState;
use crate::status::StreamRole;
use crate::sys::{ComGuard, DeviceNotifications, create_enumerator};
use crate::threads::spawn_error;

/// How often the supervisor looks at the streams when nothing else wakes it.
const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// What wakes the supervisor from outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// Windows reported a device change (sent from a system thread).
    DeviceChange,
    /// Monitoring was switched on or off.
    MonitorToggled,
    /// The engine is being stopped.
    Stop,
}

pub struct SupervisorArgs {
    pub config: EngineConfig,
    pub processor: Box<dyn Processor>,
    pub shared: Arc<SharedState>,
    pub published: Arc<Published>,
    pub events: Sender<EngineEvent>,
    pub wake_sender: Sender<Wake>,
    pub wake_receiver: Receiver<Wake>,
    /// Receives `Ok` once the first start attempt is over (whatever its outcome), or the error
    /// that kept the supervisor from running at all.
    pub ready: Sender<Result<()>>,
}

pub fn spawn(args: SupervisorArgs) -> Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("fs-supervisor".to_owned())
        .spawn(move || thread_main(args))
        .map_err(|error| spawn_error(StreamRole::Capture, &error))
}

fn thread_main(args: SupervisorArgs) {
    let SupervisorArgs {
        config,
        processor,
        shared,
        published,
        events,
        wake_sender,
        wake_receiver,
        ready,
    } = args;
    let com = match ComGuard::init_mta() {
        Ok(com) => com,
        Err(error) => return report_failure(&ready, error),
    };
    let enumerator = match create_enumerator() {
        Ok(enumerator) => enumerator,
        Err(error) => return report_failure(&ready, error),
    };
    let notifications = match DeviceNotifications::register(
        &enumerator,
        Box::new(move || {
            // Runs on a system thread: only a non-blocking channel send.
            let _ = wake_sender.send(Wake::DeviceChange);
        }),
    ) {
        Ok(notifications) => notifications,
        Err(error) => return report_failure(&ready, error),
    };

    let backend = WasapiBackend::new(enumerator.clone(), Arc::clone(&shared));
    let mut supervisor = Supervisor::new(backend, config, processor, shared, published, events);
    let epoch = Instant::now();
    supervisor.start(epoch.elapsed());
    let _ = ready.send(Ok(()));
    run_until_finished(&mut supervisor, &wake_receiver, epoch);

    // Unregister the callbacks and stop the streams before COM goes away.
    drop(notifications);
    drop(supervisor);
    drop(enumerator);
    drop(com);
}

fn report_failure(ready: &Sender<Result<()>>, error: EngineError) {
    let _ = ready.send(Err(error));
}

fn run_until_finished(
    supervisor: &mut Supervisor<WasapiBackend>,
    wakes: &Receiver<Wake>,
    epoch: Instant,
) {
    while !supervisor.is_finished() {
        let timeout = supervisor
            .next_deadline()
            .map_or(POLL_INTERVAL, |deadline| {
                deadline.saturating_sub(epoch.elapsed()).min(POLL_INTERVAL)
            });
        let mut pending = Vec::new();
        match wakes.recv_timeout(timeout) {
            Ok(wake) => {
                pending.push(wake);
                pending.extend(wakes.try_iter());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => pending.push(Wake::Stop),
        }
        supervisor.step(epoch.elapsed(), pending);
    }
}
