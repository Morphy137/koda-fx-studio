//! The capture-side processing of one packet: mono extraction, mute detection, metering, the
//! user's [`Processor`], the post-chain mix with the external source and the hand-over of the
//! stereo result to the output rings.
//!
//! Hardware independent and allocation-free after construction, so it is unit-tested directly.

use std::sync::Arc;

use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use rtrb::Producer;

use crate::devices::MicProfile;
use crate::format::ENGINE_SAMPLE_RATE;
use crate::mute_gate::{GateOutcome, VoiceMuteGate};
use crate::post_chain::{PostChainSource, PostMixer};
use crate::shared::{SharedState, VOICE_ACTIVITY_PEAK};
use crate::silence::DigitalSilenceDetector;

/// Channel that carries the signal of a microphone known to be mono (the K688 is physically
/// mono and Windows presents it as two identical channels).
const MONO_SIGNAL_CHANNEL: usize = 0;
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
    /// Whether digital silence means "muted on the device"; only known models do that.
    detect_hardware_mute: bool,
    /// Silences the processed voice while the device is muted, and flushes the chain after.
    voice_gate: VoiceMuteGate,
    /// Use channel 0 alone instead of averaging every channel.
    first_channel_only: bool,
    shared: Arc<SharedState>,
    cable: Producer<[f32; 2]>,
    monitor: Option<Producer<[f32; 2]>>,
    mixer: PostMixer,
    /// The external source, taken from the shared slot for the life of this pipeline.
    source: Option<Box<dyn PostChainSource>>,
    cable_block: Vec<[f32; 2]>,
    monitor_block: Vec<[f32; 2]>,
}

impl CapturePipeline {
    /// Prepares the processor for the capture period and preallocates every buffer.
    pub fn new(
        mut processor: Box<dyn Processor>,
        capture_period_frames: u32,
        shared: Arc<SharedState>,
        cable: Producer<[f32; 2]>,
        monitor: Option<Producer<[f32; 2]>>,
    ) -> Self {
        let spec = prepare_processor(processor.as_mut(), capture_period_frames);
        let max_block_frames = spec.max_block_frames;
        shared.set_processor_latency_frames(clamp_to_u32(processor.latency_frames()));
        Self {
            buffer: AudioBuffer::for_spec(&spec),
            processor,
            max_block_frames,
            silence: DigitalSilenceDetector::new(ENGINE_SAMPLE_RATE),
            detect_hardware_mute: false,
            voice_gate: VoiceMuteGate::new(),
            first_channel_only: false,
            source: shared.post_source.take(),
            mixer: PostMixer::new(max_block_frames),
            cable_block: vec![[0.0; 2]; max_block_frames],
            monitor_block: vec![[0.0; 2]; max_block_frames],
            shared,
            cable,
            monitor,
        }
    }

    /// Applies the quirks of a known microphone model. Without a profile the pipeline downmixes
    /// every channel and never reports a hardware mute (a generic microphone may legitimately
    /// produce exact zeros, for example through an internal noise gate).
    pub fn with_mic_profile(mut self, profile: Option<MicProfile>) -> Self {
        self.first_channel_only =
            profile.is_some_and(MicProfile::is_mono_presented_as_multichannel);
        self.detect_hardware_mute = profile.is_some_and(MicProfile::mutes_to_digital_silence);
        self
    }

