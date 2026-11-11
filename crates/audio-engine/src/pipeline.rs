//! The capture-side processing of one packet: mono extraction, mute detection, metering, the
//! user's [`Processor`] and the hand-over to the output rings.
//!
//! Hardware independent and allocation-free after construction, so it is unit-tested directly.

use std::sync::Arc;

use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use rtrb::Producer;

use crate::format::ENGINE_SAMPLE_RATE;
use crate::shared::SharedState;
use crate::silence::DigitalSilenceDetector;

/// Channel of the capture stream that carries the signal (the K688 is physically mono and
/// Windows presents it as two identical channels).
const SIGNAL_CHANNEL: usize = 0;
/// Largest block handed to the processor, as a multiple of the capture period (headroom for
/// packets larger than one period).
const BLOCK_HEADROOM_FACTOR: usize = 2;

/// Largest block the processor is prepared for, given the capture period.
pub fn max_block_frames(capture_period_frames: u32) -> usize {
    (capture_period_frames as usize).max(1) * BLOCK_HEADROOM_FACTOR
}

/// The processing spec for a capture period: mono, 48 kHz, with block headroom.
pub fn processor_spec(capture_period_frames: u32) -> ProcessSpec {
    ProcessSpec {
        sample_rate: ENGINE_SAMPLE_RATE as f32,
        max_block_frames: max_block_frames(capture_period_frames),
        channels: 1,
    }
}

/// Prepares the processor for a (new) session; allocation is allowed here, off the audio loop.
pub fn prepare_processor(processor: &mut dyn Processor, capture_period_frames: u32) -> ProcessSpec {
    let spec = processor_spec(capture_period_frames);
    processor.prepare(&spec);
    spec
}

pub struct CapturePipeline {
    processor: Box<dyn Processor>,
    buffer: AudioBuffer,
    max_block_frames: usize,
    silence: DigitalSilenceDetector,
    shared: Arc<SharedState>,
    cable: Producer<f32>,
    monitor: Option<Producer<f32>>,
}

impl CapturePipeline {
    /// Prepares the processor for the capture period and preallocates every buffer.
    pub fn new(
        mut processor: Box<dyn Processor>,
        capture_period_frames: u32,
        shared: Arc<SharedState>,
        cable: Producer<f32>,
        monitor: Option<Producer<f32>>,
    ) -> Self {
        let spec = prepare_processor(processor.as_mut(), capture_period_frames);
        let max_block_frames = spec.max_block_frames;
        shared.set_processor_latency_frames(clamp_to_u32(processor.latency_frames()));
        Self {
            buffer: AudioBuffer::for_spec(&spec),
            processor,
            max_block_frames,
            silence: DigitalSilenceDetector::new(ENGINE_SAMPLE_RATE),
            shared,
            cable,
            monitor,
        }
    }

    /// Gives the processor back (it keeps the user's effect chain across sessions).
    pub fn into_processor(self) -> Box<dyn Processor> {
        self.processor
    }

    #[cfg(test)]
    pub fn max_block_frames(&self) -> usize {
        self.max_block_frames
    }

    /// Processes one captured packet of `frames` interleaved frames.
    ///
    /// `flagged_silent` is WASAPI's silent flag: the packet's contents are then ignored.
    pub fn process_packet(
        &mut self,
        interleaved: &[f32],
        channels: usize,
        frames: usize,
        flagged_silent: bool,
    ) {
        let channels = channels.max(1);
        let mut offset = 0;
        while offset < frames {
            let block_frames = (frames - offset).min(self.max_block_frames);
            self.buffer.set_frames(block_frames);
            let source = interleaved.get(offset * channels..(offset + block_frames) * channels);
            fill_signal_channel(self.buffer.channel_mut(0), source, channels, flagged_silent);
            self.process_block();
            offset += block_frames;
        }
        self.shared
            .set_processor_latency_frames(clamp_to_u32(self.processor.latency_frames()));
    }

    fn process_block(&mut self) {
        let muted = self.silence.update(self.buffer.channel(0));
        self.shared.set_hardware_muted(muted);
        self.shared.input_meter.record(self.buffer.channel(0));

        self.processor.process(&mut self.buffer);

        let output = self.buffer.channel(0);
        self.shared.output_meter.record(output);

        let (_, dropped) = self.cable.push_partial_slice(output);
        if !dropped.is_empty() {
            self.shared.cable.record_overrun(dropped.len() as u64);
        }
        if self.shared.monitor_feed()
            && let Some(monitor) = self.monitor.as_mut()
        {
            let (_, dropped) = monitor.push_partial_slice(output);
            if !dropped.is_empty() {
                self.shared.monitor.record_overrun(dropped.len() as u64);
            }
        }
    }
}

