//! Reads the reference ring on the audio thread in step with the microphone clock.
//!
//! The loopback stream and the microphone run on independent clocks, and the reference arrives
//! in 10 ms bursts. The aligner keeps the ring around [`TARGET_FILL`] frames with the same design
//! as the engine's output drift compensator (`fs-audio-engine/src/drift`): a PI loop on the
//! low-pass-filtered fill steers a fractional read ratio (clamped to ±0.5 %), and a 4-point
//! Hermite interpolator resamples by that ratio. A steady ratio keeps the echo path delay
//! constant, which is what the adaptive filter needs; dropping or repeating whole samples would
//! shift it by one sample every few hundred milliseconds instead.
//!
//! * **Priming:** nothing is read until [`PRIME_FILL`] frames are queued; meanwhile the output is
//!   silence, which the canceller treats as "no far-end audio" (pass-through).
//! * **Underrun:** if the ring empties mid-block, the rest of the block is silence and the missing
//!   frames become a debt that is discarded as soon as they arrive, so a late packet never shifts
//!   the echo path delay. Only a debt above [`MAX_DEBT`] (the stream stopped) primes again.
//! * **Overrun:** above [`RESYNC_FILL`] (the canceller was bypassed, or a burst piled up) the
//!   excess is discarded down to the target instead of adding permanent delay.
//!
//! Plant and gains: the fill changes at `fill' = −fs·(r − 1)` frames per second, so a critically
//! damped loop (`ωn = 0.5 rad/s`, `ζ = 1`) uses `kp = 2ζωn/fs` and `ki = ωn²/fs`.

use std::sync::Arc;

use rtrb::Consumer;

use crate::reference::{REFERENCE_SAMPLE_RATE, ReferenceStatus};

/// Ring fill, sampled just before each 10 ms read, that the controller aims for (15 ms).
///
/// The loopback delivers 10 ms packets (480 frames) and the canceller reads 480-frame frames, so
/// in steady state one packet lands between two reads and the fill seen by a read must cover the
/// whole frame: 480 frames is the hard floor. On top of it, 240 frames (5 ms) absorb the
/// scheduling jitter between the loopback thread and the capture thread, which wake on
/// independent device events. An underrun is not fatal either: the rest of the frame is silence
/// and the debt keeps the echo path delay unchanged.
///
/// This is also the delay the ring adds to the reference (about the fill minus half a packet),
/// which must stay below the playback latency for the echo to arrive after its reference. The
/// previous 20 ms target could be later than the echo of low-latency speakers; 15 ms is the
/// smallest value that keeps a jitter margin. Measure with [`crate::EchoCancelParams::alignment`].
pub const TARGET_FILL: usize = 720;
/// Fill required before reading starts: the target plus half a burst.
pub const PRIME_FILL: usize = TARGET_FILL + 240;
/// Above this fill the excess is discarded.
pub const RESYNC_FILL: usize = 4 * TARGET_FILL;
/// Missing frames tolerated before the stream counts as stopped (100 ms).
pub const MAX_DEBT: usize = 4_800;

const MAX_RATIO_DEVIATION: f64 = 0.005;
const FILL_TIME_CONSTANT_S: f64 = 0.25;
const NATURAL_FREQUENCY: f64 = 0.5;
const DAMPING: f64 = 1.0;

pub(crate) struct ReferenceAligner {
    consumer: Consumer<f32>,
    status: Arc<ReferenceStatus>,
    /// `y[-1], y[0], y[1], y[2]` around the read position.
    history: [f32; 4],
    /// Read position between `history[1]` and `history[2]`, in `0..1`.
    fraction: f64,
    ratio: f64,
    filtered_fill: f64,
    integral: f64,
    /// Frames owed to the timeline after an underrun, discarded when they arrive.
    debt: usize,
    primed: bool,
    kp: f64,
    ki: f64,
    integral_limit: f64,
}

impl ReferenceAligner {
    pub(crate) fn new(consumer: Consumer<f32>, status: Arc<ReferenceStatus>) -> Self {
        let sample_rate = f64::from(REFERENCE_SAMPLE_RATE);
        let ki = NATURAL_FREQUENCY * NATURAL_FREQUENCY / sample_rate;
        Self {
            consumer,
            status,
            history: [0.0; 4],
            fraction: 0.0,
            ratio: 1.0,
            filtered_fill: 0.0,
            integral: 0.0,
            debt: 0,
            primed: false,
            kp: 2.0 * DAMPING * NATURAL_FREQUENCY / sample_rate,
            ki,
            integral_limit: MAX_RATIO_DEVIATION / ki,
        }
    }

