//! An ordered, reconfigurable chain of processors.
//!
//! [`ProcessorChain::new`] returns two halves: the chain, owned by the audio
//! thread, and a [`ChainController`] for the control thread. The controller
//! sends commands over a lock-free SPSC queue; the chain applies them at the
//! start of its next `process` call. Processors removed on the audio thread
//! travel back through a second queue and are dropped by the controller, so the
//! audio thread never allocates or frees.

use crate::processor::{AudioBuffer, ProcessSpec, Processor};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use thiserror::Error;

/// Maximum number of processors in a chain.
pub const MAX_CHAIN_SLOTS: usize = 16;

/// Capacity of the controller-to-audio command queue.
pub const COMMAND_QUEUE_CAPACITY: usize = 64;

/// Capacity of the audio-to-controller garbage queue. It exceeds the command
/// queue capacity plus the slot count, so it cannot overflow while the
/// controller collects on every call.
pub const GARBAGE_QUEUE_CAPACITY: usize = 128;

/// Duration of the dry/wet crossfade when toggling bypass, in seconds.
pub const BYPASS_FADE_SECONDS: f32 = 0.010;

const FULLY_WET: f32 = 1.0;
const FULLY_DRY: f32 = 0.0;

/// Caller-chosen identifier of a processor inside a chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProcessorId(pub u32);

/// Why a controller call was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ChainError {
    /// The command queue has no room; try again later.
    #[error("the command queue is full")]
    QueueFull,
    /// The chain already holds [`MAX_CHAIN_SLOTS`] processors.
    #[error("the chain already holds the maximum number of processors")]
    ChainFull,
    /// A processor with this id is already in the chain.
    #[error("processor id {0:?} is already in the chain")]
    DuplicateId(ProcessorId),
    /// No processor with this id is in the chain.
    #[error("processor id {0:?} is not in the chain")]
    UnknownId(ProcessorId),
}

type BoxedProcessor = Box<dyn Processor>;

enum Command {
    Insert {
        id: ProcessorId,
        index: usize,
        processor: BoxedProcessor,
    },
    Remove(ProcessorId),
    Move {
        id: ProcessorId,
        index: usize,
    },
    SetBypass {
        id: ProcessorId,
        bypassed: bool,
    },
    ResetAll,
}

struct Slot {
    id: ProcessorId,
    processor: BoxedProcessor,
    bypassed: bool,
    /// 1.0 = fully processed, 0.0 = fully dry.
    wet_mix: f32,
}

impl Slot {
    fn new(id: ProcessorId, processor: BoxedProcessor) -> Self {
        Self {
            id,
            processor,
            bypassed: false,
            wet_mix: FULLY_WET,
        }
    }

    fn process(&mut self, buffer: &mut AudioBuffer, scratch: &mut AudioBuffer, fade_step: f32) {
        let fully_bypassed = self.bypassed && self.wet_mix <= FULLY_DRY;
        if fully_bypassed {
            return;
        }
        let fully_active = !self.bypassed && self.wet_mix >= FULLY_WET;
        if fully_active {
            self.processor.process(buffer);
            return;
        }
        self.process_crossfaded(buffer, scratch, fade_step);
    }

    fn process_crossfaded(
        &mut self,
        buffer: &mut AudioBuffer,
        scratch: &mut AudioBuffer,
        fade_step: f32,
    ) {
        if !copy_dry(buffer, scratch) {
            self.jump_to_target_without_fade(buffer);
            return;
        }
        let target = if self.bypassed { FULLY_DRY } else { FULLY_WET };
        let start = self.wet_mix;
        self.processor.process(buffer);
        let mut end = start;
        for channel in 0..buffer.channel_count() {
            end = mix_channel(
                buffer.channel_mut(channel),
                scratch.channel(channel),
                start,
                target,
                fade_step,
            );
        }
        self.wet_mix = end;
        if self.bypassed && self.wet_mix <= FULLY_DRY {
            self.processor.reset();
        }
    }