fn clamp_to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Copies the signal channel of `source` into `destination`, or zeros when the packet is flagged
/// silent or the samples are unavailable.
fn fill_signal_channel(
    destination: &mut [f32],
    source: Option<&[f32]>,
    channels: usize,
    flagged_silent: bool,
) {
    let Some(source) = source.filter(|_| !flagged_silent) else {
        destination.fill(0.0);
        return;
    };
    let signal = source.iter().skip(SIGNAL_CHANNEL).step_by(channels);
    for (slot, &sample) in destination.iter_mut().zip(signal) {
        *slot = sample;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    struct Gain {
        factor: f32,
        latency: usize,
    }

    impl Gain {
        fn new(factor: f32) -> Self {
            Self { factor, latency: 0 }
        }
    }

    impl Processor for Gain {
        fn prepare(&mut self, _spec: &ProcessSpec) {}

        fn process(&mut self, buffer: &mut AudioBuffer) {
            for sample in buffer.channel_mut(0) {
                *sample *= self.factor;
            }
        }

        fn reset(&mut self) {}

        fn latency_frames(&self) -> usize {
            self.latency
        }
    }

    struct Rig {
        pipeline: CapturePipeline,
        cable: rtrb::Consumer<f32>,
        monitor: rtrb::Consumer<f32>,
        shared: Arc<SharedState>,
    }

    fn rig(capacity: usize, factor: f32) -> Rig {
        let shared = Arc::new(SharedState::new(false, 0.0));
        let (cable_producer, cable) = RingBuffer::new(capacity);
        let (monitor_producer, monitor) = RingBuffer::new(capacity);
        let pipeline = CapturePipeline::new(
            Box::new(Gain::new(factor)),
            480,
            Arc::clone(&shared),
            cable_producer,
            Some(monitor_producer),
        );
        Rig {
            pipeline,
            cable,
            monitor,
            shared,
        }
    }

    fn drain(consumer: &mut rtrb::Consumer<f32>) -> Vec<f32> {
        let mut samples = Vec::new();
        while let Ok(sample) = consumer.pop() {
            samples.push(sample);
        }
        samples
    }

    #[test]
    fn only_the_first_channel_is_used() {
        let mut rig = rig(64, 1.0);
        let interleaved = [0.1, 0.9, 0.2, 0.9, 0.3, 0.9];
        rig.pipeline.process_packet(&interleaved, 2, 3, false);
        assert_eq!(drain(&mut rig.cable), vec![0.1, 0.2, 0.3]);
    }

    #[test]
    fn mono_streams_pass_straight_through() {
        let mut rig = rig(64, 1.0);
        rig.pipeline.process_packet(&[0.5, -0.5], 1, 2, false);
        assert_eq!(drain(&mut rig.cable), vec![0.5, -0.5]);
    }

    #[test]
    fn the_processor_runs_on_the_mono_block() {
        let mut rig = rig(64, 0.5);
        rig.pipeline
            .process_packet(&[0.8, 0.0, 0.4, 0.0], 2, 2, false);
        assert_eq!(drain(&mut rig.cable), vec![0.4, 0.2]);
    }

    #[test]
    fn large_packets_are_split_into_blocks_the_processor_was_prepared_for() {
        let mut rig = rig(4_096, 1.0);
        let max = rig.pipeline.max_block_frames();
        assert_eq!(max, 960);
        let frames = max * 2 + 100;
        let interleaved = vec![0.25f32; frames];
        rig.pipeline.process_packet(&interleaved, 1, frames, false);
        assert_eq!(drain(&mut rig.cable).len(), frames);
    }

    #[test]
    fn the_silent_flag_overrides_the_samples() {
        let mut rig = rig(64, 1.0);
        rig.pipeline
            .process_packet(&[0.7, 0.7, 0.7, 0.7], 2, 2, true);
        assert_eq!(drain(&mut rig.cable), vec![0.0, 0.0]);
    }

    #[test]
    fn missing_samples_become_silence() {
        let mut rig = rig(64, 1.0);
        rig.pipeline.process_packet(&[0.7], 1, 4, false);
        assert_eq!(drain(&mut rig.cable), vec![0.0; 4]);
    }

    #[test]
    fn hardware_mute_is_detected_after_100_ms_of_zeros() {
        let mut rig = rig(32_768, 1.0);
        let zeros = vec![0.0f32; 960];
        for _ in 0..4 {
            rig.pipeline.process_packet(&zeros, 2, 480, false);
        }
        assert!(!rig.shared.hardware_muted());
        for _ in 0..6 {
            rig.pipeline.process_packet(&zeros, 2, 480, false);
        }
        assert!(rig.shared.hardware_muted());
        rig.pipeline.process_packet(&[1e-7; 960], 2, 480, false);
        assert!(!rig.shared.hardware_muted());
    }

    #[test]
    fn the_monitor_ring_is_fed_only_while_feeding_is_on() {
        let mut rig = rig(64, 1.0);
        rig.pipeline.process_packet(&[0.1, 0.2], 1, 2, false);
        assert!(drain(&mut rig.monitor).is_empty());
        rig.shared.set_monitor_feed(true);
        rig.pipeline.process_packet(&[0.3, 0.4], 1, 2, false);
        assert_eq!(drain(&mut rig.monitor), vec![0.3, 0.4]);
        assert_eq!(drain(&mut rig.cable).len(), 4);
    }

    #[test]
    fn a_full_ring_drops_frames_and_counts_them() {
        let mut rig = rig(4, 1.0);
        rig.pipeline.process_packet(&[0.1; 6], 1, 6, false);
        assert_eq!(rig.shared.cable.snapshot().overrun_frames, 2);
        assert_eq!(drain(&mut rig.cable).len(), 4);
    }

    #[test]
    fn meters_see_input_and_output() {
        let mut rig = rig(64, 0.5);
        rig.pipeline.process_packet(&[1.0, -1.0], 1, 2, false);
        assert_eq!(rig.shared.input_meter.take().peak, 1.0);
        assert_eq!(rig.shared.output_meter.take().peak, 0.5);
    }

    #[test]
    fn the_processor_is_prepared_for_mono_at_48_khz_with_headroom() {
        let shared = Arc::new(SharedState::new(false, 0.0));
        let (producer, _consumer) = RingBuffer::new(16);
        let mut processor = Gain::new(1.0);
        processor.latency = 128;
        let pipeline = CapturePipeline::new(
            Box::new(processor),
            480,
            Arc::clone(&shared),
            producer,
            None,
        );
        assert_eq!(pipeline.max_block_frames(), 960);
        assert_eq!(shared.processor_latency_frames(), 128);
    }
}
