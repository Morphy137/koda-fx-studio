//! Building the voice chain and the handles that control it while the engine runs.
//!
//! The chain is fixed: input gain, denoiser, noise gate, equaliser, compressor, de-esser,
//! saturator, limiter, output gain (see [`crate::modules`]), then the loudness tap that measures
//! the output. **Every module is always inserted**; "enabled"
//! only toggles the chain's click-free bypass flag. Modules are never inserted or removed while
//! the engine runs, because the denoiser's FFT library allocates lazily once per thread and that
//! warm-up must happen when the engine prepares the chain on the audio thread.

use fs_audio_engine::ENGINE_SAMPLE_RATE;
use fs_dsp::chain::{ChainController, ProcessorChain};
use fs_dsp::processor::{AudioBuffer, ProcessSpec, Processor};

use crate::error::ServiceError;
use crate::meters::{ChainMeters, MeterSources};
use crate::modules::assemble;
use crate::params::{ParamTarget, ParamValue};
use crate::registry::{ParamMap, registry};
use crate::settings::AudioSettings;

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
            (ParamTarget::Enabled(processor), ParamValue::Bool(enabled)) => {
                self.controller.set_bypassed(*processor, !*enabled)?;
            }
            _ => {}
        }
        Ok(())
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

    /// Reads every meter. Cheap: relaxed atomic loads only.
    pub(crate) fn read_meters(&self) -> ChainMeters {
        self.meters.read(self.controller.latency_frames())
    }
}

/// Builds the chain the engine will run, with every parameter initialised from `settings`.
pub fn build_default_chain(
    settings: &AudioSettings,
) -> Result<(ProcessorChain, ChainHandles), ServiceError> {
    let spec = ProcessSpec {
        sample_rate: ENGINE_SAMPLE_RATE as f32,
        max_block_frames: INITIAL_BLOCK_FRAMES,
        channels: VOICE_CHAIN_CHANNELS,
    };
    let (mut chain, mut controller) = ProcessorChain::new(spec);
    let assembly = assemble();
    for (index, (id, processor)) in assembly.processors.into_iter().enumerate() {
        controller.insert(id, index, processor)?;
    }
    let mut handles = ChainHandles {
        controller,
        targets: assembly.targets,
        meters: assembly.meters,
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
    use crate::loudness_tap::LOUDNESS_TAP_ID;
    use crate::modules::{INPUT_GAIN_PARAM_ID, MODULES, OUTPUT_GAIN, assemble as assemble_fresh};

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
            .zip(assembly.processors.iter_mut())
            .filter(|(info, _)| {
                !info.can_be_disabled
                    || settings.chain[&format!("{}.enabled", info.id)] == ParamValue::Bool(true)
            })
            .map(|(_, (_, processor))| {
                processor.prepare(&spec);
                processor.latency_frames()
            })
            .sum()
    }

    fn idle_latency_frames(settings: &AudioSettings) -> usize {
        let (_chain, handles) = build_default_chain(settings).unwrap();
        handles.controller.latency_frames()
    }

    #[test]
    fn the_chain_contains_every_module_in_order() {
        let (_chain, handles) = build_default_chain(&AudioSettings::default()).unwrap();
        let mut expected: Vec<ProcessorId> = MODULES.iter().map(|info| info.processor_id).collect();
        expected.push(LOUDNESS_TAP_ID);
        assert_eq!(handles.controller.ids(), expected);
        assert_eq!(MODULES.last(), Some(&OUTPUT_GAIN));
        assert_eq!(handles.controller.ids().last(), Some(&LOUDNESS_TAP_ID));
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
        let (mut chain, mut handles) = build_default_chain(&settings_with(&changes)).unwrap();
        let before: Vec<ProcessorId> = handles.controller.ids().to_vec();
        assert_eq!(before.len(), MODULES.len() + 1);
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
        let (mut chain, mut handles) = build_default_chain(&AudioSettings::default()).unwrap();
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
        let (_chain, handles) = build_default_chain(&settings).unwrap();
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
        let (mut chain, _handles) = build_default_chain(&settings).unwrap();
        let (_, quiet_peak) = run_sine(&mut chain, 0.5);
        let (mut reference, _handles) = build_default_chain(&AudioSettings::default()).unwrap();
        let (_, reference_peak) = run_sine(&mut reference, 0.5);
        assert!(quiet_peak < reference_peak * 0.5);
    }

    #[test]
    fn the_default_chain_processes_audio_without_nan() {
        let (mut chain, _handles) = build_default_chain(&AudioSettings::default()).unwrap();
        chain.prepare(&spec());
        let (last, peak) = run_sine(&mut chain, 0.3);
        assert!(last.iter().all(|sample| sample.is_finite()));
        assert!(peak > TOLERANCE, "the chain passes signal");
    }

    #[test]
    fn the_meters_expose_the_deesser_and_the_output_loudness() {
        let (mut chain, handles) = build_default_chain(&AudioSettings::default()).unwrap();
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
        let (mut chain, handles) = build_default_chain(&AudioSettings::default()).unwrap();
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
            let (mut chain, _handles) = build_default_chain(&settings).unwrap();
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
}