    /// Fallback for a block the scratch buffer cannot hold (a contract violation).
    fn jump_to_target_without_fade(&mut self, buffer: &mut AudioBuffer) {
        if self.bypassed {
            self.wet_mix = FULLY_DRY;
            self.processor.reset();
        } else {
            self.wet_mix = FULLY_WET;
            self.processor.process(buffer);
        }
    }
}

/// Copies the dry signal into `scratch`; false if it does not fit.
fn copy_dry(buffer: &AudioBuffer, scratch: &mut AudioBuffer) -> bool {
    let fits =
        buffer.frames() <= scratch.capacity() && buffer.channel_count() == scratch.channel_count();
    if !fits {
        return false;
    }
    scratch.set_frames(buffer.frames());
    for channel in 0..buffer.channel_count() {
        let source = buffer.channel(channel);
        for (destination, sample) in scratch.channel_mut(channel).iter_mut().zip(source) {
            *destination = *sample;
        }
    }
    true
}

/// Moves `mix` one step towards `target` without overshooting.
#[inline]
fn ramp_toward(mix: f32, target: f32, step: f32) -> f32 {
    if mix < target {
        (mix + step).min(target)
    } else {
        (mix - step).max(target)
    }
}

/// Blends `wet` (in place) with `dry` while ramping the mix; returns the final mix.
fn mix_channel(wet: &mut [f32], dry: &[f32], start: f32, target: f32, step: f32) -> f32 {
    let mut mix = start;
    for (wet_sample, dry_sample) in wet.iter_mut().zip(dry) {
        mix = ramp_toward(mix, target, step);
        *wet_sample = *dry_sample * (1.0 - mix) + *wet_sample * mix;
    }
    mix
}

/// The audio-thread half of the chain. Implements [`Processor`].
pub struct ProcessorChain {
    slots: Vec<Slot>,
    commands: Consumer<Command>,
    garbage: Producer<BoxedProcessor>,
    scratch: AudioBuffer,
    fade_step: f32,
    shared_spec: Arc<Mutex<ProcessSpec>>,
    latency: Arc<AtomicUsize>,
}

impl ProcessorChain {
    /// Creates an empty chain for `spec` together with its controller.
    ///
    /// Allocates all storage up front.
    ///
    /// # Panics
    /// Panics if `spec.channels` is not between 1 and `MAX_CHANNELS`.
    pub fn new(spec: ProcessSpec) -> (Self, ChainController) {
        let (command_producer, command_consumer) = RingBuffer::new(COMMAND_QUEUE_CAPACITY);
        let (garbage_producer, garbage_consumer) = RingBuffer::new(GARBAGE_QUEUE_CAPACITY);
        let shared_spec = Arc::new(Mutex::new(spec));
        let latency = Arc::new(AtomicUsize::new(0));
        let chain = Self {
            slots: Vec::with_capacity(MAX_CHAIN_SLOTS),
            commands: command_consumer,
            garbage: garbage_producer,
            scratch: AudioBuffer::for_spec(&spec),
            fade_step: fade_step_for(spec.sample_rate),
            shared_spec: Arc::clone(&shared_spec),
            latency: Arc::clone(&latency),
        };
        let controller = ChainController {
            commands: command_producer,
            garbage: garbage_consumer,
            spec: shared_spec,
            latency,
            ids: Vec::with_capacity(MAX_CHAIN_SLOTS),
        };
        (chain, controller)
    }

    fn apply_pending_commands(&mut self) {
        let mut changed = false;
        while let Ok(command) = self.commands.pop() {
            changed |= self.apply(command);
        }
        if changed {
            self.publish_latency();
        }
    }

