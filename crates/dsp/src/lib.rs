//! Real-time DSP building blocks (filters, dynamics, meters).
//!
//! Rule: nothing in the audio path may allocate, lock or block.

pub mod biquad;
pub mod chain;
pub mod compressor;
pub mod deesser;
pub mod denoise;
pub mod denormals;
pub mod envelope;
pub mod eq;
pub mod gain;
pub mod gate;
pub mod limiter;
pub mod loudness;
pub mod meter;
pub mod oversampling;
pub mod param;
pub mod processor;
pub mod saturation;
pub mod smoothing;
pub mod util;
