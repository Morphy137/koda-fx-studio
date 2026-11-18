//! Creative voice effects for the voice chain: pitch and formant shifting, robot, radio,
//! echo, reverb, vocoder.
//!
//! Pure DSP: no I/O and no OS calls. Every effect implements [`fs_dsp::Processor`] and
//! follows its real-time contract (no allocation, locks, logging or panics in `process`).
//! See the "Fase 4" section of `docs/roadmap.md`.

pub mod effects;
pub mod pitch;
