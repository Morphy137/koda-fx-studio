//! Pure logic of the `cable-loop` measurement: click generation, threshold detection, pairing of
//! written clicks with detections on a common clock, and delay statistics.
//!
//! The generator and the detector run on real-time threads: no allocation, no locks, no panics.

use crate::units::{frames_to_hns, hns_to_frames_signed};

/// Samples per click: a short positive pulse on every channel.
pub const CLICK_LENGTH_FRAMES: usize = 8;
pub const CLICK_AMPLITUDE: f32 = 0.8;
/// A captured sample counts as the click when its magnitude exceeds this level.
pub const DETECTION_THRESHOLD: f32 = 0.25;
pub const CLICK_INTERVAL_MS: u32 = 1_000;
/// Silence before the first click, so both streams are running when it is written.
pub const FIRST_CLICK_DELAY_MS: u32 = 500;
/// After a detection, further samples are ignored for this long (the click itself, echoes).
pub const DETECTION_HOLDOFF_MS: u32 = 250;
/// A detection may precede its click's computed time by this much (timestamp jitter) and still
/// be paired with it.
pub const MATCH_SLACK_HNS: u64 = 1_000_000;
/// A detection later than this after the last click is not paired with it.
pub const MAX_PAIRING_DELAY_HNS: u64 = 10_000_000;

const MILLISECONDS_PER_SECOND: u64 = 1_000;

fn ms_to_frames(milliseconds: u32, sample_rate: u32) -> u64 {
    u64::from(milliseconds) * u64::from(sample_rate) / MILLISECONDS_PER_SECOND
}

/// Writes one click per interval into otherwise silent interleaved buffers.
#[derive(Debug, Clone)]
pub struct ClickGenerator {
    channels: usize,
    interval_frames: u64,
    frames_until_click: u64,
    clicks_left: u32,
    click_frames_left: usize,
}

impl ClickGenerator {
    /// Generates `click_count` clicks, the first after [`FIRST_CLICK_DELAY_MS`], then silence.
    pub fn new(channels: usize, sample_rate: u32, click_count: u32) -> Self {
        Self {
            channels: channels.max(1),
            interval_frames: ms_to_frames(CLICK_INTERVAL_MS, sample_rate).max(1),
            frames_until_click: ms_to_frames(FIRST_CLICK_DELAY_MS, sample_rate),
            clicks_left: click_count,
            click_frames_left: 0,
        }
    }

    /// Fills `output` with silence plus any click due in it and returns the frame offset at which
    /// the first click of this buffer starts. A buffer longer than the click interval is not
    /// supported: further clicks would be written but not reported.
    pub fn fill(&mut self, output: &mut [f32]) -> Option<usize> {
        output.fill(0.0);
        let mut first_start = None;
        for (frame_index, frame) in output.chunks_exact_mut(self.channels).enumerate() {
            if self.clicks_left > 0 {
                if self.frames_until_click == 0 {
                    self.click_frames_left = CLICK_LENGTH_FRAMES;
                    self.frames_until_click = self.interval_frames;
                    self.clicks_left -= 1;
                    first_start.get_or_insert(frame_index);
                }
                self.frames_until_click -= 1;
            }
            if self.click_frames_left > 0 {
                frame.fill(CLICK_AMPLITUDE);
                self.click_frames_left -= 1;
            }
        }
        first_start
    }
}

/// Finds the first sample above [`DETECTION_THRESHOLD`] and then holds off for a while.
#[derive(Debug, Clone)]
pub struct ClickDetector {
    channels: usize,
    holdoff_frames: u64,
    holdoff_left: u64,
}

impl ClickDetector {
    pub fn new(channels: usize, sample_rate: u32) -> Self {
        Self {
            channels: channels.max(1),
            holdoff_frames: ms_to_frames(DETECTION_HOLDOFF_MS, sample_rate),
            holdoff_left: 0,
        }
    }

    /// Calls `on_click` with the frame offset of every detection in `interleaved`.
    pub fn scan(&mut self, interleaved: &[f32], on_click: &mut impl FnMut(usize)) {
        for (frame_index, frame) in interleaved.chunks_exact(self.channels).enumerate() {
            if self.holdoff_left > 0 {
                self.holdoff_left -= 1;
            } else if frame
                .iter()
                .any(|sample| sample.abs() > DETECTION_THRESHOLD)
            {
                on_click(frame_index);
                self.holdoff_left = self.holdoff_frames;
            }
        }
    }

    /// Accounts for `frames` frames of silence that were not scanned sample by sample.
    pub fn skip_silence(&mut self, frames: usize) {
        self.holdoff_left = self.holdoff_left.saturating_sub(frames as u64);
    }
}

