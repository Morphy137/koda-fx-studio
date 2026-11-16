//! Ring reader with priming, resampling and fill-level control.

use rtrb::Consumer;

use super::controller::{
    FILL_FILTER_TIME_CONSTANT_S, FillFilter, LOOP_DAMPING, LOOP_NATURAL_FREQUENCY_RAD_PER_S,
    MAX_RATIO_DEVIATION, PiController, PiGains,
};
use super::frame::Frame;
use super::hermite::HermiteResampler;
use super::policy::max_fill_frames;

/// Static parameters of a [`DriftCompensator`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriftSettings {
    pub sample_rate: f64,
    /// Mean ring fill the controller steers towards, in frames.
    pub target_fill_frames: usize,
    /// Ring fill at which playback starts, in frames (at least the target).
    pub priming_fill_frames: usize,
}

impl DriftSettings {
    pub fn new(sample_rate: u32, target_fill_frames: usize, priming_fill_frames: usize) -> Self {
        Self {
            sample_rate: f64::from(sample_rate),
            target_fill_frames,
            priming_fill_frames: priming_fill_frames.max(target_fill_frames),
        }
    }
}

/// What happened during one [`DriftCompensator::pull`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PullReport {
    /// False when the whole block is silence because the ring is still priming.
    pub audible: bool,
    /// True on the call that started playback (after priming or after an underrun).
    pub just_primed: bool,
    /// Frames discarded above the target when playback started (start-up backlog).
    pub startup_discarded_frames: usize,
    /// Frames discarded because the ring grew far beyond its target.
    pub resync_discarded_frames: usize,
    /// Frames of the block replaced by silence because the ring ran dry.
    pub underrun_frames: usize,
    /// Low-pass-filtered ring fill, in frames.
    pub smoothed_fill_frames: f32,
    /// Input frames consumed per output frame during this block.
    pub ratio: f64,
}

impl PullReport {
    fn priming() -> Self {
        Self {
            audible: false,
            just_primed: false,
            startup_discarded_frames: 0,
            resync_discarded_frames: 0,
            underrun_frames: 0,
            smoothed_fill_frames: 0.0,
            ratio: 1.0,
        }
    }
}

/// Reads frames (mono samples or stereo frames) from the ring at a steered rate.
///
/// Playback starts only once the ring holds the target fill (anything above it is discarded as
/// start-up backlog) and restarts the same way after an underrun. Everything here is
/// allocation-free and lock-free after construction.
pub struct DriftCompensator<F: Frame = f32> {
    consumer: Consumer<F>,
    resampler: HermiteResampler<F>,
    controller: PiController,
    fill_filter: FillFilter,
    settings: DriftSettings,
    max_fill_frames: usize,
    primed: bool,
}

impl<F: Frame> DriftCompensator<F> {
    pub fn new(consumer: Consumer<F>, settings: DriftSettings) -> Self {
        let gains = PiGains::for_loop(
            settings.sample_rate,
            LOOP_NATURAL_FREQUENCY_RAD_PER_S,
            LOOP_DAMPING,
        );
        Self {
            consumer,
            resampler: HermiteResampler::new(),
            controller: PiController::new(gains, MAX_RATIO_DEVIATION),
            fill_filter: FillFilter::new(FILL_FILTER_TIME_CONSTANT_S, 0.0),
            settings,
            max_fill_frames: max_fill_frames(settings.priming_fill_frames),
            primed: false,
        }
    }

    #[cfg(test)]
    pub fn target_fill_frames(&self) -> usize {
        self.settings.target_fill_frames
    }

    /// Changes the fill levels; playback restarts from the priming state.
    pub fn set_fill_levels(&mut self, target_fill_frames: usize, priming_fill_frames: usize) {
        self.settings.target_fill_frames = target_fill_frames;
        self.settings.priming_fill_frames = priming_fill_frames.max(target_fill_frames);
        self.max_fill_frames = max_fill_frames(self.settings.priming_fill_frames);
        self.primed = false;
    }

