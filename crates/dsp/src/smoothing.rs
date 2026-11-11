//! Click-free parameter changes via short linear ramps.

/// Sample rate assumed until [`SmoothedValue::prepare`] is called.
const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;

/// A value that glides linearly to its target over a fixed time.
///
/// Everything here is allocation-free and real-time safe.
#[derive(Debug, Clone, Copy)]
pub struct SmoothedValue {
    current: f32,
    target: f32,
    step: f32,
    remaining_frames: usize,
    ramp_frames: usize,
    ramp_seconds: f32,
}

impl SmoothedValue {
    /// Creates a value at rest at `initial` that ramps over `ramp_seconds`
    /// (at 48 kHz until [`prepare`](Self::prepare) is called).
    pub fn new(initial: f32, ramp_seconds: f32) -> Self {
        let mut value = Self {
            current: initial,
            target: initial,
            step: 0.0,
            remaining_frames: 0,
            ramp_frames: 0,
            ramp_seconds: ramp_seconds.max(0.0),
        };
        value.prepare(DEFAULT_SAMPLE_RATE_HZ);
        value
    }

    /// Converts the ramp time to frames at `sample_rate` and snaps to the target.
    pub fn prepare(&mut self, sample_rate: f32) {
        self.ramp_frames = (self.ramp_seconds * sample_rate).round().max(0.0) as usize;
        self.snap_to_target();
    }

    /// Length of a full ramp in frames.
    pub fn ramp_frames(&self) -> usize {
        self.ramp_frames
    }

    /// Starts a ramp towards `target`. A no-op if it is already the target.
    pub fn set_target(&mut self, target: f32) {
        if target == self.target {
            return;
        }
        self.target = target;
        if self.ramp_frames == 0 {
            self.snap_to_target();
            return;
        }
        self.remaining_frames = self.ramp_frames;
        self.step = (target - self.current) / self.ramp_frames as f32;
    }

    /// Value the ramp is heading to.
    pub fn target(&self) -> f32 {
        self.target
    }

    /// Value at the current position of the ramp.
    pub fn current(&self) -> f32 {
        self.current
    }

    /// True while the value has not yet reached the target.
    pub fn is_smoothing(&self) -> bool {
        self.remaining_frames > 0
    }

    /// Jumps to the target immediately.
    pub fn snap_to_target(&mut self) {
        self.current = self.target;
        self.step = 0.0;
        self.remaining_frames = 0;
    }

    /// Advances one frame and returns the new value; lands exactly on the target.
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        if self.remaining_frames == 0 {
            return self.current;
        }
        self.remaining_frames -= 1;
        if self.remaining_frames == 0 {
            self.current = self.target;
        } else {
            self.current += self.step;
        }
        self.current
    }

    /// Advances `frames` frames at once.
    pub fn skip(&mut self, frames: usize) {
        if frames >= self.remaining_frames {
            self.snap_to_target();
            return;
        }
        self.current += self.step * frames as f32;
        self.remaining_frames -= frames;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: f32 = 1_000.0;
    const RAMP_SECONDS: f32 = 0.010;
    const RAMP_FRAMES: usize = 10;

    fn prepared() -> SmoothedValue {
        let mut value = SmoothedValue::new(0.0, RAMP_SECONDS);
        value.prepare(SAMPLE_RATE);
        value
    }

    #[test]
    fn ramp_length_matches_time_and_sample_rate() {
        assert_eq!(prepared().ramp_frames(), RAMP_FRAMES);
    }

    #[test]
    fn reaches_target_after_exactly_ramp_frames() {
        let mut value = prepared();
        value.set_target(1.0);
        for _ in 0..RAMP_FRAMES - 1 {
            assert!(value.next() < 1.0);
            assert!(value.is_smoothing());
        }
        assert_eq!(value.next(), 1.0);
        assert!(!value.is_smoothing());
        assert_eq!(value.next(), 1.0);
    }

    #[test]
    fn ramp_is_linear() {
        let mut value = prepared();
        value.set_target(1.0);
        assert!((value.next() - 0.1).abs() < 1e-6);
        assert!((value.next() - 0.2).abs() < 1e-6);
    }

    #[test]
    fn skip_matches_stepping() {
        let mut stepped = prepared();
        let mut skipped = prepared();
        stepped.set_target(1.0);
        skipped.set_target(1.0);
        for _ in 0..4 {
            stepped.next();
        }
        skipped.skip(4);
        assert!((stepped.current() - skipped.current()).abs() < 1e-6);
        skipped.skip(100);
        assert_eq!(skipped.current(), 1.0);
        assert!(!skipped.is_smoothing());
    }

    #[test]
    fn snap_jumps_to_target() {
        let mut value = prepared();
        value.set_target(2.0);
        value.snap_to_target();
        assert_eq!(value.current(), 2.0);
        assert!(!value.is_smoothing());
    }

    #[test]
    fn retarget_mid_ramp_starts_from_current_value() {
        let mut value = prepared();
        value.set_target(1.0);
        value.skip(5);
        let midpoint = value.current();
        value.set_target(0.0);
        assert!(value.next() < midpoint);
    }

    #[test]
    fn zero_ramp_time_snaps_immediately() {
        let mut value = SmoothedValue::new(0.0, 0.0);
        value.prepare(SAMPLE_RATE);
        value.set_target(3.0);
        assert!(!value.is_smoothing());
        assert_eq!(value.next(), 3.0);
    }
}
