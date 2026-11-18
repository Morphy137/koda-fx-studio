//! Hardware access for the active microphone, whatever model it is.
//!
//! The generic part (capture volume and mute through `IAudioEndpointVolume`, roadmap 7.1) lives
//! at the crate root and works for any microphone: pure level logic in [`level`], a worker that
//! owns the COM objects in [`worker`], and the Windows backend in `windows_backend`.
//! Model-specific features live in their own module ([`k688`]).

pub mod fake;
pub mod k688;
pub mod level;
#[cfg(windows)]
mod windows_backend;
pub mod worker;

pub use level::{MicLevel, OWN_EVENT_CONTEXT, VolumeRange, is_own_echo};
#[cfg(windows)]
pub use windows_backend::{WindowsBackend, capture_endpoints};
pub use worker::{
    Binding, COMMAND_TIMEOUT, ChangeNotifier, MicVolumeError, VolumeBackend, VolumeEvent,
    VolumeWorker,
};
