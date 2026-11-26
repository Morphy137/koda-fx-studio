//! A single worker that runs, in order, what the UI thread must never wait for: anything a
//! window, tray or global-shortcut callback does with the audio service lock.
//!
//! Those callbacks run on the UI thread. The lock can be held for seconds while the engine opens
//! its devices (for example a virtual cable whose driver waits for a restart), and a UI thread
//! blocked on it freezes the window until Windows reports it as "Not responding".

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Sender};
use std::thread;

use tauri::{AppHandle, Manager};

type Job = Box<dyn FnOnce() + Send>;

/// Managed state: the queue of the worker.
pub struct Offload {
    jobs: Option<Sender<Job>>,
}

impl Offload {
    /// Starts the worker. Without a worker (the thread could not be created) jobs run inline.
    pub fn spawn() -> Self {
        let (sender, receiver) = mpsc::channel::<Job>();
        let started = thread::Builder::new()
            .name("ui-offload".into())
            .spawn(move || {
                for job in receiver {
                    // Unwinding builds (dev, tests) keep the worker alive after a panicking
                    // job. Release builds use `panic = "abort"`, where nothing catches it and
                    // the process ends: jobs must not panic.
                    let _ = catch_unwind(AssertUnwindSafe(job));
                }
            });
        if let Err(error) = &started {
            tracing::error!(%error, "could not start the UI offload worker");
        }
        Self {
            jobs: started.ok().map(|_| sender),
        }
    }
}

/// Runs `job` on the worker, after every job queued before it.
pub fn run(app: &AppHandle, job: impl FnOnce() + Send + 'static) {
    let queued = app
        .try_state::<Offload>()
        .and_then(|offload| offload.jobs.clone());
    match queued {
        Some(jobs) => {
            if let Err(mpsc::SendError(job)) = jobs.send(Box::new(job)) {
                job();
            }
        }
        None => job(),
    }
}
