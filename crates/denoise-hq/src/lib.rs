//! High-quality noise suppression with DeepFilterNet 3, plus the engine selector that lets the
//! voice chain's denoise module switch between it and RNNoise.
//!
//! DeepFilterNet 3 is far heavier than RNNoise, so it never runs inside the audio callback:
//! [`HqDenoiser`] hands 10 ms frames to a worker thread through lock-free SPSC rings and plays
//! the results back a fixed number of frames later (see [`LATENCY_FRAMES`]). The model weights
//! are embedded in `deep-filter-rt`, which is why this lives in its own crate and `fs-dsp`
//! stays free of the dependency.
//!
//! [`DenoiseSelector`] owns both engines behind one set of parameters and switches between them
//! without a click: the incoming engine is warmed up on the live signal, then cross-faded in.

mod hq;
mod selector;
mod worker;

pub use hq::{HqDenoiser, HqHandle, HqStatus, LATENCY_FRAMES, MODEL_DELAY_FRAMES, PIPELINE_FRAMES};
pub use selector::{DenoiseEngine, DenoiseSelector, EngineControl, FADE_SECONDS};
pub use worker::HOP_FRAMES;
