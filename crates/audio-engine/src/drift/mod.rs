//! Clock-drift compensation between the capture clock and an output device clock.
//!
//! A lock-free ring carries mono samples from the capture thread to an output thread. The
//! output side reads through a Hermite resampler whose ratio is steered by a PI controller so
//! that the ring fill stays at its target even though the two clocks differ.

mod compensator;
mod controller;
mod hermite;
mod policy;
mod stereo;

pub use compensator::{DriftCompensator, DriftSettings, PullReport};
pub use policy::{
    CABLE_FILL_MARGIN_MS, MONITOR_FILL_MARGIN_MS, RING_CAPACITY_FRAMES, priming_fill_frames,
    shared_target_padding_frames, target_fill_frames, writable_frames,
};
pub use stereo::{StereoDriftCompensator, stereo_ring};