/// A click as handed to the render buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClickWrite {
    /// QPC time (100 ns) at which the buffer holding the click was handed to WASAPI.
    pub handoff_hns: u64,
    /// Frame offset of the click inside that buffer.
    pub offset_frames: u32,
    /// Audio already queued in the device buffer when the buffer was written.
    pub padding_frames: u32,
}

impl ClickWrite {
    /// Write position on the common clock: the hand-off time plus the offset inside the buffer.
    pub fn write_hns(&self, sample_rate: u32) -> u64 {
        self.handoff_hns + frames_to_hns(u64::from(self.offset_frames), sample_rate)
    }

    /// When the engine is scheduled to consume the click: the write position plus the audio that
    /// was already queued ahead of it.
    pub fn scheduled_play_hns(&self, sample_rate: u32) -> u64 {
        self.handoff_hns
            + frames_to_hns(
                u64::from(self.offset_frames) + u64::from(self.padding_frames),
                sample_rate,
            )
    }
}

/// Delay of one click, in frames, measured two ways.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClickDelay {
    /// Click number in write order (zero based).
    pub index: usize,
    pub padding_frames: u32,
    /// Detection time minus write position (includes our own render queue).
    pub from_write_frames: i64,
    /// Detection time minus scheduled play-out (render engine, cable and capture only).
    pub from_play_frames: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pairing {
    pub delays: Vec<ClickDelay>,
    /// Indices of written clicks with no detection.
    pub lost_clicks: Vec<usize>,
    /// Detections that match no written click (other audio on the cable, echoes).
    pub spurious_detections: usize,
}

/// Pairs each written click with the first detection that follows it (before the next click).
///
/// Both slices must be in time order and in the same QPC units.
pub fn pair_clicks(writes: &[ClickWrite], detections_hns: &[u64], sample_rate: u32) -> Pairing {
    let mut pairing = Pairing::default();
    let mut cursor = 0;

    for (index, write) in writes.iter().enumerate() {
        let write_hns = write.write_hns(sample_rate);
        let lower = write_hns.saturating_sub(MATCH_SLACK_HNS);
        let upper = writes
            .get(index + 1)
            .map_or(write_hns.saturating_add(MAX_PAIRING_DELAY_HNS), |next| {
                next.write_hns(sample_rate).saturating_sub(MATCH_SLACK_HNS)
            });

        while cursor < detections_hns.len() && detections_hns[cursor] < lower {
            pairing.spurious_detections += 1;
            cursor += 1;
        }
        let Some(&detection) = detections_hns.get(cursor).filter(|time| **time < upper) else {
            pairing.lost_clicks.push(index);
            continue;
        };
        cursor += 1;
        pairing.delays.push(ClickDelay {
            index,
            padding_frames: write.padding_frames,
            from_write_frames: signed_frames(detection, write_hns, sample_rate),
            from_play_frames: signed_frames(
                detection,
                write.scheduled_play_hns(sample_rate),
                sample_rate,
            ),
        });
        while cursor < detections_hns.len() && detections_hns[cursor] < upper {
            pairing.spurious_detections += 1;
            cursor += 1;
        }
    }
    pairing.spurious_detections += detections_hns.len() - cursor;
    pairing
}

fn signed_frames(later_hns: u64, earlier_hns: u64, sample_rate: u32) -> i64 {
    let difference = i128::from(later_hns) - i128::from(earlier_hns);
    let clamped = difference.clamp(i128::from(i64::MIN), i128::from(i64::MAX));
    hns_to_frames_signed(clamped as i64, sample_rate)
}

/// Minimum, average and maximum of a set of delays, in frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DelayStats {
    pub count: usize,
    pub min_frames: i64,
    pub average_frames: f64,
    pub max_frames: i64,
}

