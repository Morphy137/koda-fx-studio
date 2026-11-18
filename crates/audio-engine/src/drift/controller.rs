//! The control loop that steers the resampling ratio from the ring fill level.

/// Largest deviation of the resampling ratio from 1.0 (0.5 %).
pub const MAX_RATIO_DEVIATION: f64 = 0.005;
/// Natural frequency of the fill-level loop, in radians per second (settles in about ten seconds).
pub const LOOP_NATURAL_FREQUENCY_RAD_PER_S: f64 = 0.5;
/// Damping of the fill-level loop (1.0 = critically damped).
pub const LOOP_DAMPING: f64 = 1.0;
/// Time constant of the fill-level low-pass filter, in seconds.
pub const FILL_FILTER_TIME_CONSTANT_S: f64 = 0.25;

/// Proportional and integral gains, in ratio units per frame of fill error.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PiGains {
    pub proportional: f64,
    /// Per second.
    pub integral: f64,
}

impl PiGains {
    /// Gains that give the closed loop the requested natural frequency and damping.
    ///
    /// The plant is an integrator: with the ratio offset `u`, the fill changes by
    /// `-sample_rate * u` frames per second. With `u = kp * e + ki * integral(e)` the error obeys
    /// `e'' + sample_rate * kp * e' + sample_rate * ki * e = 0`, so
    /// `kp = 2 * damping * wn / sample_rate` and `ki = wn^2 / sample_rate`.
    pub fn for_loop(sample_rate: f64, natural_frequency_rad_per_s: f64, damping: f64) -> Self {
        Self {
            proportional: 2.0 * damping * natural_frequency_rad_per_s / sample_rate,
            integral: natural_frequency_rad_per_s * natural_frequency_rad_per_s / sample_rate,
        }
    }
}

/// PI controller producing the resampling ratio (input frames consumed per output frame).
#[derive(Debug, Clone)]
pub struct PiController {
    gains: PiGains,
    max_deviation: f64,
    integral_term: f64,
}

impl PiController {
    pub fn new(gains: PiGains, max_deviation: f64) -> Self {
        Self {
            gains,
            max_deviation,
            integral_term: 0.0,
        }
    }

    /// Advances the controller by `dt_seconds` with `error_frames = fill - target` (positive
    /// means the ring is too full, so the ratio rises to consume faster). Returns the ratio.
    pub fn update(&mut self, error_frames: f64, dt_seconds: f64) -> f64 {
        let proportional_term = self.gains.proportional * error_frames;
        // Clamping the integral term is the anti-windup: it can never ask for more than the limit.
        self.integral_term = (self.integral_term + self.gains.integral * error_frames * dt_seconds)
            .clamp(-self.max_deviation, self.max_deviation);
        let deviation =
            (proportional_term + self.integral_term).clamp(-self.max_deviation, self.max_deviation);
        1.0 + deviation
    }

    pub fn reset(&mut self) {
        self.integral_term = 0.0;
    }
}

/// One-pole low-pass filter for the measured fill level.
#[derive(Debug, Clone)]
pub struct FillFilter {
    time_constant_s: f64,
    state: f64,
}

impl FillFilter {
    pub fn new(time_constant_s: f64, initial: f64) -> Self {
        Self {
            time_constant_s,
            state: initial,
        }
    }

    pub fn reset(&mut self, value: f64) {
        self.state = value;
    }

    #[cfg(test)]
    pub fn value(&self) -> f64 {
        self.state
    }

    /// Moves the filter towards `input` over `dt_seconds`.
    pub fn update(&mut self, input: f64, dt_seconds: f64) -> f64 {
        let weight = dt_seconds / (self.time_constant_s + dt_seconds);
        self.state += weight * (input - self.state);
        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: f64 = 48_000.0;
    const BLOCK_DT: f64 = 96.0 / SAMPLE_RATE;

    fn controller() -> PiController {
        PiController::new(
            PiGains::for_loop(SAMPLE_RATE, LOOP_NATURAL_FREQUENCY_RAD_PER_S, LOOP_DAMPING),
            MAX_RATIO_DEVIATION,
        )
    }

    #[test]
    fn gains_follow_the_loop_design() {
        let gains = PiGains::for_loop(48_000.0, 0.5, 1.0);
        assert!((gains.proportional - 1.0 / 48_000.0).abs() < 1e-12);
        assert!((gains.integral - 0.25 / 48_000.0).abs() < 1e-12);
    }

    #[test]
    fn no_error_gives_unity_ratio() {
        let mut controller = controller();
        assert_eq!(controller.update(0.0, BLOCK_DT), 1.0);
    }

    #[test]
    fn a_full_ring_raises_the_ratio_and_an_empty_one_lowers_it() {
        let mut controller = controller();
        assert!(controller.update(100.0, BLOCK_DT) > 1.0);
        controller.reset();
        assert!(controller.update(-100.0, BLOCK_DT) < 1.0);
    }

    #[test]
    fn the_ratio_is_clamped() {
        let mut controller = controller();
        for _ in 0..10_000 {
            let ratio = controller.update(1.0e6, BLOCK_DT);
            assert!(ratio <= 1.0 + MAX_RATIO_DEVIATION + 1e-12);
        }
        for _ in 0..10_000 {
            let ratio = controller.update(-1.0e6, BLOCK_DT);
            assert!(ratio >= 1.0 - MAX_RATIO_DEVIATION - 1e-12);
        }
    }

    #[test]
    fn integral_term_does_not_wind_up_past_the_limit() {
        let mut controller = controller();
        for _ in 0..100_000 {
            controller.update(1.0e6, BLOCK_DT);
        }
        // After the error flips sign the output must leave saturation immediately.
        let ratio = controller.update(-1.0e6, BLOCK_DT);
        assert!(ratio < 1.0 + MAX_RATIO_DEVIATION);
    }

    #[test]
    fn closed_loop_cancels_a_constant_clock_offset() {
        // Plant: fill' = offset_frames_per_s - sample_rate * (ratio - 1).
        let offset_frames_per_s = 24.0; // +500 ppm of 48 kHz
        let mut controller = controller();
        let mut error = 0.0;
        let mut ratio = 1.0;
        for _ in 0..(120.0 / BLOCK_DT) as usize {
            ratio = controller.update(error, BLOCK_DT);
            error += (offset_frames_per_s - SAMPLE_RATE * (ratio - 1.0)) * BLOCK_DT;
        }
        assert!(error.abs() < 1.0, "residual error {error}");
        assert!((ratio - 1.0 - 500e-6).abs() < 1e-6);
    }

    #[test]
    fn filter_converges_to_a_constant_input() {
        let mut filter = FillFilter::new(FILL_FILTER_TIME_CONSTANT_S, 0.0);
        for _ in 0..5_000 {
            filter.update(10.0, BLOCK_DT);
        }
        assert!((filter.value() - 10.0).abs() < 1e-3);
    }

    #[test]
    fn filter_reset_sets_the_state() {
        let mut filter = FillFilter::new(FILL_FILTER_TIME_CONSTANT_S, 0.0);
        filter.reset(576.0);
        assert_eq!(filter.value(), 576.0);
    }
}
