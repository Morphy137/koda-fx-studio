//! Real-time DSP building blocks (filters, dynamics, meters).
//!
//! Rule: nothing in the audio path may allocate, lock or block.

pub mod gain;
