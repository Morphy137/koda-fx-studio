//! WASAPI capture/render engine of Fifine Studio.
//!
//! Three real-time threads (capture and processing, cable output, monitor output) exchange mono
//! audio through lock-free rings; a drift compensator reconciles their independent clocks.
//! The control side talks to them only through atomics and `rtrb` queues.
//!
//! A supervisor thread owns the session: when a stream fails or a device is plugged, unplugged
//! or replaced, it tears the session down and starts a new one (see [`Engine::start`]).
//!
//! ```text
//! microphone --WASAPI shared--> capture thread --ring--> cable thread --exclusive--> CABLE Input
//!                                      |
//!                                      +--ring (only while monitoring)--> monitor thread --shared--> headphones
//! ```
//!
//! All `unsafe` code lives in the private `sys` module.

mod config;
mod convert;
mod device_scan;
mod devices;
mod drift;
mod engine;
mod error;
mod events;
mod format;
mod gain;
mod latency;
mod meter;
mod pipeline;
mod plan;
mod post_chain;
mod published;
mod render;
mod shared;
mod signals;
mod silence;
mod status;
mod streams;
mod supervisor;
mod sys;
mod threads;

pub use config::{
    EngineConfig, MAX_MONITOR_GAIN_DB, MIN_MONITOR_GAIN_DB, ResolvedDevices, resolve_devices,
};
pub use convert::write_stereo_frames;
pub use device_scan::list_devices;
pub use devices::{
    DefaultDevices, DeviceFlow, DeviceInfo, DeviceKind, classify, default_cable_device,
    default_capture_device, default_monitor_device, pick_default_devices,
};
pub use drift::{DriftSettings, PullReport, StereoDriftCompensator, stereo_ring};
pub use engine::Engine;
pub use error::{EngineError, Result};
pub use events::{DEVICE_INVALIDATED_HRESULT, EngineEvent};
pub use format::ENGINE_SAMPLE_RATE;
pub use post_chain::{PostChainMix, mix_post_chain};
pub use silence::HARDWARE_MUTE_MIN_MS;
pub use status::{
    EngineState, EngineStatus, LatencyEstimate, LevelReading, MonitorAvailability,
    MonitorUnavailableReason, PathStatus, ReconnectReason, SampleFormat, StreamFailure, StreamInfo,
    StreamMode, StreamRole,
};