    /// Gives the processor back (it keeps the user's effect chain across sessions) and returns
    /// the external source to its slot for the next session.
    pub fn into_processor(mut self) -> Box<dyn Processor> {
        if let Some(source) = self.source.take() {
            self.shared.post_source.put(source);
        }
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
            fill_signal(
                self.buffer.channel_mut(0),
                source.filter(|_| !flagged_silent),
                channels,
                self.first_channel_only,
            );
            self.process_block();
            offset += block_frames;
        }
        self.shared
            .set_processor_latency_frames(clamp_to_u32(self.processor.latency_frames()));
    }

    fn process_block(&mut self) {
        if self.detect_hardware_mute {
            let muted = self.silence.update(self.buffer.channel(0));
            self.shared.set_hardware_muted(muted);
        }
        self.shared.input_meter.record(self.buffer.channel(0));
        if self.shared.monitor_feed() && self.shared.monitor_enabled() {
            self.shared.feedback_tap.write(self.buffer.channel(0));
        }

        self.processor.process(&mut self.buffer);

        // While the device is muted nothing of the chain may reach the cable: effect tails and
        // denoiser state included. Once the fade-out is over the chain is flushed, so no stale
        // tail comes back with the unmute.
        let hardware_muted = self.detect_hardware_mute && self.shared.hardware_muted();
        let gate = self
            .voice_gate
            .process(self.buffer.channel_mut(0), hardware_muted);
        if gate == GateOutcome::JustClosed {
            self.processor.reset();
        }

        let output = self.buffer.channel(0);
        if self.shared.output_meter.record(output).peak > VOICE_ACTIVITY_PEAK {
            self.shared.mark_voice_activity();
        }

        let settings = self.shared.post_mix_settings();
        let feed_monitor = self.shared.monitor_feed() && self.monitor.is_some();
        let frames = self.mixer.process(
            output,
            self.source
                .as_mut()
                .map(|source| source.as_mut() as &mut dyn PostChainSource),
            &settings,
            &mut self.cable_block,
            feed_monitor.then_some(self.monitor_block.as_mut_slice()),
        );

        let cable_frames = self.cable_block.get(..frames).unwrap_or_default();
        let (_, dropped) = self.cable.push_partial_slice(cable_frames);
        if !dropped.is_empty() {
            self.shared.cable.record_overrun(dropped.len() as u64);
        }
        if feed_monitor && let Some(monitor) = self.monitor.as_mut() {
            let monitor_frames = self.monitor_block.get(..frames).unwrap_or_default();
            let (_, dropped) = monitor.push_partial_slice(monitor_frames);
            if !dropped.is_empty() {
                self.shared.monitor.record_overrun(dropped.len() as u64);
            }
        }
    }
}