    /// Gives the ring back, with whatever is still queued, so a later stream can reuse it.
    pub fn into_consumer(self) -> Consumer<F> {
        self.consumer
    }

    pub fn is_primed(&self) -> bool {
        self.primed
    }

    /// Frames currently waiting in the ring.
    #[cfg(test)]
    pub fn queued_frames(&self) -> usize {
        self.consumer.slots()
    }

    /// Discards everything in the ring and returns to the priming state.
    pub fn flush(&mut self) {
        let queued = self.consumer.slots();
        self.discard(queued);
        self.primed = false;
    }

    /// Fills `out` with resampled audio, or with silence while priming.
    pub fn pull(&mut self, out: &mut [F]) -> PullReport {
        self.pull_with_producer_lead(out, 0.0)
    }

    /// Like [`DriftCompensator::pull`], with `producer_lead_frames` of the queued frames known to
    /// have arrived ahead of a steady producer (see [`super::producer_lead_frames`]); they are left
    /// out of the fill the controller steers.
    ///
    /// The producer delivers whole bursts, so the raw fill seen at a request depends on where the
    /// request falls in the burst cycle. When the output requests as much as one burst per event
    /// (the monitor), that position hardly moves, and every time clock drift carries a burst
    /// across a request the raw fill jumps by a whole burst: the controller then swings the ratio
    /// to its limit (an audible pitch wobble), and while the jump flickers back and forth under
    /// scheduling jitter it starts playback with no margin, so late bursts cause underruns.
    pub fn pull_with_producer_lead(
        &mut self,
        out: &mut [F],
        producer_lead_frames: f64,
    ) -> PullReport {
        let mut report = PullReport::priming();
        if !self.primed {
            let startup_discarded = match self.try_prime() {
                Some(discarded) => discarded,
                None => {
                    out.fill(F::SILENCE);
                    return report;
                }
            };
            report.just_primed = true;
            report.startup_discarded_frames = startup_discarded;
        }
        report.audible = true;
        report.resync_discarded_frames = self.resync_if_overfull();

        let dt_seconds = out.len() as f64 / self.settings.sample_rate;
        let queued = self.consumer.slots() as f64;
        let lead = if producer_lead_frames.is_finite() {
            producer_lead_frames.clamp(0.0, queued)
        } else {
            0.0
        };
        let fill = queued - lead;
        let smoothed = self.fill_filter.update(fill, dt_seconds);
        let error = smoothed - self.settings.target_fill_frames as f64;
        let ratio = self.controller.update(error, dt_seconds);
        report.smoothed_fill_frames = smoothed as f32;
        report.ratio = ratio;

        report.underrun_frames = self.render(out, ratio);
        if report.underrun_frames > 0 {
            self.primed = false;
        }
        report
    }

    /// Starts playback once the ring holds the priming level; returns the backlog discarded.
    fn try_prime(&mut self) -> Option<usize> {
        let priming = self.settings.priming_fill_frames;
        let target = self.settings.target_fill_frames;
        let queued = self.consumer.slots();
        if queued < priming {
            return None;
        }
        let backlog = queued - priming;
        self.discard(backlog);
        let consumer = &mut self.consumer;
        if !self.resampler.preload(|| consumer.pop().ok()) {
            return None;
        }
        self.fill_filter.reset(target as f64);
        self.controller.reset();
        self.primed = true;
        Some(backlog)
    }

    /// Drops the excess when the ring grew far beyond its target (for example after a stall).
    fn resync_if_overfull(&mut self) -> usize {
        let queued = self.consumer.slots();
        if queued <= self.max_fill_frames {
            return 0;
        }
        let excess = queued - self.settings.priming_fill_frames;
        self.discard(excess);
        excess
    }