    /// Applies one command; returns true if it can change the latency.
    fn apply(&mut self, command: Command) -> bool {
        match command {
            Command::Insert {
                id,
                index,
                processor,
            } => self.insert(id, index, processor),
            Command::Remove(id) => self.remove(id),
            Command::Move { id, index } => self.move_slot(id, index),
            Command::SetBypass { id, bypassed } => self.set_bypass(id, bypassed),
            Command::ResetAll => {
                self.slots
                    .iter_mut()
                    .for_each(|slot| slot.processor.reset());
                false
            }
        }
    }

    fn position_of(&self, id: ProcessorId) -> Option<usize> {
        self.slots.iter().position(|slot| slot.id == id)
    }

    fn insert(&mut self, id: ProcessorId, index: usize, processor: BoxedProcessor) -> bool {
        if self.slots.len() >= MAX_CHAIN_SLOTS || self.position_of(id).is_some() {
            self.discard(processor);
            return false;
        }
        let index = index.min(self.slots.len());
        self.slots.insert(index, Slot::new(id, processor));
        true
    }

    fn remove(&mut self, id: ProcessorId) -> bool {
        let Some(position) = self.position_of(id) else {
            return false;
        };
        let slot = self.slots.remove(position);
        self.discard(slot.processor);
        true
    }

    fn move_slot(&mut self, id: ProcessorId, index: usize) -> bool {
        let Some(position) = self.position_of(id) else {
            return false;
        };
        let slot = self.slots.remove(position);
        let index = index.min(self.slots.len());
        self.slots.insert(index, slot);
        false
    }

    fn set_bypass(&mut self, id: ProcessorId, bypassed: bool) -> bool {
        let Some(position) = self.position_of(id) else {
            return false;
        };
        let Some(slot) = self.slots.get_mut(position) else {
            return false;
        };
        slot.bypassed = bypassed;
        true
    }

    /// Hands a processor to the controller for deallocation.
    fn discard(&mut self, processor: BoxedProcessor) {
        if let Err(rtrb::PushError::Full(processor)) = self.garbage.push(processor) {
            // Unreachable by the queue sizing; leaking beats freeing on the audio thread.
            std::mem::forget(processor);
        }
    }

    fn publish_latency(&self) {
        let total: usize = self
            .slots
            .iter()
            .filter(|slot| !slot.bypassed)
            .map(|slot| slot.processor.latency_frames())
            .sum();
        self.latency.store(total, Ordering::Relaxed);
    }
}

fn fade_step_for(sample_rate: f32) -> f32 {
    let fade_frames = (BYPASS_FADE_SECONDS * sample_rate).round().max(1.0);
    1.0 / fade_frames
}

impl Processor for ProcessorChain {
    /// Re-prepares the scratch buffer and every processor. Call off the audio thread.
    fn prepare(&mut self, spec: &ProcessSpec) {
        *self
            .shared_spec
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = *spec;
        self.scratch = AudioBuffer::for_spec(spec);
        self.fade_step = fade_step_for(spec.sample_rate);
        for slot in &mut self.slots {
            slot.processor.prepare(spec);
        }
        self.publish_latency();
    }

    /// Real-time safe: applies pending commands, then runs the slots in order.
    fn process(&mut self, buffer: &mut AudioBuffer) {
        self.apply_pending_commands();
        let fade_step = self.fade_step;
        for slot in &mut self.slots {
            slot.process(buffer, &mut self.scratch, fade_step);
        }
    }

    fn reset(&mut self) {
        for slot in &mut self.slots {
            slot.processor.reset();
        }
    }

    fn latency_frames(&self) -> usize {
        self.latency.load(Ordering::Relaxed)
    }
}

/// The control-thread half of the chain.
///
/// Every method is non-blocking. Changes take effect when the audio thread
/// next calls `process`.
pub struct ChainController {
    commands: Producer<Command>,
    garbage: Consumer<BoxedProcessor>,
    spec: Arc<Mutex<ProcessSpec>>,
    latency: Arc<AtomicUsize>,
    /// Mirror of the slot order as it will be once all commands are applied.
    ids: Vec<ProcessorId>,
}