fn clamp_to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Writes the mono signal of `source` into `destination`: channel 0 for a known mono
/// microphone, otherwise the average of every channel. Zeros when the samples are unavailable.
/// Allocation-free: it reads `source` once, frame by frame.
fn fill_signal(
    destination: &mut [f32],
    source: Option<&[f32]>,
    channels: usize,
    first_channel_only: bool,
) {
    let Some(source) = source else {
        destination.fill(0.0);
        return;
    };
    if channels == 1 {
        for (slot, &sample) in destination.iter_mut().zip(source) {
            *slot = sample;
        }
        return;
    }
    if first_channel_only {
        let signal = source.iter().skip(MONO_SIGNAL_CHANNEL).step_by(channels);
        for (slot, &sample) in destination.iter_mut().zip(signal) {
            *slot = sample;
        }
        return;
    }
    let scale = 1.0 / channels as f32;
    for (slot, frame) in destination.iter_mut().zip(source.chunks_exact(channels)) {
        *slot = frame.iter().sum::<f32>() * scale;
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
        cable: rtrb::Consumer<[f32; 2]>,
        monitor: rtrb::Consumer<[f32; 2]>,
        shared: Arc<SharedState>,
    }

    fn rig(capacity: usize, factor: f32) -> Rig {
        let shared = Arc::new(SharedState::new(true, 0.0));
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

    /// The left channel of every queued frame; the voice is mono, so both channels must match.
    fn drain(consumer: &mut rtrb::Consumer<[f32; 2]>) -> Vec<f32> {
        let mut samples = Vec::new();
        while let Ok([left, right]) = consumer.pop() {
            assert_eq!(left.to_bits(), right.to_bits());
            samples.push(left);
        }
        samples
    }

    fn k688_rig(capacity: usize) -> Rig {
        let mut rig = rig(capacity, 1.0);
        rig.pipeline = rig.pipeline.with_mic_profile(Some(MicProfile::FifineK688));
        rig
    }

    #[test]
    fn a_known_mono_microphone_uses_only_the_first_channel() {
        let mut rig = k688_rig(64);
        let interleaved = [0.1, 0.9, 0.2, 0.9, 0.3, 0.9];
        rig.pipeline.process_packet(&interleaved, 2, 3, false);
        assert_eq!(drain(&mut rig.cable), vec![0.1, 0.2, 0.3]);
    }

    #[test]
    fn a_generic_stereo_microphone_is_downmixed_by_averaging() {
        let mut rig = rig(64, 1.0);
        let interleaved = [0.2, 0.6, -0.4, 0.0];
        rig.pipeline.process_packet(&interleaved, 2, 2, false);
        assert_eq!(drain(&mut rig.cable), vec![0.4, -0.2]);
    }

    #[test]
    fn a_generic_multichannel_microphone_averages_every_channel() {
        let mut rig = rig(64, 1.0);
        let interleaved = [0.3, 0.3, 0.3, 0.3, 0.6, 0.0, 0.0, 0.0];
        rig.pipeline.process_packet(&interleaved, 4, 2, false);
        let samples = drain(&mut rig.cable);
        assert!((samples[0] - 0.3).abs() < 1e-6);
        assert!((samples[1] - 0.15).abs() < 1e-6);
    }

    #[test]
    fn a_mono_signal_presented_as_stereo_is_unchanged_by_the_downmix() {
        let mut rig = rig(64, 1.0);
        rig.pipeline
            .process_packet(&[0.123, 0.123, -0.456, -0.456], 2, 2, false);
        assert_eq!(drain(&mut rig.cable), vec![0.123, -0.456]);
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
            .process_packet(&[0.8, 0.8, 0.4, 0.4], 2, 2, false);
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
    fn hardware_mute_is_never_reported_for_a_generic_microphone() {
        let mut rig = rig(32_768, 1.0);
        let zeros = vec![0.0f32; 960];
        for _ in 0..20 {
            rig.pipeline.process_packet(&zeros, 2, 480, false);
        }
        assert!(!rig.shared.hardware_muted());
    }

    #[test]
    fn hardware_mute_is_detected_after_100_ms_of_zeros_on_the_k688() {
        let mut rig = k688_rig(32_768);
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
        let (producer, _consumer) = RingBuffer::<[f32; 2]>::new(16);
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

    struct Steady(f32);

    impl PostChainSource for Steady {
        fn render(&mut self, out: &mut [[f32; 2]]) -> bool {
            out.fill([self.0, -self.0]);
            true
        }
    }

    fn drain_frames(consumer: &mut rtrb::Consumer<[f32; 2]>) -> Vec<[f32; 2]> {
        let mut frames = Vec::new();
        while let Ok(frame) = consumer.pop() {
            frames.push(frame);
        }
        frames
    }

    fn assert_frames(actual: &[[f32; 2]], expected: &[[f32; 2]]) {
        assert_eq!(actual.len(), expected.len());
        for (frame, wanted) in actual.iter().zip(expected) {
            assert!(
                (frame[0] - wanted[0]).abs() < 1e-6 && (frame[1] - wanted[1]).abs() < 1e-6,
                "{frame:?} vs {wanted:?}"
            );
        }
    }

    #[test]
    fn the_source_is_mixed_after_the_chain_into_the_cable_and_the_monitor() {
        let mut rig = rig_with_source(0.5, 0.1);
        rig.shared
            .set_post_chain_config(crate::post_chain::PostChainConfig {
                monitor_enabled: true,
                ..crate::post_chain::PostChainConfig::default()
            });
        rig.shared.set_monitor_feed(true);
        rig.pipeline.process_packet(&[0.2, 0.4], 1, 2, false);
        // The chain halves the voice, and only then is the source added.
        let expected = [[0.2, 0.0], [0.3, 0.1]];
        assert_frames(&drain_frames(&mut rig.cable), &expected);
        assert_frames(&drain_frames(&mut rig.monitor), &expected);
    }

    #[test]
    fn the_monitor_gets_the_source_alone_while_voice_monitoring_is_off() {
        let shared = Arc::new(SharedState::new(false, 0.0));
        shared.set_post_chain_config(crate::post_chain::PostChainConfig {
            monitor_enabled: true,
            ..crate::post_chain::PostChainConfig::default()
        });
        shared.post_source.put(Box::new(Steady(0.25)));
        let (cable_producer, _cable) = RingBuffer::new(64);
        let (monitor_producer, mut monitor) = RingBuffer::new(64);
        let mut pipeline = CapturePipeline::new(
            Box::new(Gain::new(1.0)),
            480,
            Arc::clone(&shared),
            cable_producer,
            Some(monitor_producer),
        );
        assert!(shared.monitor_needed());
        shared.set_monitor_feed(true);
        pipeline.process_packet(&[0.5; 4], 1, 4, false);
        let frames = drain_frames(&mut monitor);
        assert_eq!(frames.len(), 4);
        assert!(
            frames
                .iter()
                .all(|f| (f[0] - 0.25).abs() < 1e-6 && (f[1] + 0.25).abs() < 1e-6)
        );
    }

    #[test]
    fn the_source_goes_back_to_its_slot_when_the_pipeline_ends() {
        let rig = rig_with_source(1.0, 0.1);
        assert!(rig.shared.post_source.take().is_none());
        let shared = Arc::clone(&rig.shared);
        let _processor = rig.pipeline.into_processor();
        assert!(shared.post_source.take().is_some());
    }

    #[test]
    fn without_a_source_the_cable_is_the_voice_on_both_channels() {
        let mut rig = rig(64, 0.5);
        rig.pipeline.process_packet(&[0.5, -0.25], 1, 2, false);
        let frames = drain_frames(&mut rig.cable);
        assert_eq!(frames, vec![[0.25, 0.25], [-0.125, -0.125]]);
    }

    /// Rings on after its input stops, like a reverb tail: `y = x + 0.9 * y_prev`.
    struct Tail {
        memory: f32,
        resets: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Processor for Tail {
        fn prepare(&mut self, _spec: &ProcessSpec) {}

        fn process(&mut self, buffer: &mut AudioBuffer) {
            for sample in buffer.channel_mut(0) {
                self.memory = *sample + 0.9 * self.memory;
                *sample = self.memory;
            }
        }

        fn reset(&mut self) {
            self.memory = 0.0;
            self.resets
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }

        fn latency_frames(&self) -> usize {
            0
        }
    }

    struct TailRig {
        pipeline: CapturePipeline,
        cable: rtrb::Consumer<[f32; 2]>,
        shared: Arc<SharedState>,
        resets: Arc<std::sync::atomic::AtomicUsize>,
    }

    fn tail_rig(k688: bool, source_level: Option<f32>) -> TailRig {
        let shared = Arc::new(SharedState::new(false, 0.0));
        if let Some(level) = source_level {
            shared.post_source.put(Box::new(Steady(level)));
        }
        let resets = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (cable_producer, cable) = RingBuffer::new(1 << 16);
        let mut pipeline = CapturePipeline::new(
            Box::new(Tail {
                memory: 0.0,
                resets: Arc::clone(&resets),
            }),
            480,
            Arc::clone(&shared),
            cable_producer,
            None,
        );
        if k688 {
            pipeline = pipeline.with_mic_profile(Some(MicProfile::FifineK688));
        }
        TailRig {
            pipeline,
            cable,
            shared,
            resets,
        }
    }

    fn feed(rig: &mut TailRig, value: f32, blocks: usize) {
        let block = vec![value; 480];
        for _ in 0..blocks {
            rig.pipeline.process_packet(&block, 1, 480, false);
        }
    }

    #[test]
    fn the_hardware_mute_silences_the_voice_tail_and_flushes_the_chain_once() {
        let mut rig = tail_rig(true, None);
        feed(&mut rig, 0.05, 4);
        drain_frames(&mut rig.cable);
        // The mic is muted on the device: exact zeros, while the chain would still ring.
        feed(&mut rig, 0.0, 12);
        assert!(rig.shared.hardware_muted());
        let muted = drain_frames(&mut rig.cable);
        let (_, settled) = muted.split_at(480 * 11);
        assert!(
            settled.iter().all(|frame| *frame == [0.0, 0.0]),
            "no tail may reach the cable once muted"
        );
        assert_eq!(rig.resets.load(std::sync::atomic::Ordering::Relaxed), 1);
        // Back live: nothing of the old tail comes back, the voice fades in click-free.
        feed(&mut rig, 0.1, 2);
        assert!(!rig.shared.hardware_muted());
        let live = drain_frames(&mut rig.cable);
        assert!(
            live[0][0].abs() < 0.01,
            "starts from silence: {:?}",
            live[0]
        );
        for pair in live.windows(2) {
            assert!((pair[1][0] - pair[0][0]).abs() < 0.05, "no click");
        }
        assert_eq!(rig.resets.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    #[test]
    fn a_generic_microphone_is_never_gated_or_flushed() {
        let mut rig = tail_rig(false, None);
        feed(&mut rig, 0.05, 2);
        drain_frames(&mut rig.cable);
        feed(&mut rig, 0.0, 12);
        let frames = drain_frames(&mut rig.cable);
        assert!(
            frames
                .last()
                .is_some_and(|frame| frame[0] > 0.0 || frames[0][0] > 0.0)
        );
        assert_eq!(rig.resets.load(std::sync::atomic::Ordering::Relaxed), 0);
    }

    fn last_source_level(rig: &mut TailRig) -> f32 {
        // The voice is on both channels and the source has opposite signs: half the difference
        // is the source level.
        drain_frames(&mut rig.cable)
            .last()
            .map_or(f32::NAN, |frame| (frame[0] - frame[1]) / 2.0)
    }

    #[test]
    fn the_source_keeps_playing_while_muted_by_default() {
        let mut rig = tail_rig(true, Some(0.2));
        rig.shared.set_software_muted(true);
        feed(&mut rig, 0.0, 12);
        assert!((last_source_level(&mut rig) - 0.2).abs() < 1e-6);
        assert!(rig.shared.hardware_muted());
    }

    #[test]
    fn the_source_is_silenced_by_either_mute_when_the_option_is_on() {
        let mut rig = tail_rig(true, Some(0.2));
        rig.shared.set_silence_source_when_muted(true);
        feed(&mut rig, 0.01, 12);
        assert!(
            (last_source_level(&mut rig) - 0.2).abs() < 1e-6,
            "live: audible"
        );

        rig.shared.set_software_muted(true);
        feed(&mut rig, 0.01, 12);
        assert_eq!(last_source_level(&mut rig), 0.0, "software mute");

        rig.shared.set_software_muted(false);
        feed(&mut rig, 0.01, 12);
        assert!(
            (last_source_level(&mut rig) - 0.2).abs() < 1e-6,
            "unmuted again"
        );

        feed(&mut rig, 0.0, 20);
        assert!(rig.shared.hardware_muted());
        assert_eq!(last_source_level(&mut rig), 0.0, "hardware mute");

        feed(&mut rig, 0.01, 12);
        assert!(
            (last_source_level(&mut rig) - 0.2).abs() < 1e-6,
            "hardware unmuted"
        );
    }

    fn rig_with_source(factor: f32, source_level: f32) -> Rig {
        let shared = Arc::new(SharedState::new(true, 0.0));
        shared.post_source.put(Box::new(Steady(source_level)));
        let (cable_producer, cable) = RingBuffer::new(64);
        let (monitor_producer, monitor) = RingBuffer::new(64);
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
}
