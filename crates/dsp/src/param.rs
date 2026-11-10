//! Lock-free parameters shared between the control thread and the audio thread.
//!
//! All reads and writes use relaxed atomics: a parameter is an independent
//! value, so no ordering with other memory is required.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// An `f32` stored as its bit pattern in an [`AtomicU32`].
///
/// Real-time safe: `load` and `store` are wait-free.
#[derive(Debug)]
pub struct AtomicF32 {
    bits: AtomicU32,
}

impl AtomicF32 {
    /// Creates an atomic holding `value`.
    pub fn new(value: f32) -> Self {
        Self {
            bits: AtomicU32::new(value.to_bits()),
        }
    }

    /// Reads the current value. Real-time safe.
    #[inline]
    pub fn load(&self) -> f32 {
        f32::from_bits(self.bits.load(Ordering::Relaxed))
    }

    /// Overwrites the value. Real-time safe.
    #[inline]
    pub fn store(&self, value: f32) {
        self.bits.store(value.to_bits(), Ordering::Relaxed);
    }
}

/// A cloneable handle to a shared, range-clamped `f32` parameter.
///
/// All clones refer to the same value. `get` and `set` are wait-free, so the
/// UI thread can write while the audio thread reads.
#[derive(Debug, Clone)]
pub struct FloatParam {
    value: Arc<AtomicF32>,
    min: f32,
    max: f32,
}

impl FloatParam {
    /// Creates a parameter limited to `min..=max` (swapped if given in the wrong
    /// order) holding `initial`, clamped into that range. Allocates.
    pub fn new(initial: f32, min: f32, max: f32) -> Self {
        let (min, max) = if min <= max { (min, max) } else { (max, min) };
        let param = Self {
            value: Arc::new(AtomicF32::new(min)),
            min,
            max,
        };
        param.set(initial);
        param
    }

    /// Current value. Real-time safe.
    #[inline]
    pub fn get(&self) -> f32 {
        self.value.load()
    }

    /// Stores `value` clamped to the range. NaN is ignored. Real-time safe.
    #[inline]
    pub fn set(&self, value: f32) {
        if value.is_nan() {
            return;
        }
        self.value.store(value.max(self.min).min(self.max));
    }

    /// Lower bound of the range.
    pub fn min(&self) -> f32 {
        self.min
    }

    /// Upper bound of the range.
    pub fn max(&self) -> f32 {
        self.max
    }
}

/// A cloneable handle to a shared boolean parameter.
#[derive(Debug, Clone)]
pub struct BoolParam {
    value: Arc<AtomicBool>,
}

impl BoolParam {
    /// Creates a parameter holding `initial`. Allocates.
    pub fn new(initial: bool) -> Self {
        Self {
            value: Arc::new(AtomicBool::new(initial)),
        }
    }

    /// Current value. Real-time safe.
    #[inline]
    pub fn get(&self) -> bool {
        self.value.load(Ordering::Relaxed)
    }

    /// Stores `value`. Real-time safe.
    #[inline]
    pub fn set(&self, value: bool) {
        self.value.store(value, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn atomic_f32_round_trips_bits() {
        let atomic = AtomicF32::new(1.5);
        assert_eq!(atomic.load(), 1.5);
        atomic.store(-0.25);
        assert_eq!(atomic.load(), -0.25);
    }

    #[test]
    fn float_param_clamps_on_set_and_new() {
        let param = FloatParam::new(100.0, -10.0, 10.0);
        assert_eq!(param.get(), 10.0);
        param.set(-50.0);
        assert_eq!(param.get(), -10.0);
        param.set(3.0);
        assert_eq!(param.get(), 3.0);
    }

    #[test]
    fn float_param_ignores_nan_and_swaps_bad_range() {
        let param = FloatParam::new(0.0, 5.0, -5.0);
        assert_eq!((param.min(), param.max()), (-5.0, 5.0));
        param.set(f32::NAN);
        assert_eq!(param.get(), 0.0);
    }

    #[test]
    fn clones_share_the_value() {
        let param = FloatParam::new(0.0, 0.0, 1.0);
        let handle = param.clone();
        handle.set(0.75);
        assert_eq!(param.get(), 0.75);
    }

    #[test]
    fn writes_are_visible_across_threads() {
        let param = FloatParam::new(0.0, 0.0, 1000.0);
        let writer = param.clone();
        thread::spawn(move || writer.set(42.0))
            .join()
            .expect("writer thread panicked");
        assert_eq!(param.get(), 42.0);
    }

    #[test]
    fn bool_param_is_shared_across_threads() {
        let param = BoolParam::new(false);
        let writer = param.clone();
        thread::spawn(move || writer.set(true))
            .join()
            .expect("writer thread panicked");
        assert!(param.get());
    }
}
