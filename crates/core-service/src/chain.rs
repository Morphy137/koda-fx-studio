//! Building the voice chain and the handles that control it while the engine runs.
//!
//! The chain is input gain, input tap, the seven reorderable modules (denoiser, noise gate,
//! equaliser, compressor, de-esser, saturator, limiter, in the user's [`ChainOrder`]), output
//! gain, the mute stage, the loudness tap and the output tap (see [`crate::chain_order`]).
//! **Every module is always inserted**; "enabled" only toggles the chain's click-free bypass
//! flag, and reordering only moves slots. Modules are never inserted or removed while the engine
//! runs, because the denoiser's FFT library allocates lazily once per thread and that warm-up
//! must happen when the engine prepares the chain on the audio thread.

use fs_audio_engine::ENGINE_SAMPLE_RATE;
use fs_dsp::chain::{ChainController, ChainError, ProcessorChain, ProcessorId};
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};
use fs_echo_cancel::ReferenceProducer;
use fs_voice_fx::effects::{BleepParams, IrKernel, IrReverbControl, RadioParams};

use crate::chain_order::{ChainOrder, slot_ids};
use crate::error::ServiceError;
use crate::meters::{ChainMeters, MeterSources};
use crate::modules::{FX_MODULES, assemble};
use crate::mute_stage::MuteHandle;
use crate::params::{ParamTarget, ParamValue};
use crate::registry::{ParamMap, registry};
use crate::settings::AudioSettings;
use crate::visual::{VisualFrame, VisualPipeline};

/// Initial block size; the engine re-prepares the chain with the real one.
pub(crate) const INITIAL_BLOCK_FRAMES: usize = 480;
/// The voice chain is mono.
pub(crate) const VOICE_CHAIN_CHANNELS: usize = 1;
/// Silent blocks run through a new chain so that its queued commands are applied and the bypass
/// crossfades of disabled modules (10 ms, one block) are finished before the engine starts.
const PRIMING_BLOCKS: usize = 2;

/// Control-side handles of a chain that was handed to the engine.
pub struct ChainHandles {
    pub controller: ChainController,
    /// Index-aligned with the registry's descriptors.
    targets: Vec<ParamTarget>,
    meters: MeterSources,
    mute: MuteHandle,
    radio: RadioParams,
    bleep: BleepParams,
    ir_reverb: IrReverbControl,
    /// The impulse response the audio thread has not accepted yet (`Some(None)` = clear it).
    pending_ir: Option<Option<Box<IrKernel>>>,
    fx_enabled: bool,
    visual: VisualPipeline,
    /// The echo canceller's reference ring producer until the session's loopback takes it.
    echo_reference: Option<ReferenceProducer>,
}

fn is_fx_processor(id: ProcessorId) -> bool {
    FX_MODULES.iter().any(|info| info.processor_id == id)
}

