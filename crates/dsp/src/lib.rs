//! Real-time DSP building blocks (filters, dynamics, meters).
//!
//! Rule: nothing in the audio path may allocate, lock or block.

pub mod chain;
pub mod gain;
pub mod meter;
pub mod param;
pub mod processor;
pub mod smoothing;
