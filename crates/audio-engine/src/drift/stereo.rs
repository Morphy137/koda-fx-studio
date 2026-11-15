//! Frame-atomic stereo transport and phase-shared drift correction.
//!
//! This is an integration primitive; the existing WASAPI paths still carry mono.

use rtrb::{Consumer, Producer, RingBuffer};

use super::compensator::{DriftSettings, PullReport};
use super::controller::{
    FILL_FILTER_TIME_CONSTANT_S, FillFilter, LOOP_DAMPING, LOOP_NATURAL_FREQUENCY_RAD_PER_S,
    MAX_RATIO_DEVIATION, PiController, PiGains,
};
use super::hermite::interpolate;
use super::policy::max_fill_frames;

/// Creates a bounded SPSC transport measured in whole stereo frames.
/// Construct outside the real-time callback. Push/pop operations do not allocate.
pub fn stereo_ring(capacity_frames: usize) -> (Producer<[f32; 2]>, Consumer<[f32; 2]>) {
    RingBuffer::new(capacity_frames)
}

/// Drift correction for a stereo ring. Both channels use one read position and phase.
pub struct StereoDriftCompensator {
    consumer: Consumer<[f32; 2]>,
    history: [[f32; 2]; 4],
    phase: f64,
    controller: PiController,
    filter: FillFilter,
    settings: DriftSettings,
    max_fill: usize,
    primed: bool,
}

impl StereoDriftCompensator {
    pub fn new(consumer: Consumer<[f32; 2]>, settings: DriftSettings) -> Self {
        let gains = PiGains::for_loop(
            settings.sample_rate,
            LOOP_NATURAL_FREQUENCY_RAD_PER_S,
            LOOP_DAMPING,
        );
        Self {
            consumer,
            history: [[0.0; 2]; 4],
            phase: 0.0,
            controller: PiController::new(gains, MAX_RATIO_DEVIATION),
            filter: FillFilter::new(FILL_FILTER_TIME_CONSTANT_S, 0.0),
            max_fill: max_fill_frames(settings.priming_fill_frames),
            settings,
            primed: false,
        }
    }

    pub fn set_fill_levels(&mut self, target: usize, priming: usize) {
        self.settings.target_fill_frames = target;
        self.settings.priming_fill_frames = priming.max(target);
        self.max_fill = max_fill_frames(self.settings.priming_fill_frames);
        self.primed = false;
    }
    pub fn is_primed(&self) -> bool {
        self.primed
    }
    pub fn into_consumer(self) -> Consumer<[f32; 2]> {
        self.consumer
    }
    pub fn flush(&mut self) {
        self.discard(self.consumer.slots());
        self.primed = false;
    }
    fn discard(&mut self, frames: usize) {
        if frames > 0
            && let Ok(chunk) = self.consumer.read_chunk(frames)
        {
            chunk.commit_all();
        }
    }
    /// Fills an output block without allocation; a shortage silences the remaining frames.
    pub fn pull(&mut self, out: &mut [[f32; 2]]) -> PullReport {
        let mut report = PullReport {
            audible: false,
            just_primed: false,
            startup_discarded_frames: 0,
            resync_discarded_frames: 0,
            underrun_frames: 0,
            smoothed_fill_frames: 0.0,
            ratio: 1.0,
        };
        if !self.primed {
            let queued = self.consumer.slots();
            if queued < self.settings.priming_fill_frames || queued < 4 {
                out.fill([0.0; 2]);
                return report;
            }
            let backlog = queued - self.settings.priming_fill_frames.max(4);
            self.discard(backlog);
            for slot in &mut self.history {
                match self.consumer.pop() {
                    Ok(frame) => *slot = frame,
                    Err(_) => {
                        out.fill([0.0; 2]);
                        return report;
                    }
                }
            }
            self.phase = 0.0;
            self.filter.reset(self.settings.target_fill_frames as f64);
            self.controller.reset();
            self.primed = true;
            report.just_primed = true;
            report.startup_discarded_frames = backlog;
        }
        report.audible = true;
        let queued = self.consumer.slots();
        if queued > self.max_fill {
            let excess = queued - self.settings.priming_fill_frames;
            self.discard(excess);
            report.resync_discarded_frames = excess;
        }
        let dt = out.len() as f64 / self.settings.sample_rate;
        let smoothed = self.filter.update(self.consumer.slots() as f64, dt);
        let ratio = self
            .controller
            .update(smoothed - self.settings.target_fill_frames as f64, dt);
        report.smoothed_fill_frames = smoothed as f32;
        report.ratio = ratio;
        for index in 0..out.len() {
            self.phase += ratio;
            while self.phase >= 1.0 {
                match self.consumer.pop() {
                    Ok(frame) => {
                        self.history.copy_within(1.., 0);
                        self.history[3] = frame;
                        self.phase -= 1.0;
                    }
                    Err(_) => {
                        if let Some(rest) = out.get_mut(index..) {
                            report.underrun_frames = rest.len();
                            rest.fill([0.0; 2]);
                        }
                        self.primed = false;
                        return report;
                    }
                }
            }
            let [a, b, c, d] = self.history;
            if let Some(slot) = out.get_mut(index) {
                *slot = [
                    interpolate(&[a[0], b[0], c[0], d[0]], self.phase as f32),
                    interpolate(&[a[1], b[1], c[1], d[1]], self.phase as f32),
                ];
            }
        }
        report
    }
}