impl ChainController {
    /// Prepares `processor` for the current spec and queues it at `index`
    /// (clamped to the chain length).
    pub fn insert(
        &mut self,
        id: ProcessorId,
        index: usize,
        mut processor: BoxedProcessor,
    ) -> Result<(), ChainError> {
        self.collect_garbage();
        if self.ids.contains(&id) {
            return Err(ChainError::DuplicateId(id));
        }
        if self.ids.len() >= MAX_CHAIN_SLOTS {
            return Err(ChainError::ChainFull);
        }
        let spec = *self.spec.lock().unwrap_or_else(PoisonError::into_inner);
        processor.prepare(&spec);
        self.send(Command::Insert {
            id,
            index,
            processor,
        })?;
        self.ids.insert(index.min(self.ids.len()), id);
        Ok(())
    }

    /// Queues removal of `id`; the processor is dropped here after the audio
    /// thread hands it back.
    pub fn remove(&mut self, id: ProcessorId) -> Result<(), ChainError> {
        self.collect_garbage();
        let position = self.position_of(id)?;
        self.send(Command::Remove(id))?;
        self.ids.remove(position);
        Ok(())
    }

    /// Queues a move of `id` to `index` (clamped to the last position).
    pub fn move_to(&mut self, id: ProcessorId, index: usize) -> Result<(), ChainError> {
        self.collect_garbage();
        let position = self.position_of(id)?;
        self.send(Command::Move { id, index })?;
        self.ids.remove(position);
        self.ids.insert(index.min(self.ids.len()), id);
        Ok(())
    }

    /// Queues a bypass change for `id`; the transition is crossfaded.
    pub fn set_bypassed(&mut self, id: ProcessorId, bypassed: bool) -> Result<(), ChainError> {
        self.collect_garbage();
        self.position_of(id)?;
        self.send(Command::SetBypass { id, bypassed })
    }

    /// Queues a `reset()` of every processor.
    pub fn reset_all(&mut self) -> Result<(), ChainError> {
        self.collect_garbage();
        self.send(Command::ResetAll)
    }

    /// Drops processors the audio thread has handed back; returns how many.
    pub fn collect_garbage(&mut self) -> usize {
        let mut collected = 0;
        while self.garbage.pop().is_ok() {
            collected += 1;
        }
        collected
    }

    /// Latency of the non-bypassed slots as last published by the audio thread.
    pub fn latency_frames(&self) -> usize {
        self.latency.load(Ordering::Relaxed)
    }

    /// Processor ids in chain order, once all queued commands are applied.
    pub fn ids(&self) -> &[ProcessorId] {
        &self.ids
    }

    fn position_of(&self, id: ProcessorId) -> Result<usize, ChainError> {
        self.ids
            .iter()
            .position(|candidate| *candidate == id)
            .ok_or(ChainError::UnknownId(id))
    }

