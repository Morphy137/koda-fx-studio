//! A worker thread that owns the endpoint-volume COM objects.
//!
//! COM objects and their change callbacks stay on one thread; callers talk to it through a
//! channel with a timeout, the same demand-driven shape as `fs-routing`'s worker, so a hung
//! driver call can never block the UI.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::level::{MicLevel, VolumeRange};

/// How long a caller waits for the worker before giving up.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MicVolumeError {
    /// The endpoint exposes no volume control (for example a virtual or some USB devices).
    #[error("this device has no volume control: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Device(String),
    #[error("not bound to a microphone")]
    NotBound,
    #[error("the volume worker did not answer in time")]
    Timeout,
    #[error("the volume worker stopped")]
    WorkerGone,
}

/// Called by a backend, from any thread, when something other than us changed the level.
pub type ChangeNotifier = Arc<dyn Fn() + Send + Sync>;

/// What a successful bind learned about the endpoint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Binding {
    pub range: VolumeRange,
    pub level: MicLevel,
}

/// Access to the capture volume of one endpoint at a time. Runs only on the worker thread.
pub trait VolumeBackend: Send + 'static {
    /// Binds to `endpoint_id` (dropping any previous binding) and starts calling `notify` for
    /// changes not made through [`set_db`](Self::set_db) / [`set_muted`](Self::set_muted).
    fn bind(
        &mut self,
        endpoint_id: &str,
        notify: ChangeNotifier,
    ) -> Result<Binding, MicVolumeError>;
    fn unbind(&mut self);
    fn read(&mut self) -> Result<MicLevel, MicVolumeError>;
    /// Sets the level; the value is already clamped and snapped by the worker.
    fn set_db(&mut self, db: f32) -> Result<(), MicVolumeError>;
    fn set_muted(&mut self, muted: bool) -> Result<(), MicVolumeError>;
}

/// A level change made by something else (Windows, another app, the device itself).
#[derive(Debug, Clone, PartialEq)]
pub struct VolumeEvent {
    pub endpoint_id: String,
    pub level: MicLevel,
}

type Reply<T> = Sender<Result<T, MicVolumeError>>;

enum Command {
    Bind(String, Reply<Binding>),
    Unbind(Sender<()>),
    Read(Reply<MicLevel>),
    SetDb(f32, Reply<MicLevel>),
    SetMuted(bool, Reply<MicLevel>),
    /// Posted by the backend's notifier; the number discards notifications of an old binding.
    External(u64),
    /// Sent on drop. The channel never closes by itself: the worker keeps a sender for the
    /// notifiers it hands out.
    Shutdown(Sender<()>),
}