/// `None` for an empty set.
pub fn delay_stats(frames: &[i64]) -> Option<DelayStats> {
    let min_frames = *frames.iter().min()?;
    let max_frames = *frames.iter().max()?;
    let sum: i128 = frames.iter().map(|value| i128::from(*value)).sum();
    Some(DelayStats {
        count: frames.len(),
        min_frames,
        average_frames: sum as f64 / frames.len() as f64,
        max_frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    fn click_offsets(
        generator: &mut ClickGenerator,
        buffers: &[usize],
        channels: usize,
    ) -> Vec<(usize, usize)> {
        let mut found = Vec::new();
        for (buffer_index, frames) in buffers.iter().enumerate() {
            let mut buffer = vec![0.0; frames * channels];
            if let Some(offset) = generator.fill(&mut buffer) {
                found.push((buffer_index, offset));
            }
        }
        found
    }

    #[test]
    fn first_click_comes_after_the_initial_delay() {
        let mut generator = ClickGenerator::new(2, SAMPLE_RATE, 10);
        let mut buffer = vec![0.0; 24_000 * 2];
        assert_eq!(generator.fill(&mut buffer), None);
        assert!(buffer.iter().all(|sample| *sample == 0.0));
        let mut next = vec![0.0; 100 * 2];
        assert_eq!(generator.fill(&mut next), Some(0));
    }

    #[test]
    fn stops_after_the_requested_number_of_clicks() {
        let mut generator = ClickGenerator::new(1, SAMPLE_RATE, 2);
        let buffers = vec![480; 400];
        let found = click_offsets(&mut generator, &buffers, 1);
        assert_eq!(found.len(), 2);
        let mut tail = vec![1.0; 480];
        assert_eq!(generator.fill(&mut tail), None);
        assert!(tail.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn click_is_a_short_pulse_on_every_channel() {
        let mut generator = ClickGenerator::new(2, SAMPLE_RATE, 10);
        let mut skip = vec![0.0; 24_000 * 2];
        generator.fill(&mut skip);
        let mut buffer = vec![0.0; 20 * 2];
        generator.fill(&mut buffer);
        for (frame_index, frame) in buffer.chunks(2).enumerate() {
            let expected = if frame_index < CLICK_LENGTH_FRAMES {
                CLICK_AMPLITUDE
            } else {
                0.0
            };
            assert_eq!(frame, [expected, expected], "frame {frame_index}");
        }
    }

    #[test]
    fn clicks_repeat_every_interval_across_buffers() {
        let mut generator = ClickGenerator::new(1, SAMPLE_RATE, 10);
        let buffers = vec![480; 250];
        let found = click_offsets(&mut generator, &buffers, 1);
        let frames: Vec<usize> = found
            .iter()
            .map(|(buffer, offset)| buffer * 480 + offset)
            .collect();
        assert_eq!(frames, vec![24_000, 72_000]);
    }

    #[test]
    fn click_straddling_two_buffers_is_reported_once_and_completed() {
        let mut generator = ClickGenerator::new(1, SAMPLE_RATE, 10);
        let mut lead = vec![0.0; 23_998];
        generator.fill(&mut lead);
        let mut first = vec![0.0; 4];
        assert_eq!(generator.fill(&mut first), Some(2));
        assert_eq!(first, vec![0.0, 0.0, CLICK_AMPLITUDE, CLICK_AMPLITUDE]);
        let mut second = vec![0.0; 8];
        assert_eq!(generator.fill(&mut second), None);
        assert_eq!(&second[..6], &[CLICK_AMPLITUDE; 6]);
        assert_eq!(&second[6..], &[0.0; 2]);
    }

    #[test]
    fn detector_reports_the_first_sample_above_the_threshold() {
        let mut detector = ClickDetector::new(2, SAMPLE_RATE);
        let mut samples = vec![0.0; 10 * 2];
        for sample in &mut samples[7 * 2..] {
            *sample = 0.5;
        }
        let mut hits = Vec::new();
        detector.scan(&samples, &mut |offset| hits.push(offset));
        assert_eq!(hits, vec![7]);
    }

    #[test]
    fn detector_ignores_levels_at_or_below_the_threshold() {
        let mut detector = ClickDetector::new(1, SAMPLE_RATE);
        let samples = [DETECTION_THRESHOLD, -DETECTION_THRESHOLD, 0.1];
        let mut hits = Vec::new();
        detector.scan(&samples, &mut |offset| hits.push(offset));
        assert!(hits.is_empty());
    }

    #[test]
    fn detector_sees_negative_peaks_on_any_channel() {
        let mut detector = ClickDetector::new(2, SAMPLE_RATE);
        let mut hits = Vec::new();
        detector.scan(&[0.0, 0.0, 0.0, -0.9], &mut |offset| hits.push(offset));
        assert_eq!(hits, vec![1]);
    }

    #[test]
    fn detector_holds_off_after_a_detection() {
        let holdoff = ms_to_frames(DETECTION_HOLDOFF_MS, SAMPLE_RATE) as usize;
        let mut detector = ClickDetector::new(1, SAMPLE_RATE);
        let mut hits = Vec::new();
        detector.scan(&[0.9], &mut |offset| hits.push(offset));
        assert_eq!(hits, vec![0]);

        // The next `holdoff` frames are ignored even though they are loud.
        let mut hits = Vec::new();
        detector.scan(&vec![0.9; holdoff + 1], &mut |offset| hits.push(offset));
        assert_eq!(hits, vec![holdoff]);
    }

    #[test]
    fn skipping_silence_shortens_the_holdoff() {
        let mut detector = ClickDetector::new(1, SAMPLE_RATE);
        let mut hits = Vec::new();
        detector.scan(&[0.9], &mut |offset| hits.push(offset));
        detector.skip_silence(ms_to_frames(DETECTION_HOLDOFF_MS, SAMPLE_RATE) as usize);
        detector.scan(&[0.9], &mut |offset| hits.push(offset));
        assert_eq!(hits, vec![0, 0]);
    }

    #[test]
    fn generator_and_detector_agree_on_the_click_position() {
        let mut generator = ClickGenerator::new(2, SAMPLE_RATE, 10);
        let mut lead = vec![0.0; 24_003 * 2];
        generator.fill(&mut lead);
        let mut buffer = vec![0.0; 64 * 2];
        let written = generator.fill(&mut buffer);
        let mut detector = ClickDetector::new(2, SAMPLE_RATE);
        let mut hits = Vec::new();
        detector.scan(&buffer, &mut |offset| hits.push(offset));
        // The click started 3 frames before this buffer, so the first loud sample is frame 0.
        assert_eq!(written, None);
        assert_eq!(hits, vec![0]);
    }

    fn write(handoff_hns: u64, offset_frames: u32, padding_frames: u32) -> ClickWrite {
        ClickWrite {
            handoff_hns,
            offset_frames,
            padding_frames,
        }
    }

    #[test]
    fn write_and_play_positions_add_offset_and_padding() {
        let click = write(1_000_000, 480, 480);
        assert_eq!(click.write_hns(SAMPLE_RATE), 1_000_000 + 100_000);
        assert_eq!(click.scheduled_play_hns(SAMPLE_RATE), 1_000_000 + 200_000);
    }

    #[test]
    fn pairs_each_click_with_the_following_detection() {
        let writes = [write(0, 0, 480), write(10_000_000, 0, 480)];
        let detections = [350_000, 10_350_000];
        let pairing = pair_clicks(&writes, &detections, SAMPLE_RATE);
        assert_eq!(pairing.delays.len(), 2);
        assert!(pairing.lost_clicks.is_empty());
        assert_eq!(pairing.spurious_detections, 0);
        assert_eq!(pairing.delays[0].from_write_frames, 1_680);
        assert_eq!(pairing.delays[0].from_play_frames, 1_200);
        assert_eq!(pairing.delays[1].from_write_frames, 1_680);
        assert_eq!(pairing.delays[1].index, 1);
        assert_eq!(pairing.delays[0].padding_frames, 480);
    }

    #[test]
    fn a_missing_detection_marks_the_click_lost() {
        let writes = [
            write(0, 0, 0),
            write(10_000_000, 0, 0),
            write(20_000_000, 0, 0),
        ];
        let detections = [100_000, 20_100_000];
        let pairing = pair_clicks(&writes, &detections, SAMPLE_RATE);
        assert_eq!(pairing.lost_clicks, vec![1]);
        assert_eq!(pairing.delays.len(), 2);
        assert_eq!(pairing.delays[1].index, 2);
    }

    #[test]
    fn extra_detections_are_counted_as_spurious() {
        let writes = [write(10_000_000, 0, 0)];
        let detections = [
            1_000_000,  // long before the click
            10_100_000, // the real one
            10_500_000, // an echo before the next click
            90_000_000, // far after the last click
        ];
        let pairing = pair_clicks(&writes, &detections, SAMPLE_RATE);
        assert_eq!(pairing.delays.len(), 1);
        assert_eq!(pairing.delays[0].from_write_frames, 480);
        assert_eq!(pairing.spurious_detections, 3);
    }

    #[test]
    fn a_detection_slightly_before_the_write_time_still_pairs() {
        let writes = [write(10_000_000, 0, 0)];
        let detections = [10_000_000 - MATCH_SLACK_HNS / 2];
        let pairing = pair_clicks(&writes, &detections, SAMPLE_RATE);
        assert_eq!(pairing.delays.len(), 1);
        assert!(pairing.delays[0].from_write_frames < 0);
    }

    #[test]
    fn no_detections_loses_every_click() {
        let writes = [write(0, 0, 0), write(10_000_000, 0, 0)];
        let pairing = pair_clicks(&writes, &[], SAMPLE_RATE);
        assert_eq!(pairing.lost_clicks, vec![0, 1]);
        assert!(pairing.delays.is_empty());
    }

    #[test]
    fn no_writes_makes_every_detection_spurious() {
        let pairing = pair_clicks(&[], &[1, 2, 3], SAMPLE_RATE);
        assert_eq!(pairing.spurious_detections, 3);
    }

    #[test]
    fn stats_cover_min_average_max() {
        let stats = delay_stats(&[100, 300, 200]).unwrap();
        assert_eq!(stats.count, 3);
        assert_eq!(stats.min_frames, 100);
        assert_eq!(stats.max_frames, 300);
        assert!((stats.average_frames - 200.0).abs() < 1e-9);
        assert!(delay_stats(&[]).is_none());
    }

    #[test]
    fn stats_handle_negative_delays() {
        let stats = delay_stats(&[-10, 10]).unwrap();
        assert_eq!(stats.min_frames, -10);
        assert!(stats.average_frames.abs() < 1e-9);
    }
}