    /// Fills `out` with the reference aligned to the next block. Returns `false` when the
    /// reference was not running for the whole block (priming or underrun).
    pub(crate) fn read(&mut self, out: &mut [f32]) -> bool {
        if self.debt > 0 && !self.repay_debt(out.len()) {
            out.fill(0.0);
            return false;
        }
        let available = self.consumer.slots();
        if !self.primed {
            if available < PRIME_FILL {
                out.fill(0.0);
                return false;
            }
            self.start(available);
        } else if available > RESYNC_FILL {
            self.discard(available - TARGET_FILL);
            self.filtered_fill = TARGET_FILL as f64;
            self.integral = 0.0;
        }
        self.steer(self.consumer.slots(), out.len());

        for (index, sample) in out.iter_mut().enumerate() {
            *sample = hermite(&self.history, self.fraction as f32);
            self.fraction += self.ratio;
            while self.fraction >= 1.0 {
                self.fraction -= 1.0;
                match self.consumer.pop() {
                    Ok(next) => self.shift_in(next),
                    Err(_) => {
                        let missing = out.len() - index - 1;
                        out[index + 1..].fill(0.0);
                        // The frame being fetched, plus the ones the rest of the block needed.
                        self.debt = 1 + (missing as f64 * self.ratio).round() as usize;
                        self.fraction = 0.0;
                        self.status.record_underrun();
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Current read ratio (source frames per output frame).
    #[cfg(test)]
    pub(crate) fn ratio(&self) -> f64 {
        self.ratio
    }

    /// Frames waiting in the ring.
    #[cfg(test)]
    pub(crate) fn fill(&self) -> usize {
        self.consumer.slots()
    }

    /// Drops what is queued and starts priming again (used by `reset`).
    pub(crate) fn restart(&mut self) {
        let queued = self.consumer.slots();
        self.discard(queued);
        self.primed = false;
        self.debt = 0;
    }

    /// Discards owed frames. Returns `true` once the debt is paid; while it is not, the block
    /// itself adds to it (the timeline keeps moving), and past [`MAX_DEBT`] the aligner primes
    /// again.
    fn repay_debt(&mut self, block: usize) -> bool {
        let paid = self.debt.min(self.consumer.slots());
        self.discard(paid);
        self.debt -= paid;
        if self.debt == 0 {
            return true;
        }
        self.debt += block;
        if self.debt > MAX_DEBT {
            self.debt = 0;
            self.primed = false;
        }
        false
    }

    fn start(&mut self, available: usize) {
        if available > PRIME_FILL {
            self.discard(available - PRIME_FILL);
        }
        self.history = [0.0; 4];
        self.fraction = 0.0;
        self.ratio = 1.0;
        self.filtered_fill = PRIME_FILL as f64;
        self.integral = 0.0;
        self.primed = true;
    }

    fn steer(&mut self, available: usize, frames: usize) {
        let dt = frames as f64 / f64::from(REFERENCE_SAMPLE_RATE);
        let smoothing = 1.0 - (-dt / FILL_TIME_CONSTANT_S).exp();
        self.filtered_fill += (available as f64 - self.filtered_fill) * smoothing;
        let error = self.filtered_fill - TARGET_FILL as f64;
        self.integral =
            (self.integral + error * dt).clamp(-self.integral_limit, self.integral_limit);
        let deviation = (self.kp * error + self.ki * self.integral)
            .clamp(-MAX_RATIO_DEVIATION, MAX_RATIO_DEVIATION);
        self.ratio = 1.0 + deviation;
        self.status
            .publish_alignment(self.filtered_fill, self.ratio);
    }

    fn discard(&mut self, frames: usize) {
        if let Ok(chunk) = self.consumer.read_chunk(frames) {
            chunk.commit_all();
        }
    }

    fn shift_in(&mut self, next: f32) {
        self.history = [self.history[1], self.history[2], self.history[3], next];
    }
}

/// 4-point, 3rd-order Hermite (Catmull-Rom) interpolation between `y[0]` and `y[1]`.
fn hermite(history: &[f32; 4], t: f32) -> f32 {
    let [ym1, y0, y1, y2] = *history;
    let c1 = 0.5 * (y1 - ym1);
    let c2 = ym1 - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
    let c3 = 0.5 * (y2 - ym1) + 1.5 * (y0 - y1);
    ((c3 * t + c2) * t + c1) * t + y0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reference::reference_channel;

    const BLOCK: usize = 480;

    fn aligner() -> (crate::reference::ReferenceProducer, ReferenceAligner) {
        let (producer, consumer, status) = reference_channel();
        (producer, ReferenceAligner::new(consumer, status))
    }

    #[test]
    fn it_waits_for_the_prime_fill() {
        let (mut producer, mut aligner) = aligner();
        let mut out = [1.0_f32; BLOCK];
        producer.push_silence(PRIME_FILL - 1);
        assert!(!aligner.read(&mut out));
        assert!(out.iter().all(|sample| *sample == 0.0));
        producer.push_silence(1);
        assert!(aligner.read(&mut out));
    }

    #[test]
    fn a_ramp_comes_out_delayed_but_intact_at_equal_clocks() {
        let (mut producer, mut aligner) = aligner();
        let mut next = 0.0_f32;
        let mut push_block = |producer: &mut crate::reference::ReferenceProducer| {
            let block: Vec<f32> = (0..BLOCK)
                .map(|_| {
                    next += 1.0;
                    next
                })
                .collect();
            producer.push_interleaved(&block, 1);
        };
        push_block(&mut producer);
        push_block(&mut producer);
        let mut out = [0.0_f32; BLOCK];
        for _ in 0..50 {
            push_block(&mut producer);
            assert!(aligner.read(&mut out));
        }
        // Consecutive output samples of a ramp differ by the read ratio.
        for pair in out.windows(2) {
            assert!((pair[1] - pair[0] - 1.0).abs() < 0.01, "{pair:?}");
        }
    }

    #[test]
    fn the_loop_follows_a_faster_reference_clock() {
        let (mut producer, mut aligner) = aligner();
        let mut out = [0.0_f32; BLOCK];
        // The reference runs 0.2 % fast: one extra frame every 500.
        let mut owed = 0.0_f64;
        for _ in 0..3_000 {
            owed += BLOCK as f64 * 1.002;
            let frames = owed.floor() as usize;
            owed -= frames as f64;
            producer.push_silence(frames);
            aligner.read(&mut out);
        }
        assert!(
            (aligner.ratio() - 1.002).abs() < 0.000_5,
            "{}",
            aligner.ratio()
        );
        assert!(aligner.fill() < RESYNC_FILL);
        // The alignment is published for the control side.
        let published = aligner.status.read_ratio().expect("published once reading");
        assert!((published - aligner.ratio()).abs() < 1e-12);
        let fill = aligner.status.reference_fill_frames().expect("published");
        assert!((fill - TARGET_FILL as f64).abs() < BLOCK as f64, "{fill}");
    }

    #[test]
    fn a_late_packet_is_skipped_so_the_delay_does_not_change() {
        let (mut producer, mut aligner) = aligner();
        let mut out = [0.0_f32; BLOCK];
        let mut next = 0.0_f32;
        let mut ramp = |frames: usize| -> Vec<f32> {
            (0..frames)
                .map(|_| {
                    next += 1.0;
                    next
                })
                .collect()
        };
        producer.push_interleaved(&ramp(PRIME_FILL), 1);
        assert!(aligner.read(&mut out));
        producer.push_interleaved(&ramp(BLOCK), 1);
        assert!(aligner.read(&mut out));
        assert!(!aligner.read(&mut out), "the ring ran dry mid-block");
        assert_eq!(out[BLOCK - 1], 0.0);
        // The packet that should have filled the gap arrives late, with the next one.
        producer.push_interleaved(&ramp(2 * BLOCK), 1);
        assert!(aligner.read(&mut out));
        // The late frames were discarded: the stream continues where the timeline is now (three
        // blocks in, give or take the controller's ratio; the first samples still interpolate the
        // history from before the gap).
        let timeline = (3 * BLOCK) as f32;
        assert!(
            (out[8] - timeline - 8.0).abs() < 20.0,
            "{} vs {timeline}",
            out[8]
        );
        assert!(aligner.status.underruns() == 1);
    }

    #[test]
    fn a_stopped_stream_primes_again() {
        let (mut producer, mut aligner) = aligner();
        let mut out = [0.0_f32; BLOCK];
        producer.push_silence(PRIME_FILL);
        aligner.read(&mut out);
        for _ in 0..20 {
            aligner.read(&mut out);
        }
        assert_eq!(aligner.debt, 0, "the debt was dropped");
        assert!(!aligner.primed);
    }

    #[test]
    fn a_large_backlog_is_discarded() {
        let (mut producer, mut aligner) = aligner();
        let mut out = [0.0_f32; BLOCK];
        producer.push_silence(PRIME_FILL);
        aligner.read(&mut out);
        producer.push_silence(RESYNC_FILL * 2);
        aligner.read(&mut out);
        assert!(aligner.fill() <= TARGET_FILL);
    }

    #[test]
    fn hermite_passes_through_the_samples() {
        let history = [1.0, 2.0, 4.0, 8.0];
        assert_eq!(hermite(&history, 0.0), 2.0);
        assert!((hermite(&history, 1.0) - 4.0).abs() < 1e-6);
    }
}