pub struct VolumeWorker {
    sender: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl VolumeWorker {
    /// Spawns the worker. External changes arrive on the returned receiver.
    pub fn spawn(mut backend: impl VolumeBackend) -> (Self, Receiver<VolumeEvent>) {
        let (sender, receiver) = channel::<Command>();
        let (events, events_rx) = channel();
        let loopback = sender.clone();
        let thread = std::thread::spawn(move || {
            let mut bound: Option<(String, VolumeRange)> = None;
            let mut generation = 0_u64;
            let mut stopped = None;
            while let Ok(command) = receiver.recv() {
                match command {
                    Command::Shutdown(reply) => {
                        stopped = Some(reply);
                        break;
                    }
                    Command::Bind(id, reply) => {
                        generation += 1;
                        bound = None;
                        let current = generation;
                        let post = loopback.clone();
                        let notify: ChangeNotifier = Arc::new(move || {
                            let _ = post.send(Command::External(current));
                        });
                        let result = backend.bind(&id, notify);
                        match &result {
                            Ok(binding) => {
                                tracing::debug!(endpoint = %id, "microphone volume bound");
                                bound = Some((id, binding.range));
                            }
                            Err(error) => {
                                tracing::warn!(endpoint = %id, %error, "cannot bind the microphone volume");
                            }
                        }
                        let _ = reply.send(result);
                    }
                    Command::Unbind(reply) => {
                        generation += 1;
                        bound = None;
                        backend.unbind();
                        let _ = reply.send(());
                    }
                    Command::Read(reply) => {
                        let result = match &bound {
                            None => Err(MicVolumeError::NotBound),
                            Some(_) => backend.read(),
                        };
                        let _ = reply.send(result);
                    }
                    Command::SetDb(db, reply) => {
                        let result = match &bound {
                            None => Err(MicVolumeError::NotBound),
                            Some((_, range)) if !range.is_adjustable() => Err(
                                MicVolumeError::Unsupported("the level cannot be adjusted".into()),
                            ),
                            Some((_, range)) => backend
                                .set_db(range.clamp_snap(db))
                                .and_then(|()| backend.read()),
                        };
                        let _ = reply.send(result);
                    }
                    Command::SetMuted(muted, reply) => {
                        let result = match &bound {
                            None => Err(MicVolumeError::NotBound),
                            Some(_) => backend.set_muted(muted).and_then(|()| backend.read()),
                        };
                        let _ = reply.send(result);
                    }
                    Command::External(from) => {
                        if from != generation {
                            continue;
                        }
                        if let (Some((id, _)), Ok(level)) = (&bound, backend.read()) {
                            let _ = events.send(VolumeEvent {
                                endpoint_id: id.clone(),
                                level,
                            });
                        }
                    }
                }
            }
            backend.unbind();
            if let Some(reply) = stopped {
                let _ = reply.send(());
            }
        });
        (
            Self {
                sender,
                thread: Some(thread),
            },
            events_rx,
        )
    }

    fn ask<T>(&self, build: impl FnOnce(Sender<T>) -> Command) -> Result<T, MicVolumeError> {
        let (tx, rx) = channel();
        self.sender
            .send(build(tx))
            .map_err(|_| MicVolumeError::WorkerGone)?;
        rx.recv_timeout(COMMAND_TIMEOUT)
            .map_err(|error| match error {
                RecvTimeoutError::Timeout => MicVolumeError::Timeout,
                RecvTimeoutError::Disconnected => MicVolumeError::WorkerGone,
            })
    }

    pub fn bind(&self, endpoint_id: &str) -> Result<Binding, MicVolumeError> {
        self.ask(|tx| Command::Bind(endpoint_id.to_owned(), tx))?
    }

    pub fn unbind(&self) -> Result<(), MicVolumeError> {
        self.ask(Command::Unbind)
    }

    pub fn read(&self) -> Result<MicLevel, MicVolumeError> {
        self.ask(Command::Read)?
    }

    /// Sets the level (clamped and snapped to the endpoint's step) and returns what the device
    /// now holds.
    pub fn set_db(&self, db: f32) -> Result<MicLevel, MicVolumeError> {
        self.ask(|tx| Command::SetDb(db, tx))?
    }

    pub fn set_muted(&self, muted: bool) -> Result<MicLevel, MicVolumeError> {
        self.ask(|tx| Command::SetMuted(muted, tx))?
    }
}

impl Drop for VolumeWorker {
    /// Unbinds and ends the thread. A worker stuck in a driver call is left behind after
    /// [`COMMAND_TIMEOUT`] rather than blocking the caller.
    fn drop(&mut self) {
        let stopped = self.ask(Command::Shutdown);
        if stopped != Err(MicVolumeError::Timeout)
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;
    use std::time::Duration;

    fn spawn() -> (VolumeWorker, Receiver<VolumeEvent>, crate::fake::FakeHandle) {
        let (backend, handle) = FakeBackend::new();
        let (worker, events) = VolumeWorker::spawn(backend);
        (worker, events, handle)
    }

    #[test]
    fn unbound_calls_fail() {
        let (worker, _events, _handle) = spawn();
        assert_eq!(worker.read(), Err(MicVolumeError::NotBound));
        assert_eq!(worker.set_db(1.0), Err(MicVolumeError::NotBound));
        assert_eq!(worker.set_muted(true), Err(MicVolumeError::NotBound));
    }

    #[test]
    fn dropping_the_worker_unbinds_and_ends_the_thread() {
        let (worker, events, handle) = spawn();
        worker.bind("mic").unwrap();
        // A notifier that outlives the worker must not keep the thread alive.
        let notifier = handle.notifier().unwrap();
        drop(worker);
        assert!(handle.notifier().is_none(), "the backend was unbound");
        assert_eq!(
            events.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected),
            "the thread is gone"
        );
        notifier();
    }

    #[test]
    fn set_db_is_clamped_snapped_and_read_back() {
        let (worker, _events, _handle) = spawn();
        worker.bind("mic").unwrap();
        assert_eq!(worker.set_db(3.2).unwrap().db, 3.0);
        assert_eq!(worker.set_db(500.0).unwrap().db, 20.0);
    }

    #[test]
    fn our_own_changes_raise_no_event() {
        let (worker, events, _handle) = spawn();
        worker.bind("mic").unwrap();
        worker.set_db(1.0).unwrap();
        worker.set_muted(true).unwrap();
        assert!(events.recv_timeout(Duration::from_millis(150)).is_err());
    }

    #[test]
    fn external_changes_raise_an_event_with_the_fresh_level() {
        let (worker, events, handle) = spawn();
        worker.bind("mic").unwrap();
        handle.change_externally(-5.0, true);
        let event = events.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(event.endpoint_id, "mic");
        assert_eq!(event.level.db, -5.0);
        assert!(event.level.muted);
    }

    #[test]
    fn notifications_of_a_previous_binding_are_dropped() {
        let (worker, events, handle) = spawn();
        worker.bind("mic").unwrap();
        let stale = handle.notifier().unwrap();
        worker.bind("other").unwrap();
        stale();
        assert!(events.recv_timeout(Duration::from_millis(150)).is_err());
    }

    #[test]
    fn an_endpoint_without_volume_is_unsupported() {
        let (worker, _events, handle) = spawn();
        handle.set_supported(false);
        assert!(matches!(
            worker.bind("mic"),
            Err(MicVolumeError::Unsupported(_))
        ));
        assert_eq!(worker.read(), Err(MicVolumeError::NotBound));
    }
}
