//! The only module of the crate that contains `unsafe` code.
//!
//! Thin safe wrappers around COM, WASAPI and MMCSS (denormal flushing lives in `fs-dsp`).
//! Each `unsafe` block is as small as possible and justified by a `SAFETY` comment; resources
//! are owned by RAII types.

mod client;
mod com;
mod endpoint;
mod loopback;
mod notify;
mod packet;

pub use client::AudioClient;
pub use com::{ComGuard, EventHandle, MmcssRegistration, WaitOutcome};
pub use endpoint::{create_enumerator, default_endpoint_id, list_endpoints, open_endpoint};
pub use fs_dsp::denormals::flush_denormals;
pub use loopback::LoopbackStream;
pub use notify::DeviceNotifications;
pub use packet::{CapturePacket, RenderPacket, next_packet_frames};
