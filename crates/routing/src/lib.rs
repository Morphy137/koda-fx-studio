//! Per-process audio session information.

#[cfg(windows)]
extern crate self as windows_core;
#[cfg(windows)]
#[doc(hidden)]
pub use windows::core::{
    AsImpl, ComObject, ComObjectInner, ComObjectInterface, DYNAMIC_CAST_IID, GUID, HRESULT,
    IInspectable, IInspectable_Vtbl, IUnknown, IUnknownImpl, Interface, InterfaceRef, RuntimeName,
    StaticComObject, imp,
};

#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod inventory;
#[cfg(windows)]
mod listen;
pub mod mic_info;
pub mod policy;
#[cfg(windows)]
mod version_info;
#[cfg(windows)]
mod windows_backend;
#[cfg(windows)]
mod windows_mic_info;
#[cfg(windows)]
mod windows_policy;
#[cfg(windows)]
mod windows_processes;
#[cfg(windows)]
pub use windows_backend::WindowsBackend;
#[cfg(windows)]
pub use windows_mic_info::read_mic_info;
#[cfg(windows)]
pub use windows_policy::{WindowsPolicy, current_windows_build};
#[cfg(windows)]
pub use windows_processes::{ProcessEntry, foreground_pid, running_processes, windowed_pids};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Active,
    Inactive,
    Expired,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub endpoint_id: String,
    pub endpoint_name: String,
    pub instance_id: String,
    pub pid: u32,
    pub executable: Option<String>,
    pub display_name: String,
    /// The Windows "System sounds" session; its display name is a resource reference.
    pub system_sounds: bool,
    pub icon_png: Option<Vec<u8>>,
    pub state: SessionState,
    pub level: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionDiff {
    pub added: Vec<Session>,
    pub updated: Vec<Session>,
    pub removed: Vec<(String, String)>,
}

/// Compare snapshots by endpoint and unique session-instance ID, preserving input order.
pub fn diff_sessions(old: &[Session], new: &[Session]) -> SessionDiff {
    let mut result = SessionDiff::default();
    for session in new {
        match old
            .iter()
            .find(|s| s.endpoint_id == session.endpoint_id && s.instance_id == session.instance_id)
        {
            None => result.added.push(session.clone()),
            Some(previous) if previous != session => result.updated.push(session.clone()),
            Some(_) => {}
        }
    }
    for session in old {
        if !new
            .iter()
            .any(|s| s.endpoint_id == session.endpoint_id && s.instance_id == session.instance_id)
        {
            result
                .removed
                .push((session.endpoint_id.clone(), session.instance_id.clone()));
        }
    }
    result
}

/// Routing facts collected next to session snapshots on the worker thread.
/// Endpoint IDs for Windows render roles are resolved independently; an ID
/// describes routing, not whether a device is physical or virtual.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observations {
    pub console: Result<String, String>,
    pub communications: Result<String, String>,
    /// Endpoints or sessions the latest snapshot skipped, each naming what failed.
    /// Empty when every active render endpoint and session was read.
    pub enumeration_failures: Vec<String>,
}

impl Observations {
    /// Every observation failed for the same reason (worker unavailable, not yet collected).
    pub fn failed(reason: impl Into<String>) -> Self {
        let reason = reason.into();
        Self {
            console: Err(reason.clone()),
            communications: Err(reason),
            enumeration_failures: Vec::new(),
        }
    }
}

/// The "Listen to this device" setting of one capture endpoint, as Windows stores it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenSetting {
    pub enabled: bool,
    /// Render endpoint ID the capture is played to; `None` is the default playback device.
    pub target_id: Option<String>,
}

/// One active capture endpoint and what could be read of its Listen setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenReading {
    pub endpoint_id: String,
    pub name: String,
    /// `Err` says which read failed; it never stands for "off".
    pub setting: Result<ListenSetting, String>,
}

/// Snapshot provider; called exclusively on the worker thread.
pub trait Backend: Send + 'static {
    fn snapshot(&mut self) -> Result<Vec<Session>, String>;

    /// Collect identity without accessing peak meters.
    fn snapshot_identity(&mut self) -> Result<Vec<Session>, String> {
        Err("identity-only snapshots unsupported by backend".into())
    }

    fn observations(&mut self) -> Observations {
        Observations::failed("default render roles unsupported by backend")
    }

    /// Read-only "Listen to this device" state of every active capture endpoint.
    fn listen_readings(&mut self) -> Result<Vec<ListenReading>, String> {
        Err("Listen to this device unsupported by backend".into())
    }
}

enum Command {
    Active(bool, std::sync::mpsc::Sender<()>),
    Refresh(std::sync::mpsc::Sender<Result<Option<Vec<Session>>, String>>),
    Identity(std::sync::mpsc::Sender<Result<Vec<Session>, String>>),
    Observations(std::sync::mpsc::Sender<Observations>),
    Listen(std::sync::mpsc::Sender<Result<Vec<ListenReading>, String>>),
}

/// A demand-driven worker. Metered refreshes are disabled while inactive;
/// identity-only refreshes are always available when the backend supports them.
pub struct Worker {
    sender: std::sync::mpsc::Sender<Command>,
}

impl Worker {
    pub fn spawn(mut backend: impl Backend) -> Self {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut active = false;
            while let Ok(command) = receiver.recv() {
                match command {
                    Command::Active(value, reply) => {
                        active = value;
                        let _ = reply.send(());
                    }
                    Command::Refresh(reply) => {
                        let result = if active {
                            backend.snapshot().map(Some)
                        } else {
                            Ok(None)
                        };
                        if let Err(error) = &result {
                            tracing::debug!(%error, "routing snapshot failed");
                        }
                        let _ = reply.send(result);
                    }
                    Command::Identity(reply) => {
                        let _ = reply.send(backend.snapshot_identity());
                    }
                    Command::Observations(reply) => {
                        let _ = reply.send(backend.observations());
                    }
                    Command::Listen(reply) => {
                        let _ = reply.send(backend.listen_readings());
                    }
                }
            }
        });
        Self { sender }
    }

    pub fn set_active(&self, active: bool) -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.sender
            .send(Command::Active(active, tx))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())
    }

    pub fn refresh(&self) -> Result<Option<Vec<Session>>, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.sender
            .send(Command::Refresh(tx))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    /// Collect sessions even while hidden, without reading peak meters.
    /// `Ok` means this snapshot completed; `Err` means it did not. This is not
    /// a guarantee that rapidly changing sessions were observed atomically.
    pub fn refresh_identity(&self) -> Result<Vec<Session>, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.sender
            .send(Command::Identity(tx))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    /// Read both default render roles on the same worker as session snapshots.
    pub fn observations(&self) -> Result<Observations, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.sender
            .send(Command::Observations(tx))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())
    }

    /// Read "Listen to this device" for every active capture endpoint, read-only.
    pub fn listen_readings(&self) -> Result<Vec<ListenReading>, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.sender
            .send(Command::Listen(tx))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }
}