    fn send(&mut self, command: Command) -> Result<(), ChainError> {
        self.commands
            .push(command)
            .map_err(|_| ChainError::QueueFull)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gain::GainProcessor;
    use std::f32::consts::TAU;
    use std::sync::atomic::AtomicBool;
    use std::thread;

    const SAMPLE_RATE: f32 = 48_000.0;
    const BLOCK_FRAMES: usize = 128;
    const SPEC: ProcessSpec = ProcessSpec {
        sample_rate: SAMPLE_RATE,
        max_block_frames: BLOCK_FRAMES,
        channels: 1,
    };

    #[derive(Clone, Copy)]
    enum Op {
        Add(f32),
        Mul(f32),
    }

    impl Op {
        fn apply(self, x: f32) -> f32 {
            match self {
                Op::Add(c) => x + c,
                Op::Mul(c) => x * c,
            }
        }
    }

    struct OpProcessor {
        op: Op,
        latency: usize,
        resets: Arc<AtomicUsize>,
        drops: Arc<AtomicUsize>,
    }

    impl OpProcessor {
        fn boxed(op: Op) -> Box<dyn Processor> {
            Self::with(op, 0, &Counters::new())
        }

        fn with(op: Op, latency: usize, counters: &Counters) -> Box<dyn Processor> {
            Box::new(Self {
                op,
                latency,
                resets: Arc::clone(&counters.resets),
                drops: Arc::clone(&counters.drops),
            })
        }
    }

    impl Drop for OpProcessor {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Processor for OpProcessor {
        fn prepare(&mut self, _spec: &ProcessSpec) {}

        fn process(&mut self, buffer: &mut AudioBuffer) {
            for channel in 0..buffer.channel_count() {
                for sample in buffer.channel_mut(channel) {
                    *sample = self.op.apply(*sample);
                }
            }
        }

        fn reset(&mut self) {
            self.resets.fetch_add(1, Ordering::SeqCst);
        }

        fn latency_frames(&self) -> usize {
            self.latency
        }
    }

    struct Counters {
        resets: Arc<AtomicUsize>,
        drops: Arc<AtomicUsize>,
    }

    impl Counters {
        fn new() -> Self {
            Self {
                resets: Arc::new(AtomicUsize::new(0)),
                drops: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    fn id(value: u32) -> ProcessorId {
        ProcessorId(value)
    }

    fn run_value(chain: &mut ProcessorChain, input: f32) -> f32 {
        let mut buffer = AudioBuffer::for_spec(&SPEC);
        buffer.channel_mut(0).fill(input);
        chain.process(&mut buffer);
        buffer.channel(0)[BLOCK_FRAMES - 1]
    }

    fn expected(ops: &[Op], input: f32) -> f32 {
        ops.iter().fold(input, |value, op| op.apply(value))
    }

    #[test]
    fn empty_chain_is_bit_exact() {
        let (mut chain, _controller) = ProcessorChain::new(SPEC);
        let mut buffer = AudioBuffer::for_spec(&SPEC);
        for (n, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = (n as f32 * 0.37).sin();
        }
        let before = buffer.channel(0).to_vec();
        chain.process(&mut buffer);
        assert!(
            before
                .iter()
                .zip(buffer.channel(0))
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn processors_run_in_order() {
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, OpProcessor::boxed(Op::Add(1.0)))
            .unwrap();
        controller
            .insert(id(2), 1, OpProcessor::boxed(Op::Mul(2.0)))
            .unwrap();
        assert_eq!(
            run_value(&mut chain, 3.0),
            expected(&[Op::Add(1.0), Op::Mul(2.0)], 3.0)
        );
    }

    #[test]
    fn insert_at_index_and_clamping() {
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, OpProcessor::boxed(Op::Add(1.0)))
            .unwrap();
        controller
            .insert(id(2), 0, OpProcessor::boxed(Op::Mul(2.0)))
            .unwrap();
        controller
            .insert(id(3), 99, OpProcessor::boxed(Op::Add(10.0)))
            .unwrap();
        assert_eq!(controller.ids(), &[id(2), id(1), id(3)]);
        let ops = [Op::Mul(2.0), Op::Add(1.0), Op::Add(10.0)];
        assert_eq!(run_value(&mut chain, 1.5), expected(&ops, 1.5));
    }

    #[test]
    fn move_reorders_slots() {
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, OpProcessor::boxed(Op::Add(1.0)))
            .unwrap();
        controller
            .insert(id(2), 1, OpProcessor::boxed(Op::Mul(2.0)))
            .unwrap();
        controller.move_to(id(2), 0).unwrap();
        assert_eq!(controller.ids(), &[id(2), id(1)]);
        let ops = [Op::Mul(2.0), Op::Add(1.0)];
        assert_eq!(run_value(&mut chain, 3.0), expected(&ops, 3.0));
    }

    #[test]
    fn remove_drops_slot_and_returns_garbage_to_controller() {
        let counters = Counters::new();
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, OpProcessor::with(Op::Add(1.0), 0, &counters))
            .unwrap();
        run_value(&mut chain, 0.0);
        controller.remove(id(1)).unwrap();
        assert_eq!(run_value(&mut chain, 5.0), 5.0);
        assert_eq!(counters.drops.load(Ordering::SeqCst), 0);
        assert_eq!(controller.collect_garbage(), 1);
        assert_eq!(counters.drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn rejected_insert_is_returned_as_garbage_not_dropped_on_audio_thread() {
        let counters = Counters::new();
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, OpProcessor::boxed(Op::Add(1.0)))
            .unwrap();
        // Queue a duplicate behind the controller's back to exercise the audio-side guard.
        controller
            .send(Command::Insert {
                id: id(1),
                index: 0,
                processor: OpProcessor::with(Op::Add(100.0), 0, &counters),
            })
            .unwrap();
        assert_eq!(run_value(&mut chain, 0.0), 1.0);
        assert_eq!(counters.drops.load(Ordering::SeqCst), 0);
        assert_eq!(controller.collect_garbage(), 1);
        assert_eq!(counters.drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn controller_validates_ids_and_capacity() {
        let (_chain, mut controller) = ProcessorChain::new(SPEC);
        assert_eq!(controller.remove(id(9)), Err(ChainError::UnknownId(id(9))));
        assert_eq!(
            controller.set_bypassed(id(9), true),
            Err(ChainError::UnknownId(id(9)))
        );
        controller
            .insert(id(1), 0, OpProcessor::boxed(Op::Add(1.0)))
            .unwrap();
        assert_eq!(
            controller.insert(id(1), 0, OpProcessor::boxed(Op::Add(1.0))),
            Err(ChainError::DuplicateId(id(1)))
        );
        for n in 2..=MAX_CHAIN_SLOTS as u32 {
            controller
                .insert(id(n), 0, OpProcessor::boxed(Op::Add(1.0)))
                .unwrap();
        }
        assert_eq!(
            controller.insert(id(99), 0, OpProcessor::boxed(Op::Add(1.0))),
            Err(ChainError::ChainFull)
        );
    }

    #[test]
    fn full_command_queue_returns_error_instead_of_blocking() {
        let (_chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, OpProcessor::boxed(Op::Add(1.0)))
            .unwrap();
        for _ in 0..COMMAND_QUEUE_CAPACITY - 1 {
            controller.reset_all().unwrap();
        }
        assert_eq!(controller.reset_all(), Err(ChainError::QueueFull));
    }

    #[test]
    fn fully_bypassed_chain_is_bit_exact_and_processor_is_reset() {
        let counters = Counters::new();
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, OpProcessor::with(Op::Mul(0.5), 0, &counters))
            .unwrap();
        controller.set_bypassed(id(1), true).unwrap();
        // Run past the fade.
        for _ in 0..8 {
            run_value(&mut chain, 1.0);
        }
        assert_eq!(counters.resets.load(Ordering::SeqCst), 1);
        let mut buffer = AudioBuffer::for_spec(&SPEC);
        for (n, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = (n as f32 * 0.11).cos();
        }
        let before = buffer.channel(0).to_vec();
        chain.process(&mut buffer);
        assert!(
            before
                .iter()
                .zip(buffer.channel(0))
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert_eq!(counters.resets.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn bypass_toggle_is_click_free() {
        const SINE_HZ: f32 = 440.0;
        const AMPLITUDE: f32 = 0.5;
        const MAX_STEP: f32 = 0.05;
        const BLOCKS: usize = 40;
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, Box::new(GainProcessor::new(-12.0)))
            .unwrap();
        let mut output = Vec::new();
        let mut frame_index = 0usize;
        for block in 0..BLOCKS {
            if block == 10 {
                controller.set_bypassed(id(1), true).unwrap();
            }
            if block == 25 {
                controller.set_bypassed(id(1), false).unwrap();
            }
            let mut buffer = AudioBuffer::for_spec(&SPEC);
            for sample in buffer.channel_mut(0) {
                *sample = AMPLITUDE * (TAU * SINE_HZ * frame_index as f32 / SAMPLE_RATE).sin();
                frame_index += 1;
            }
            chain.process(&mut buffer);
            output.extend_from_slice(buffer.channel(0));
        }
        let largest_step = output
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(largest_step < MAX_STEP, "step {largest_step}");
    }

    #[test]
    fn bypassed_signal_passes_unchanged_after_fade() {
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, Box::new(GainProcessor::new(-12.0)))
            .unwrap();
        controller.set_bypassed(id(1), true).unwrap();
        for _ in 0..8 {
            run_value(&mut chain, 0.7);
        }
        assert_eq!(run_value(&mut chain, 0.7), 0.7);
    }

    #[test]
    fn latency_is_sum_of_non_bypassed_slots() {
        let counters = Counters::new();
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, OpProcessor::with(Op::Add(0.0), 10, &counters))
            .unwrap();
        controller
            .insert(id(2), 1, OpProcessor::with(Op::Add(0.0), 32, &counters))
            .unwrap();
        run_value(&mut chain, 0.0);
        assert_eq!(controller.latency_frames(), 42);
        assert_eq!(chain.latency_frames(), 42);
        controller.set_bypassed(id(2), true).unwrap();
        run_value(&mut chain, 0.0);
        assert_eq!(controller.latency_frames(), 10);
        controller.remove(id(1)).unwrap();
        run_value(&mut chain, 0.0);
        assert_eq!(controller.latency_frames(), 0);
    }

    #[test]
    fn reset_all_resets_every_processor() {
        let counters = Counters::new();
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        controller
            .insert(id(1), 0, OpProcessor::with(Op::Add(0.0), 0, &counters))
            .unwrap();
        controller
            .insert(id(2), 1, OpProcessor::with(Op::Add(0.0), 0, &counters))
            .unwrap();
        controller.reset_all().unwrap();
        run_value(&mut chain, 0.0);
        assert_eq!(counters.resets.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn prepare_updates_spec_seen_by_controller() {
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        let new_spec = ProcessSpec {
            sample_rate: 44_100.0,
            max_block_frames: 256,
            channels: 1,
        };
        chain.prepare(&new_spec);
        controller
            .insert(id(1), 0, Box::new(GainProcessor::new(0.0)))
            .unwrap();
        let mut buffer = AudioBuffer::for_spec(&new_spec);
        chain.process(&mut buffer);
        assert_eq!(buffer.frames(), 256);
    }

    #[test]
    fn stress_random_commands_against_running_audio_thread() {
        const AUDIO_BLOCKS: usize = 3_000;
        const ID_SPACE: u32 = 24;
        let (mut chain, mut controller) = ProcessorChain::new(SPEC);
        let audio_done = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                let mut state = 0x9E37_79B9_u32;
                let mut next = move || {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    state
                };
                while !audio_done.load(Ordering::Relaxed) {
                    let target = id(next() % ID_SPACE);
                    let index = (next() % 20) as usize;
                    let _ = match next() % 6 {
                        0 | 1 => {
                            let db = (next() % 30) as f32 - 6.0;
                            controller.insert(target, index, Box::new(GainProcessor::new(db)))
                        }
                        2 => controller.remove(target),
                        3 => controller.move_to(target, index),
                        4 => controller.set_bypassed(target, next() % 2 == 0),
                        _ => controller.reset_all(),
                    };
                    thread::yield_now();
                }
            });
            for block in 0..AUDIO_BLOCKS {
                let mut buffer = AudioBuffer::for_spec(&SPEC);
                for (n, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
                    *sample = 0.1 * ((block * BLOCK_FRAMES + n) as f32 * 0.05).sin();
                }
                chain.process(&mut buffer);
                assert!(buffer.channel(0).iter().all(|sample| sample.is_finite()));
                thread::yield_now();
            }
            audio_done.store(true, Ordering::Relaxed);
        });
    }
}
