//! WASAPI capture/render engine of Koda FX.
//!
//! Three real-time threads (capture and processing, cable output, monitor output) exchange stereo
//! audio through lock-free rings; a drift compensator reconciles their independent clocks. The
//! voice chain is mono; after it, an optional external stereo source (the soundboard) is mixed in
//! on the capture thread, so the voice gets no extra latency and the source shares the voice's
//! drift handling.
//! The control side talks to them only through atomics and `rtrb` queues.
//!
//! A supervisor thread owns the session: when a stream fails or a device is plugged, unplugged
//! or replaced, it tears the session down and starts a new one (see [`Engine::start`]).
//!
//! ```text
//! microphone --WASAPI shared--> capture thread --ring--> cable thread --exclusive--> CABLE Input
//!                                      |
//!                                      +--ring (only while monitoring)--> monitor thread --shared--> headphones
//!
//! (voice chain, then post-chain mix, run on the capture thread; "monitoring" means voice
//! monitoring or source monitoring)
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
mod feedback;
mod feedback_watch;
mod format;
mod gain;
mod latency;
mod meter;
mod mute_gate;
mod output_risk;
mod pipeline;
mod plan;
mod post_chain;
mod published;
mod reference;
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
pub use convert::write_stereo_as_frames;
pub use device_scan::list_devices;
pub use devices::{
    DefaultDevices, DeviceFlow, DeviceInfo, DeviceKind, MicProfile, classify, default_cable_device,
    default_capture_device, default_monitor_device, is_virtual_cable_capture, pick_default_devices,
};
pub use drift::{DriftCompensator, DriftSettings, Frame, PullReport};
pub use engine::Engine;
pub use error::{EngineError, Result};
pub use events::{DEVICE_INVALIDATED_HRESULT, EngineEvent};
pub use format::ENGINE_SAMPLE_RATE;
pub use mute_gate::{GateOutcome, VOICE_GATE_RAMP_SECONDS, VoiceMuteGate};
pub use output_risk::OutputRisk;
pub use post_chain::{
    DuckSettings, MAX_DUCK_DEPTH_DB, MAX_DUCK_TIME_MS, MAX_SOURCE_GAIN, MIN_DUCK_TIME_MS,
    PostChainConfig, PostChainSource, PostMixSettings, PostMixer, SAFETY_KNEE, safety_stage,
};
pub use reference::{
    ReferenceCapture, ReferenceCaptureState, ReferenceCaptureStatus, ReferenceSink,
};
pub use silence::{HARDWARE_MUTE_MIN_MS, HARDWARE_UNMUTE_MIN_MS};
pub use status::{
    EngineState, EngineStatus, FeedbackStatus, LatencyEstimate, LevelReading, MonitorAvailability,
    MonitorUnavailableReason, PathStatus, ReconnectReason, SampleFormat, StreamFailure, StreamInfo,
    StreamMode, StreamRole,
};
