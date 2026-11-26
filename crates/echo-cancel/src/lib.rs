//! Acoustic echo cancellation for the voice chain.
//!
//! * [`EchoCanceller`]: a [`fs_dsp::processor::Processor`] running WebRTC's AEC3 (the pure-Rust
//!   `sonora` port) on the microphone, with the far-end reference read from a lock-free ring.
//! * [`ReferenceProducer`]: the ring's writing end, fed by the loopback capture thread of
//!   `fs-audio-engine` with what the PC plays (excluding Koda FX itself).
//!
//! Pure DSP: no I/O and no OS calls. See `docs/adr/0003-echo-cancellation-aec3.md`.

mod aligner;
mod canceller;
mod reference;
mod strength;

pub use aligner::{PRIME_FILL, RESYNC_FILL, TARGET_FILL};
pub use canceller::{
    AEC3_LATENCY_FRAMES, AlignmentStats, EchoCancelParams, EchoCancelState, EchoCanceller,
    FRAME_SIZE,
};
pub use reference::{
    REFERENCE_RING_CAPACITY, REFERENCE_SAMPLE_RATE, ReferenceProducer, ReferenceStatus,
};
pub use strength::Strength;
