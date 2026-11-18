//! Pure capture-level logic: the dB range of an endpoint, clamping, snapping to its step and the
//! slider mapping. No I/O, so it is tested without hardware.

/// GUID the app passes as the event context of every change it makes, as a `u128`
/// (`GUID::to_u128`). The change callback compares it to ignore echoes of our own writes.
pub const OWN_EVENT_CONTEXT: u128 = 0x6b0d_a1f4_3c5e_4f1b_9a77_4b6f_6b0d_a1f4;

/// Whether a change notification carries our own event context (an echo of our write).
pub fn is_own_echo(context: u128) -> bool {
    context == OWN_EVENT_CONTEXT
}

/// The level range of a capture endpoint as `IAudioEndpointVolume::GetVolumeRange` reports it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeRange {
    pub min_db: f32,
    pub max_db: f32,
    /// Increment between two valid levels; `0` means the device did not report one.
    pub step_db: f32,
}

impl VolumeRange {
    /// A range the user can actually move through.
    pub fn is_adjustable(&self) -> bool {
        self.max_db > self.min_db
    }

    /// Clamps `db` into the range and snaps it to the nearest step counted from the minimum.
    pub fn clamp_snap(&self, db: f32) -> f32 {
        if !db.is_finite() {
            return self.min_db;
        }
        let clamped = db.clamp(self.min_db, self.max_db);
        if self.step_db <= 0.0 {
            return clamped;
        }
        let steps = ((clamped - self.min_db) / self.step_db).round();
        (self.min_db + steps * self.step_db).min(self.max_db)
    }

    /// Position of `db` along the range, `0.0` at the minimum and `1.0` at the maximum.
    pub fn to_fraction(&self, db: f32) -> f32 {
        if !self.is_adjustable() {
            return 0.0;
        }
        ((db - self.min_db) / (self.max_db - self.min_db)).clamp(0.0, 1.0)
    }

    /// Inverse of [`to_fraction`](Self::to_fraction), snapped to the step.
    pub fn from_fraction(&self, fraction: f32) -> f32 {
        let fraction = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.clamp_snap(self.min_db + fraction * (self.max_db - self.min_db))
    }
}

/// What Windows currently holds for the capture endpoint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MicLevel {
    /// Master level in decibels.
    pub db: f32,
    /// The same level as Windows' own 0..1 scalar (the percentage in the Sound panel).
    pub scalar: f32,
    pub muted: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANGE: VolumeRange = VolumeRange {
        min_db: -20.0,
        max_db: 20.0,
        step_db: 0.5,
    };

    #[test]
    fn clamps_to_the_range() {
        assert_eq!(RANGE.clamp_snap(-99.0), -20.0);
        assert_eq!(RANGE.clamp_snap(99.0), 20.0);
    }

    #[test]
    fn snaps_to_the_nearest_step() {
        assert_eq!(RANGE.clamp_snap(3.2), 3.0);
        assert_eq!(RANGE.clamp_snap(3.3), 3.5);
    }

    #[test]
    fn a_missing_step_keeps_the_value() {
        let range = VolumeRange {
            step_db: 0.0,
            ..RANGE
        };
        assert_eq!(range.clamp_snap(3.27), 3.27);
    }

    #[test]
    fn non_finite_input_falls_back_to_the_minimum() {
        assert_eq!(RANGE.clamp_snap(f32::NAN), -20.0);
        assert_eq!(RANGE.from_fraction(f32::NAN), -20.0);
    }

    #[test]
    fn snapping_never_overshoots_the_maximum() {
        let range = VolumeRange {
            min_db: 0.0,
            max_db: 10.0,
            step_db: 3.0,
        };
        assert_eq!(range.clamp_snap(10.0), 9.0);
    }

    #[test]
    fn fraction_round_trips() {
        for db in [-20.0, -7.5, 0.0, 13.0, 20.0] {
            let back = RANGE.from_fraction(RANGE.to_fraction(db));
            assert!((back - db).abs() < 1e-4, "{db} -> {back}");
        }
        assert_eq!(RANGE.to_fraction(0.0), 0.5);
    }

    #[test]
    fn a_fixed_range_is_not_adjustable() {
        let fixed = VolumeRange {
            min_db: 0.0,
            max_db: 0.0,
            step_db: 0.0,
        };
        assert!(!fixed.is_adjustable());
        assert_eq!(fixed.to_fraction(0.0), 0.0);
        assert_eq!(fixed.from_fraction(0.7), 0.0);
    }

    #[test]
    fn only_our_context_is_an_echo() {
        assert!(is_own_echo(OWN_EVENT_CONTEXT));
        assert!(!is_own_echo(0));
        assert!(!is_own_echo(OWN_EVENT_CONTEXT + 1));
    }
}
