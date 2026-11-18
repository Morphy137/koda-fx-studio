//! Hardware access for the active microphone, whatever model it is.
//!
//! Placeholder crate. See `docs/roadmap.md` for the phase that implements it. The generic part
//! (capture volume and mute through `IAudioEndpointVolume`, roadmap 7.1) belongs at the crate
//! root and works for any microphone; model-specific features live in their own module.

pub mod k688;