    /// Resamples into `out`; returns the number of frames silenced by an underrun.
    fn render(&mut self, out: &mut [F], ratio: f64) -> usize {
        let consumer = &mut self.consumer;
        let mut starved_from = None;
        for (index, slot) in out.iter_mut().enumerate() {
            match self.resampler.next_sample(ratio, || consumer.pop().ok()) {
                Some(sample) => *slot = sample,
                None => {
                    starved_from = Some(index);
                    break;
                }
            }
        }
        let Some(first_missing) = starved_from else {
            return 0;
        };
        let silenced = out.get_mut(first_missing..).unwrap_or_default();
        silenced.fill(F::SILENCE);
        silenced.len()
    }

    fn discard(&mut self, frames: usize) {
        if frames == 0 {
            return;
        }
        if let Ok(chunk) = self.consumer.read_chunk(frames) {
            chunk.commit_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drift::policy::{
        CABLE_FILL_MARGIN_MS, RING_CAPACITY_FRAMES, priming_fill_frames, target_fill_frames,
    };
    use rtrb::{Producer, RingBuffer};

    const SAMPLE_RATE: u32 = 48_000;
    const CAPTURE_PERIOD: usize = 480;
    const CABLE_REQUEST: usize = 96;
    const WARM_UP_S: f64 = 30.0;
    /// Arrival jitter of the capture bursts, in seconds.
    const BURST_JITTER_S: f64 = 0.002;

    struct Rig {
        producer: Producer<f32>,
        compensator: DriftCompensator,
    }

    /// Cable path fill levels: (target, priming).
    fn cable_levels() -> (usize, usize) {
        let target = target_fill_frames(CAPTURE_PERIOD, SAMPLE_RATE, CABLE_FILL_MARGIN_MS);
        (
            target,
            priming_fill_frames(target, CAPTURE_PERIOD, CABLE_REQUEST),
        )
    }

    fn rig(target: usize, priming: usize) -> Rig {
        let (producer, consumer) = RingBuffer::new(RING_CAPACITY_FRAMES);
        let compensator =
            DriftCompensator::new(consumer, DriftSettings::new(SAMPLE_RATE, target, priming));
        Rig {
            producer,
            compensator,
        }
    }

    fn cable_rig() -> Rig {
        let (target, priming) = cable_levels();
        rig(target, priming)
    }

    fn push_constant(producer: &mut Producer<f32>, frames: usize) -> usize {
        let block = vec![0.25f32; frames];
        let (_, dropped) = producer.push_partial_slice(&block);
        dropped.len()
    }

    #[test]
    fn plays_silence_until_the_ring_reaches_the_priming_level() {
        let (_, priming) = cable_levels();
        let mut rig = cable_rig();
        push_constant(&mut rig.producer, priming - 1);
        let mut out = [1.0f32; CABLE_REQUEST];
        let report = rig.compensator.pull(&mut out);
        assert!(!report.audible);
        assert!(out.iter().all(|sample| *sample == 0.0));
        assert!(!rig.compensator.is_primed());
    }

    #[test]
    fn priming_discards_the_start_up_backlog_above_the_priming_level() {
        let (_, priming) = cable_levels();
        let mut rig = cable_rig();
        push_constant(&mut rig.producer, priming + 1_000);
        let mut out = [0.0f32; CABLE_REQUEST];
        let report = rig.compensator.pull(&mut out);
        assert!(report.audible);
        assert!(report.just_primed);
        assert_eq!(report.startup_discarded_frames, 1_000);
        assert_eq!(report.underrun_frames, 0);
        // The constant input comes out unchanged.
        assert!(out.iter().all(|sample| (*sample - 0.25).abs() < 1e-6));
        // Priming loads four history samples, then the block consumes about one per output.
        let queued = rig.compensator.queued_frames();
        assert!(queued <= priming - CABLE_REQUEST);
        assert!(queued + 8 > priming - CABLE_REQUEST);
    }

    #[test]
    fn an_underrun_is_reported_and_playback_restarts_through_priming() {
        let (_, priming) = cable_levels();
        let mut rig = cable_rig();
        push_constant(&mut rig.producer, priming);
        let mut out = [0.0f32; 1_024];
        let report = rig.compensator.pull(&mut out);
        assert!(report.audible);
        assert!(report.underrun_frames > 0);
        assert!(!rig.compensator.is_primed());
        assert!(out[1_023] == 0.0);

        let again = rig.compensator.pull(&mut out);
        assert!(!again.audible);
    }

    #[test]
    fn an_overfull_ring_is_resynchronised_to_the_priming_level() {
        let (_, priming) = cable_levels();
        let mut rig = cable_rig();
        push_constant(&mut rig.producer, priming);
        let mut out = [0.0f32; CABLE_REQUEST];
        rig.compensator.pull(&mut out);
        push_constant(&mut rig.producer, 4 * priming);
        let report = rig.compensator.pull(&mut out);
        assert!(report.resync_discarded_frames > 0);
        assert!(rig.compensator.queued_frames() <= priming + 8);
    }

    #[test]
    fn flush_empties_the_ring_and_requires_priming_again() {
        let (_, priming) = cable_levels();
        let mut rig = cable_rig();
        push_constant(&mut rig.producer, priming + 10);
        let mut out = [0.0f32; CABLE_REQUEST];
        rig.compensator.pull(&mut out);
        rig.compensator.flush();
        assert_eq!(rig.compensator.queued_frames(), 0);
        assert!(!rig.compensator.is_primed());
    }

    #[test]
    fn changing_the_fill_levels_restarts_priming() {
        let mut rig = rig(576, 576);
        push_constant(&mut rig.producer, 576);
        let mut out = [0.0f32; CABLE_REQUEST];
        rig.compensator.pull(&mut out);
        assert!(rig.compensator.is_primed());
        rig.compensator.set_fill_levels(960, 1_000);
        assert!(!rig.compensator.is_primed());
        assert_eq!(rig.compensator.target_fill_frames(), 960);
    }

    #[test]
    fn the_producer_lead_is_left_out_of_the_steered_fill() {
        let run = |lead: f64| {
            let mut rig = rig(576, 576);
            push_constant(&mut rig.producer, 576);
            let mut out = [0.0f32; CABLE_REQUEST];
            rig.compensator.pull(&mut out);
            // A burst lands just before the next request.
            push_constant(&mut rig.producer, 480);
            rig.compensator.pull_with_producer_lead(&mut out, lead)
        };
        let raw = run(0.0);
        let corrected = run(480.0);
        assert!(corrected.smoothed_fill_frames < raw.smoothed_fill_frames);
        assert!(corrected.ratio < raw.ratio);
        // A lead larger than the queue or not a number cannot push the fill out of range.
        assert!(run(1.0e9).smoothed_fill_frames >= 0.0);
        assert_eq!(run(f64::NAN), raw);
    }

    #[test]
    fn the_priming_level_is_never_below_the_target() {
        let settings = DriftSettings::new(SAMPLE_RATE, 700, 100);
        assert_eq!(settings.priming_fill_frames, 700);
    }

    /// Deterministic jitter source (xorshift) so the simulation is reproducible.
    struct Jitter(u64);

    impl Jitter {
        fn next_fraction(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    struct SimulationResult {
        /// Underrun events since the very start, including the start-up transient.
        underrun_events: usize,
        /// Smallest and largest fill seen at a request after warm-up.
        min_fill: usize,
        max_fill: usize,
        /// Dropped or discarded frames after warm-up.
        overrun_frames: usize,
        /// Mean ratio over the last minute of the simulation.
        mean_final_ratio: f64,
        /// Largest distance between the ratio and the true clock ratio after warm-up.
        max_ratio_error: f64,
    }

    /// Capture produces `CAPTURE_PERIOD`-frame bursts on a clock offset by `offset_ppm` and with
    /// up to 2 ms of arrival jitter; the cable pulls `CABLE_REQUEST` frames at exactly 48 kHz,
    /// starting `pull_phase_s` after the first burst slot.
    fn simulate(offset_ppm: f64, seconds: f64, pull_phase_s: f64) -> SimulationResult {
        let mut rig = cable_rig();
        let producer_rate = f64::from(SAMPLE_RATE) * (1.0 + offset_ppm * 1e-6);
        let burst_interval = CAPTURE_PERIOD as f64 / producer_rate;
        let pull_interval = CABLE_REQUEST as f64 / f64::from(SAMPLE_RATE);
        let burst = vec![0.1f32; CAPTURE_PERIOD];
        let mut out = [0.0f32; CABLE_REQUEST];
        let mut jitter = Jitter(0x9E37_79B9_7F4A_7C15);

        let mut result = SimulationResult {
            underrun_events: 0,
            min_fill: usize::MAX,
            max_fill: 0,
            overrun_frames: 0,
            mean_final_ratio: 1.0,
            max_ratio_error: 0.0,
        };
        let true_ratio = 1.0 + offset_ppm * 1e-6;
        let (mut final_ratio_sum, mut final_ratio_count) = (0.0, 0u32);
        let (mut next_burst_index, mut next_pull_index) = (0u64, 0u64);
        let mut primed_once = false;
        loop {
            let burst_time =
                next_burst_index as f64 * burst_interval + BURST_JITTER_S * jitter.next_fraction();
            let pull_time = pull_phase_s + next_pull_index as f64 * pull_interval;
            let now = burst_time.min(pull_time);
            if now > seconds {
                break;
            }
            if burst_time <= pull_time {
                let (_, dropped) = rig.producer.push_partial_slice(&burst);
                if now > WARM_UP_S {
                    result.overrun_frames += dropped.len();
                }
                next_burst_index += 1;
                continue;
            }
            let queued = rig.compensator.queued_frames();
            let report = rig.compensator.pull(&mut out);
            primed_once |= report.audible;
            if report.underrun_frames > 0 {
                result.underrun_events += 1;
            }
            if now > WARM_UP_S {
                result.min_fill = result.min_fill.min(queued);
                result.max_fill = result.max_fill.max(queued);
                result.overrun_frames += report.resync_discarded_frames;
                result.max_ratio_error = result
                    .max_ratio_error
                    .max((report.ratio - true_ratio).abs());
            }
            if now > seconds - 60.0 {
                final_ratio_sum += report.ratio;
                final_ratio_count += 1;
            }
            next_pull_index += 1;
        }
        assert!(primed_once);
        result.mean_final_ratio = final_ratio_sum / f64::from(final_ratio_count.max(1));
        result
    }

    fn assert_stable(offset_ppm: f64, pull_phase_s: f64) {
        let (target, priming) = cable_levels();
        let result = simulate(offset_ppm, 300.0, pull_phase_s);
        let context = format!("{offset_ppm} ppm, pull phase {pull_phase_s}");
        assert_eq!(
            result.underrun_events, 0,
            "underruns (start-up included) at {context}"
        );
        assert_eq!(result.overrun_frames, 0, "overruns at {context}");
        assert!(
            result.min_fill > CABLE_REQUEST + 100,
            "fill dipped to {} at {context}",
            result.min_fill
        );
        assert!(
            result.max_fill < priming + CAPTURE_PERIOD,
            "fill rose to {} at {context} (target {target})",
            result.max_fill
        );
        // The controller must have learned the clock offset; the instantaneous ratio only
        // wobbles slowly around it (a fraction of a cent of pitch).
        assert!(
            (result.mean_final_ratio - (1.0 + offset_ppm * 1e-6)).abs() < 5e-5,
            "mean ratio {} at {context}",
            result.mean_final_ratio
        );
        assert!(
            result.max_ratio_error < 1.5e-3,
            "ratio wandered by {} at {context}",
            result.max_ratio_error
        );
    }

    /// Start offsets of the pull clock relative to the burst clock, covering every point of the
    /// 2 ms request cycle at which priming can happen.
    const PULL_PHASES_S: [f64; 5] = [0.0, 0.0004, 0.0009, 0.0014, 0.0019];

    #[test]
    fn simulation_capture_clock_500_ppm_fast_stays_bounded() {
        for phase in PULL_PHASES_S {
            assert_stable(500.0, phase);
        }
    }

    #[test]
    fn simulation_capture_clock_500_ppm_slow_stays_bounded() {
        for phase in PULL_PHASES_S {
            assert_stable(-500.0, phase);
        }
    }

    #[test]
    fn simulation_matched_clocks_stay_bounded() {
        for phase in PULL_PHASES_S {
            assert_stable(0.0, phase);
        }
    }

    #[test]
    fn a_stereo_ring_keeps_the_channels_aligned_through_fractional_resampling() {
        let (mut producer, consumer) = RingBuffer::<[f32; 2]>::new(2_048);
        for n in 0..1_024 {
            let left = ((n as f32) * 0.07).sin();
            assert!(producer.push([left, -0.5 * left]).is_ok());
        }
        let mut compensator =
            DriftCompensator::<[f32; 2]>::new(consumer, DriftSettings::new(48_000, 256, 512));
        let mut out = [[0.0f32; 2]; 73];
        let mut fractional = false;
        let mut audible_frames = 0;
        for _ in 0..5 {
            let report = compensator.pull(&mut out);
            assert!(report.audible);
            fractional |= (report.ratio - 1.0).abs() > 1e-9;
            for [left, right] in out {
                assert!((right + 0.5 * left).abs() < 1e-5);
                audible_frames += usize::from(left.abs() > 0.1);
            }
        }
        assert!(fractional && audible_frames > 0);
    }

    #[test]
    fn a_stereo_ring_gives_exactly_the_mono_result_on_each_channel() {
        let input: Vec<f32> = (0..2_000)
            .map(|n| ((n * 37) % 101) as f32 / 101.0 - 0.5)
            .collect();
        let (mut mono_producer, mono_consumer) = RingBuffer::<f32>::new(4_096);
        let (mut stereo_producer, stereo_consumer) = RingBuffer::<[f32; 2]>::new(4_096);
        for &sample in &input {
            assert!(mono_producer.push(sample).is_ok());
            assert!(stereo_producer.push([sample, sample]).is_ok());
        }
        let settings = DriftSettings::new(48_000, 300, 400);
        let mut mono = DriftCompensator::new(mono_consumer, settings);
        let mut stereo = DriftCompensator::<[f32; 2]>::new(stereo_consumer, settings);
        let mut mono_out = [0.0f32; 128];
        let mut stereo_out = [[0.0f32; 2]; 128];
        for _ in 0..6 {
            mono.pull(&mut mono_out);
            stereo.pull(&mut stereo_out);
            for (sample, frame) in mono_out.iter().zip(stereo_out) {
                assert_eq!(sample.to_bits(), frame[0].to_bits());
                assert_eq!(sample.to_bits(), frame[1].to_bits());
            }
        }
    }

    #[test]
    fn a_stereo_underrun_silences_whole_frames_and_reprimes() {
        let (mut producer, consumer) = RingBuffer::<[f32; 2]>::new(128);
        let mut compensator =
            DriftCompensator::<[f32; 2]>::new(consumer, DriftSettings::new(48_000, 8, 16));
        let mut out = [[1.0f32; 2]; 32];
        assert!(!compensator.pull(&mut out).audible);
        assert!(out.iter().all(|frame| *frame == [0.0, 0.0]));
        for _ in 0..16 {
            assert!(producer.push([0.25, -0.75]).is_ok());
        }
        let report = compensator.pull(&mut out);
        assert!(report.just_primed && report.underrun_frames > 0);
        assert!(!compensator.is_primed());
        assert!(out.iter().all(|f| *f == [0.0, 0.0] || *f == [0.25, -0.75]));
    }
}