impl ChainHandles {
    /// Writes one (already validated) value to the chain: to the DSP handle, or to the bypass
    /// flag for a module switch. Lock-free; takes effect on the audio thread's next block.
    pub(crate) fn apply(
        &mut self,
        position: usize,
        value: &ParamValue,
    ) -> Result<(), ServiceError> {
        let Some(target) = self.targets.get(position) else {
            return Ok(());
        };
        match (target, value) {
            (ParamTarget::Float(param), ParamValue::Float(number)) => param.set(*number),
            (ParamTarget::Bool(param), ParamValue::Bool(flag)) => param.set(*flag),
            (ParamTarget::Choice { options, set, .. }, ParamValue::Choice(option)) => {
                if let Some(index) = options.iter().position(|candidate| candidate == option) {
                    set(index);
                }
            }
            (ParamTarget::DynamicChoice, ParamValue::Choice(_)) => {}
            (ParamTarget::Enabled(processor), ParamValue::Bool(enabled)) => {
                let active = *enabled && (self.fx_enabled || !is_fx_processor(*processor));
                self.controller.set_bypassed(*processor, !active)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Toggles the master FX switch smoothly without changing `<fx_*>.enabled` parameter values.
    pub(crate) fn set_fx_enabled(
        &mut self,
        enabled: bool,
        values: &ParamMap,
    ) -> Result<(), ServiceError> {
        self.fx_enabled = enabled;
        for info in FX_MODULES {
            let module_enabled = values
                .get(&format!("{}.enabled", info.id))
                .and_then(ParamValue::as_bool)
                .unwrap_or(false);
            self.controller
                .set_bypassed(info.processor_id, !(enabled && module_enabled))?;
        }
        Ok(())
    }

    /// Triggers the radio PTT start chime on the live audio thread (wait-free).
    pub(crate) fn trigger_radio_ptt_start(&self) {
        self.radio.trigger_ptt_start();
    }

    /// Triggers the radio PTT release chime on the live audio thread (wait-free).
    pub(crate) fn trigger_radio_ptt_end(&self) {
        self.radio.trigger_ptt_end();
    }

    /// Presses the censor bleep hold on the live audio thread (wait-free).
    pub(crate) fn trigger_bleep_start(&self) {
        self.bleep.set_held(true);
    }

    /// Releases the censor bleep hold on the live audio thread (wait-free).
    pub(crate) fn trigger_bleep_end(&self) {
        self.bleep.set_held(false);
    }

    /// Sets the convolution reverb's impulse response (`None` clears it). The newest request
    /// wins: it waits here while the audio thread's queue is full (a bypassed module does not
    /// consume it) and is retried by [`pump_impulse_response`](Self::pump_impulse_response).
    pub(crate) fn set_impulse_response(&mut self, kernel: Option<IrKernel>) {
        self.pending_ir = Some(kernel.map(Box::new));
        self.pump_impulse_response();
    }

    /// Hands a waiting impulse response to the audio thread, if its queue has room.
    pub(crate) fn pump_impulse_response(&mut self) {
        let Some(request) = self.pending_ir.take() else {
            return;
        };
        self.pending_ir = match request {
            Some(kernel) => self.ir_reverb.load(kernel).err().map(Some),
            None => self.ir_reverb.clear().err().map(|_| None),
        };
    }

    /// Writes every value of `values`; missing or invalid entries take their default.
    pub(crate) fn apply_all(&mut self, values: &ParamMap) -> Result<(), ServiceError> {
        let values = registry().sanitize(values);
        for (position, descriptor) in registry().descriptors().iter().enumerate() {
            if let Some(value) = values.get(&descriptor.id) {
                self.apply(position, value)?;
            }
        }
        Ok(())
    }

    /// The value held by the DSP handle, if the parameter has a readable one.
    pub(crate) fn read(&self, position: usize) -> Option<ParamValue> {
        self.targets.get(position).and_then(ParamTarget::read)
    }

    /// Starts or ends a "learn silence" run of the noise gate.
    pub(crate) fn set_gate_learning(&self, learning: bool) {
        self.meters.gate.learn.set(learning);
    }

    /// Moves the reorderable modules (and the attached FX block before `limiter`) into `order`,
    /// live and without inserting or removing anything. Only slots out of place move.
    pub(crate) fn apply_order(&mut self, order: &ChainOrder) -> Result<(), ServiceError> {
        for (slot, id) in slot_ids(order).into_iter().enumerate() {
            if self.controller.ids().get(slot) != Some(&id) {
                self.controller.move_to(id, slot)?;
            }
        }
        Ok(())
    }

    /// Mutes or unmutes everything sent to the cable and the monitor (click-free).
    pub(crate) fn set_muted(&self, muted: bool) {
        self.mute.set(muted);
    }

    /// Switches the visualiser taps on or off.
    pub(crate) fn set_visualizer_enabled(&mut self, enabled: bool) {
        self.visual.set_enabled(enabled);
    }

    /// Drains the visualiser taps and computes the next frame.
    pub(crate) fn visual_frame(&mut self) -> VisualFrame {
        self.visual.frame()
    }

    /// The echo canceller's reference producer, for the loopback thread (once).
    pub(crate) fn take_echo_reference(&mut self) -> Option<ReferenceProducer> {
        self.echo_reference.take()
    }

    /// Reads every meter. Cheap: relaxed atomic loads only.
    pub(crate) fn read_meters(&self) -> ChainMeters {
        self.meters.read(self.controller.latency_frames())
    }
}

/// Builds the chain the engine will run, with every parameter initialised from `settings` and
/// the reorderable modules in `order`.
pub fn build_default_chain(
    settings: &AudioSettings,
    order: &ChainOrder,
) -> Result<(ProcessorChain, ChainHandles), ServiceError> {
    let spec = ProcessSpec {
        sample_rate: ENGINE_SAMPLE_RATE as f32,
        max_block_frames: INITIAL_BLOCK_FRAMES,
        channels: VOICE_CHAIN_CHANNELS,
    };
    let (mut chain, mut controller) = ProcessorChain::new(spec);
    let assembly = assemble();
    let mut processors = assembly.processors;
    for (index, id) in slot_ids(order).into_iter().enumerate() {
        let position = processors
            .iter()
            .position(|(candidate, _)| *candidate == id)
            .ok_or(ChainError::UnknownId(id))?;
        let (id, processor) = processors.remove(position);
        controller.insert(id, index, processor)?;
    }
    let controls = assembly.controls;
    let mut handles = ChainHandles {
        controller,
        targets: assembly.targets,
        meters: assembly.meters,
        mute: controls.mute,
        radio: controls.radio,
        bleep: controls.bleep,
        ir_reverb: controls.ir_reverb,
        pending_ir: None,
        fx_enabled: settings.fx_enabled,
        visual: VisualPipeline::new(controls.input_tap, controls.output_tap),
        echo_reference: controls.echo_reference,
    };
    handles.apply_all(&settings.chain)?;
    prime(&mut chain);
    Ok((chain, handles))
}

/// Runs silence through the chain so queued commands are applied (see [`PRIMING_BLOCKS`]).
///
/// Without this the inserts would only be applied by the engine's first `process` call, *after*
/// its `prepare` on the audio thread, which would skip the denoiser's per-thread warm-up.
fn prime(chain: &mut ProcessorChain) {
    let mut buffer = AudioBuffer::new(VOICE_CHAIN_CHANNELS, INITIAL_BLOCK_FRAMES);
    for _ in 0..PRIMING_BLOCKS {
        buffer.set_frames(INITIAL_BLOCK_FRAMES);
        buffer.clear();
        chain.process(&mut buffer);
    }
}

#[cfg(test)]
mod tests {
    use fs_dsp::chain::ProcessorId;
    use fs_dsp::loudness::SILENCE_FLOOR_LUFS;

    use super::*;
    use crate::modules::{INPUT_GAIN_PARAM_ID, MODULES, assemble as assemble_fresh, is_fx_module};

    const BLOCKS: usize = 40;
    const TOLERANCE: f32 = 1e-3;
    const SINE_HZ: f32 = 220.0;
    const LOUD_AMPLITUDE: f32 = 8.0;

    fn spec() -> ProcessSpec {
        ProcessSpec {
            sample_rate: ENGINE_SAMPLE_RATE as f32,
            max_block_frames: INITIAL_BLOCK_FRAMES,
            channels: VOICE_CHAIN_CHANNELS,
        }
    }

    fn position(id: &str) -> usize {
        registry().position(id).unwrap()
    }

    fn settings_with(changes: &[(&str, ParamValue)]) -> AudioSettings {
        let mut settings = AudioSettings::default();
        for (id, value) in changes {
            settings.chain.insert((*id).to_owned(), value.clone());
        }
        settings
    }

    /// Runs `BLOCKS` blocks of a sine through the chain; returns the output of the last block
    /// and the largest absolute sample seen over all blocks.
    fn run_sine(chain: &mut ProcessorChain, amplitude: f32) -> (Vec<f32>, f32) {
        let mut buffer = AudioBuffer::new(VOICE_CHAIN_CHANNELS, INITIAL_BLOCK_FRAMES);
        let mut phase = 0.0_f32;
        let step = SINE_HZ / ENGINE_SAMPLE_RATE as f32;
        let mut peak = 0.0_f32;
        let mut last = Vec::new();
        for _ in 0..BLOCKS {
            buffer.set_frames(INITIAL_BLOCK_FRAMES);
            for sample in buffer.channel_mut(0) {
                *sample = amplitude * (std::f32::consts::TAU * phase).sin();
                phase = (phase + step).fract();
            }
            chain.process(&mut buffer);
            let output = buffer.channel(0);
            peak = output
                .iter()
                .fold(peak, |peak, sample| peak.max(sample.abs()));
            last = output.to_vec();
        }
        (last, peak)
    }

    fn expected_latency(settings: &AudioSettings) -> usize {
        let spec = spec();
        let mut assembly = assemble_fresh();
        MODULES
            .iter()
            .filter(|info| {
                !info.can_be_disabled
                    || (settings.chain[&format!("{}.enabled", info.id)] == ParamValue::Bool(true)
                        && (settings.fx_enabled || !is_fx_module(info.id)))
            })
            .map(|info| {
                let (_, processor) = assembly
                    .processors
                    .iter_mut()
                    .find(|(id, _)| *id == info.processor_id)
                    .unwrap();
                processor.prepare(&spec);
                processor.latency_frames()
            })
            .sum()
    }

    fn idle_latency_frames(settings: &AudioSettings) -> usize {
        let (_chain, handles) = build(settings);
        handles.controller.latency_frames()
    }

    fn build(settings: &AudioSettings) -> (ProcessorChain, ChainHandles) {
        build_default_chain(settings, &ChainOrder::default()).unwrap()
    }

    fn reversed_order() -> ChainOrder {
        let reversed: Vec<String> = ChainOrder::default().ids().into_iter().rev().collect();
        ChainOrder::parse(&reversed).unwrap()
    }

    #[test]
    fn the_chain_contains_every_module_in_order() {
        let (_chain, handles) = build(&AudioSettings::default());
        assert_eq!(
            handles.controller.ids(),
            slot_ids(&ChainOrder::default()).as_slice()
        );
        for info in MODULES {
            assert!(handles.controller.ids().contains(&info.processor_id));
        }
        assert_eq!(
            handles.controller.ids().last(),
            Some(&crate::visual_tap::OUTPUT_TAP_ID)
        );
    }

    #[test]
    fn the_chain_is_built_in_the_stored_order() {
        let order = reversed_order();
        let (_chain, handles) = build_default_chain(&AudioSettings::default(), &order).unwrap();
        assert_eq!(handles.controller.ids(), slot_ids(&order).as_slice());
    }

    #[test]
    fn a_live_reorder_keeps_every_module_inserted_and_the_latency_unchanged() {
        let settings = settings_with(&[("saturation.enabled", ParamValue::Bool(true))]);
        let (mut chain, mut handles) = build(&settings);
        let before_ids: Vec<ProcessorId> = handles.controller.ids().to_vec();
        let latency = handles.controller.latency_frames();
        let order = reversed_order();
        handles.apply_order(&order).unwrap();
        run_sine(&mut chain, 0.1);
        assert_eq!(handles.controller.ids(), slot_ids(&order).as_slice());
        let mut sorted_before = before_ids.clone();
        let mut sorted_after = handles.controller.ids().to_vec();
        sorted_before.sort_by_key(|id| id.0);
        sorted_after.sort_by_key(|id| id.0);
        assert_eq!(sorted_before, sorted_after, "nothing inserted or removed");
        assert_eq!(handles.controller.latency_frames(), latency);
        // Back to the default order, and again a no-op for an unchanged order.
        handles.apply_order(&ChainOrder::default()).unwrap();
        handles.apply_order(&ChainOrder::default()).unwrap();
        run_sine(&mut chain, 0.1);
        assert_eq!(handles.controller.ids(), before_ids.as_slice());
    }

    #[test]
    fn a_reordered_chain_still_processes_audio() {
        let (mut chain, mut handles) = build(&AudioSettings::default());
        chain.prepare(&spec());
        handles.apply_order(&reversed_order()).unwrap();
        let (last, peak) = run_sine(&mut chain, 0.3);
        assert!(last.iter().all(|sample| sample.is_finite()));
        assert!(peak > TOLERANCE);
    }

    #[test]
    fn muting_silences_the_output_and_unmuting_restores_it() {
        let (mut chain, handles) = build(&AudioSettings::default());
        chain.prepare(&spec());
        let (_, audible) = run_sine(&mut chain, 0.3);
        assert!(audible > TOLERANCE);
        handles.set_muted(true);
        run_sine(&mut chain, 0.3);
        let (last, _) = run_sine(&mut chain, 0.3);
        assert!(last.iter().all(|sample| *sample == 0.0));
        handles.set_muted(false);
        run_sine(&mut chain, 0.3);
        let (_, back) = run_sine(&mut chain, 0.3);
        assert!(back > TOLERANCE);
    }

    #[test]
    fn the_visualiser_taps_see_the_input_and_the_muted_output() {
        let (mut chain, mut handles) = build(&AudioSettings::default());
        chain.prepare(&spec());
        handles.set_visualizer_enabled(true);
        handles.set_muted(true);
        run_sine(&mut chain, 0.3);
        let frame = handles.visual_frame();
        let loudest = |values: &[f32]| values.iter().fold(0.0_f32, |peak, v| peak.max(v.abs()));
        assert!(
            loudest(&frame.input.waveform.max) > 0.2,
            "the mic is visible"
        );
        assert!(
            loudest(&frame.output.waveform.min) < 0.2,
            "the output is quiet once the mute ramp is over"
        );
        handles.set_visualizer_enabled(false);
        run_sine(&mut chain, 0.3);
        assert!(handles.visual_frame().input.waveform.max.is_empty());
    }

    #[test]
    fn disabling_modules_inserts_nothing_and_removes_nothing() {
        let all_off: Vec<(String, ParamValue)> = MODULES
            .iter()
            .filter(|info| info.can_be_disabled)
            .map(|info| (format!("{}.enabled", info.id), ParamValue::Bool(false)))
            .collect();
        let changes: Vec<(&str, ParamValue)> = all_off
            .iter()
            .map(|(id, value)| (id.as_str(), value.clone()))
            .collect();
        let (mut chain, mut handles) = build(&settings_with(&changes));
        let before: Vec<ProcessorId> = handles.controller.ids().to_vec();
        assert_eq!(before.len(), slot_ids(&ChainOrder::default()).len());
        for info in MODULES.iter().filter(|info| info.can_be_disabled) {
            let enabled = position(&format!("{}.enabled", info.id));
            handles.apply(enabled, &ParamValue::Bool(true)).unwrap();
            handles.apply(enabled, &ParamValue::Bool(false)).unwrap();
        }
        run_sine(&mut chain, 0.1);
        assert_eq!(handles.controller.ids(), before);
        assert_eq!(
            handles.controller.latency_frames(),
            expected_latency(&settings_with(&changes))
        );
    }

    #[test]
    fn toggling_a_module_changes_only_its_bypass_state() {
        let (mut chain, mut handles) = build(&AudioSettings::default());
        let ids_before: Vec<ProcessorId> = handles.controller.ids().to_vec();
        let with_saturation = handles.controller.latency_frames();
        let enabled = position("saturation.enabled");
        handles.apply(enabled, &ParamValue::Bool(true)).unwrap();
        run_sine(&mut chain, 0.1);
        let saturator_on = handles.controller.latency_frames();
        handles.apply(enabled, &ParamValue::Bool(false)).unwrap();
        run_sine(&mut chain, 0.1);
        assert_eq!(handles.controller.ids(), ids_before);
        assert_eq!(handles.controller.latency_frames(), with_saturation);
        assert!(
            saturator_on > with_saturation,
            "saturation adds latency when on"
        );
    }

    /// Runs the chain until its latency reaches `target`, giving the model time to load.
    fn run_until_latency(chain: &mut ProcessorChain, handles: &ChainHandles, target: usize) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while handles.controller.latency_frames() != target {
            assert!(
                std::time::Instant::now() < deadline,
                "latency stuck at {}, wanted {target}",
                handles.controller.latency_frames()
            );
            run_sine(chain, 0.1);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn switching_the_denoise_engine_changes_the_chain_latency_and_back() {
        let (mut chain, mut handles) = build(&AudioSettings::default());
        let standard = handles.controller.latency_frames();
        let engine = position("denoise.engine");
        let high_quality =
            standard - fs_dsp::denoise::ALIGNED_LATENCY_FRAMES + fs_denoise_hq::LATENCY_FRAMES;

        handles
            .apply(engine, &ParamValue::Choice("high_quality".into()))
            .unwrap();
        run_until_latency(&mut chain, &handles, high_quality);

        handles
            .apply(engine, &ParamValue::Choice("standard".into()))
            .unwrap();
        run_until_latency(&mut chain, &handles, standard);
    }

    #[test]
    fn latency_is_the_sum_of_the_enabled_modules() {
        for changes in [
            Vec::new(),
            vec![("denoise.enabled", ParamValue::Bool(false))],
            vec![
                ("saturation.enabled", ParamValue::Bool(true)),
                ("limiter.enabled", ParamValue::Bool(false)),
            ],
        ] {
            let settings = settings_with(&changes);
            assert_eq!(
                idle_latency_frames(&settings),
                expected_latency(&settings),
                "{changes:?}"
            );
        }
    }

    #[test]
    fn parameters_stored_while_stopped_reach_a_new_chain() {
        let settings = settings_with(&[
            ("gate.threshold_db", ParamValue::Float(-52.5)),
            (
                "saturation.character",
                ParamValue::Choice("asymmetric".into()),
            ),
            ("eq.band4.kind", ParamValue::Choice("notch".into())),
            ("compressor.auto_makeup", ParamValue::Bool(true)),
            ("saturation.enabled", ParamValue::Bool(true)),
        ]);
        let (_chain, handles) = build(&settings);
        for id in [
            "gate.threshold_db",
            "saturation.character",
            "eq.band4.kind",
            "compressor.auto_makeup",
        ] {
            assert_eq!(
                handles.read(position(id)),
                Some(settings.chain[id].clone()),
                "{id}"
            );
        }
        assert!(
            handles.controller.latency_frames() > idle_latency_frames(&AudioSettings::default())
        );
    }

    #[test]
    fn input_gain_from_the_settings_is_applied() {
        let settings = settings_with(&[(INPUT_GAIN_PARAM_ID, ParamValue::Float(-20.0))]);
        let (mut chain, _handles) = build(&settings);
        let (_, quiet_peak) = run_sine(&mut chain, 0.5);
        let (mut reference, _handles) = build(&AudioSettings::default());
        let (_, reference_peak) = run_sine(&mut reference, 0.5);
        assert!(quiet_peak < reference_peak * 0.5);
    }

    #[test]
    fn the_default_chain_processes_audio_without_nan() {
        let (mut chain, _handles) = build(&AudioSettings::default());
        chain.prepare(&spec());
        let (last, peak) = run_sine(&mut chain, 0.3);
        assert!(last.iter().all(|sample| sample.is_finite()));
        assert!(peak > TOLERANCE, "the chain passes signal");
    }

    #[test]
    fn the_convolution_reverb_applies_a_loaded_impulse_response_in_the_chain() {
        use fs_voice_fx::effects::IrKernel;

        const DELAY_FRAMES: usize = 240;
        let settings = settings_with(&[
            ("fx_ir_reverb.enabled", ParamValue::Bool(true)),
            ("fx_ir_reverb.mix", ParamValue::Float(1.0)),
            // A single click would be eaten by a closed gate, and smeared and delayed by AEC3.
            ("gate.enabled", ParamValue::Bool(false)),
            ("denoise.enabled", ParamValue::Bool(false)),
            ("echo_cancel.enabled", ParamValue::Bool(false)),
        ]);
        let (mut chain, mut handles) = build(&settings);
        let mut response = vec![0.0; DELAY_FRAMES + 1];
        response[DELAY_FRAMES] = 1.0;
        handles.set_impulse_response(Some(
            IrKernel::build(&response, ENGINE_SAMPLE_RATE as f32).unwrap(),
        ));
        chain.prepare(&spec());
        let mut buffer = AudioBuffer::new(VOICE_CHAIN_CHANNELS, INITIAL_BLOCK_FRAMES);
        let mut peak_after_crossfade = 0.0_f32;
        for block in 0..40 {
            buffer.set_frames(INITIAL_BLOCK_FRAMES);
            buffer.clear();
            if block == 20 {
                // A single click, then silence: the reverb must repeat it DELAY_FRAMES later.
                buffer.channel_mut(0)[0] = 0.5;
            }
            chain.process(&mut buffer);
            if block == 20 {
                let out = buffer.channel(0);
                assert!(out[0].abs() < 1e-3, "the dry click is gone at mix 1");
                // The limiter's look-ahead sits after the reverb, so the click lands a little late.
                let (at, top) = out.iter().enumerate().fold((0, 0.0_f32), |best, (i, v)| {
                    if v.abs() > best.1 { (i, v.abs()) } else { best }
                });
                assert!(top > 0.3, "the click comes back");
                assert!((DELAY_FRAMES..DELAY_FRAMES + 200).contains(&at), "at {at}");
            }
            if block > 22 {
                peak_after_crossfade = peak_after_crossfade.max(
                    buffer
                        .channel(0)
                        .iter()
                        .fold(0.0_f32, |m, s| m.max(s.abs())),
                );
            }
        }
        assert!(peak_after_crossfade < 1e-3, "no tail after a unit response");
    }

    #[test]
    fn the_meters_expose_the_deesser_and_the_output_loudness() {
        let (mut chain, handles) = build(&AudioSettings::default());
        chain.prepare(&spec());
        let idle = handles.read_meters();
        assert_eq!(idle.momentary_lufs, SILENCE_FLOOR_LUFS);
        assert_eq!(idle.short_term_lufs, SILENCE_FLOOR_LUFS);
        assert_eq!(idle.deesser.gain_reduction_db, 0.0);
        run_sine(&mut chain, 0.3);
        let meters = handles.read_meters();
        assert!(meters.momentary_lufs > SILENCE_FLOOR_LUFS);
        assert!(meters.short_term_lufs > SILENCE_FLOOR_LUFS);
        assert!(meters.deesser.gain_reduction_db >= 0.0);
    }

    #[test]
    fn the_limiter_keeps_loud_input_at_or_under_its_ceiling() {
        let (mut chain, handles) = build(&AudioSettings::default());
        chain.prepare(&spec());
        let ceiling_db = handles
            .read(position("limiter.ceiling_db"))
            .and_then(|value| value.as_float())
            .unwrap();
        let ceiling = fs_dsp::gain::db_to_linear(ceiling_db);
        let (last, peak) = run_sine(&mut chain, LOUD_AMPLITUDE);
        assert!(last.iter().all(|sample| sample.is_finite()));
        assert!(
            peak <= ceiling + TOLERANCE * 0.01,
            "peak {peak} above {ceiling}"
        );
    }

    #[test]
    fn every_preset_chain_stays_finite_and_under_its_ceiling() {
        for id in crate::presets::list_presets() {
            let values = crate::presets::resolve(id, &registry().defaults()).unwrap();
            let settings = AudioSettings {
                chain: values.clone(),
                ..AudioSettings::default()
            };
            let (mut chain, _handles) = build(&settings);
            chain.prepare(&spec());
            let (last, peak) = run_sine(&mut chain, LOUD_AMPLITUDE);
            let ceiling = values["limiter.ceiling_db"].as_float().unwrap();
            assert!(last.iter().all(|sample| sample.is_finite()), "{id}");
            assert!(
                peak <= fs_dsp::gain::db_to_linear(ceiling) + 1e-5,
                "{id}: {peak}"
            );
        }
    }

    #[test]
    fn master_fx_switch_bypasses_all_fx_slots_and_restores_them_without_mutating_params() {
        let mut settings = settings_with(&[("fx_pitch.enabled", ParamValue::Bool(true))]);
        let (mut chain, mut handles) = build(&settings);
        let base_latency = idle_latency_frames(&AudioSettings::default());
        let pitch_latency = handles.controller.latency_frames();
        assert!(pitch_latency > base_latency, "fx_pitch adds 40 ms latency");

        handles.set_fx_enabled(false, &settings.chain).unwrap();
        run_sine(&mut chain, 0.1);
        assert_eq!(handles.controller.latency_frames(), base_latency);

        handles.set_fx_enabled(true, &settings.chain).unwrap();
        run_sine(&mut chain, 0.1);
        assert_eq!(handles.controller.latency_frames(), pitch_latency);

        settings.fx_enabled = false;
        let (_chain2, handles2) = build(&settings);
        assert_eq!(handles2.controller.latency_frames(), base_latency);
    }
}
