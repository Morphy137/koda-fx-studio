//! The voice chain's modules: their order, ids, and how each one is wired to the parameter table.
//!
//! **Adding a processor** takes three edits in this file: a [`ModuleInfo`] constant (stable
//! [`ProcessorId`] and string id), one `fn` that builds the processor and registers its parameters
//! (copy any of the functions below), and one line in [`assemble`] at the position the module
//! should have in the chain. Parameter ids, descriptors, defaults, ranges and the preset resolver
//! pick it up from there. A module that the user may reorder must also be listed in
//! [`crate::chain_order::REORDERABLE_MODULES`].

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fs_denoise_hq::{DenoiseEngine, DenoiseSelector, EngineControl};
use fs_dsp::biquad::BiquadFilterKind;
use fs_dsp::chain::ProcessorId;
use fs_dsp::compressor::{Compressor, CompressorParams};
use fs_dsp::deesser::{DeEsser, DeEsserParams};
use fs_dsp::denoise::DenoiserParams;
use fs_dsp::eq::{EQ_BAND_COUNT, EqBandSettings, ParametricEq};
use fs_dsp::gain::{GAIN_MAX_DB, GainProcessor};
use fs_dsp::gate::{NoiseGate, NoiseGateParams};
use fs_dsp::limiter::{Limiter, LimiterParams};
use fs_dsp::loudness::LoudnessReader;
use fs_dsp::param::FloatParam;
use fs_dsp::processor::Processor;
use fs_dsp::saturation::{Character, Saturator};
use fs_voice_fx::effects::{
    Bitcrusher, Delay, IrReverb, IrReverbControl, Radio, RadioParams, Reverb, RingModulator,
    Vocoder,
};
use fs_voice_fx::pitch::{AutoTune, PitchFormantShifter};

use crate::impulse_response::IR_CHOICE_IDS;
use crate::loudness_tap::{LOUDNESS_TAP_ID, LoudnessTap};
use crate::meters::MeterSources;
use crate::mute_stage::{MUTE_STAGE_ID, MuteHandle, MuteStage};
use crate::params::{ParamDescriptor, ParamTableBuilder, ParamTarget, ParamUnit, ParamValue};
use crate::settings::MIN_INPUT_GAIN_DB;
use crate::visual_tap::{INPUT_TAP_ID, OUTPUT_TAP_ID, TapReader, tap_pair};

/// Identity of a module in the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleInfo {
    /// Stable string id, also the prefix of the module's parameter ids.
    pub id: &'static str,
    /// Stable id of the processor inside the chain.
    pub processor_id: ProcessorId,
    /// Whether the module has an on/off switch (`<id>.enabled`). The gain stages do not.
    pub can_be_disabled: bool,
    /// Whether the user can reorder this module in the chain.
    pub is_reorderable: bool,
}

const fn module(
    id: &'static str,
    processor_id: u32,
    can_be_disabled: bool,
    is_reorderable: bool,
) -> ModuleInfo {
    ModuleInfo {
        id,
        processor_id: ProcessorId(processor_id),
        can_be_disabled,
        is_reorderable,
    }
}

pub const INPUT_GAIN: ModuleInfo = module("input_gain", 1, false, false);
pub const DENOISE: ModuleInfo = module("denoise", 2, true, true);
pub const GATE: ModuleInfo = module("gate", 3, true, true);
pub const EQ: ModuleInfo = module("eq", 4, true, true);
pub const COMPRESSOR: ModuleInfo = module("compressor", 5, true, true);
pub const SATURATION: ModuleInfo = module("saturation", 6, true, true);
/// The de-esser got the next free id: ids are stable and never renumbered, so its chain position
/// comes from [`MODULES`], not from the id.
pub const DEESSER: ModuleInfo = module("deesser", 9, true, true);
/// Auto-tune and the vocoder arrived after the first six FX and got the next free ids; their
/// chain position comes from [`FX_MODULES`], not from the id.
pub const FX_AUTOTUNE: ModuleInfo = module("fx_autotune", 20, true, false);
pub const FX_VOCODER: ModuleInfo = module("fx_vocoder", 21, true, false);
pub const FX_PITCH: ModuleInfo = module("fx_pitch", 14, true, false);
pub const FX_RINGMOD: ModuleInfo = module("fx_ringmod", 15, true, false);
pub const FX_BITCRUSHER: ModuleInfo = module("fx_bitcrusher", 16, true, false);
pub const FX_RADIO: ModuleInfo = module("fx_radio", 17, true, false);
pub const FX_DELAY: ModuleInfo = module("fx_delay", 18, true, false);
pub const FX_REVERB: ModuleInfo = module("fx_reverb", 19, true, false);
/// The convolution reverb arrived after the vocoder and got the next free id; its chain position
/// (right after the algorithmic reverb) comes from [`FX_MODULES`].
pub const FX_IR_REVERB: ModuleInfo = module("fx_ir_reverb", 22, true, false);
pub const LIMITER: ModuleInfo = module("limiter", 7, true, true);
pub const OUTPUT_GAIN: ModuleInfo = module("output_gain", 8, false, false);

/// Number of fixed voice-FX modules kept directly before [`LIMITER`].
pub const FX_COUNT: usize = 9;

/// Fixed voice-FX modules in exact processing order, always placed immediately before [`LIMITER`].
pub const FX_MODULES: [ModuleInfo; FX_COUNT] = [
    FX_AUTOTUNE,
    FX_PITCH,
    FX_VOCODER,
    FX_RINGMOD,
    FX_BITCRUSHER,
    FX_RADIO,
    FX_DELAY,
    FX_REVERB,
    FX_IR_REVERB,
];

/// Returns `true` when `module_id` names one of the voice-FX modules.
pub fn is_fx_module(module_id: &str) -> bool {
    FX_MODULES.iter().any(|info| info.id == module_id)
}

/// Returns `true` when `param_id` belongs to one of the voice-FX modules (`<fx_*>.<param>`).
pub fn is_fx_param(param_id: &str) -> bool {
    param_id.split('.').next().is_some_and(is_fx_module)
}

/// The modules in default chain order. The mute stage, the loudness tap and the visualiser taps
/// also sit in the chain (see [`crate::chain_order::slot_ids`]); they are not modules: no
/// parameters, no switch.
pub const MODULES: [ModuleInfo; 18] = [
    INPUT_GAIN,
    DENOISE,
    GATE,
    EQ,
    COMPRESSOR,
    DEESSER,
    SATURATION,
    FX_AUTOTUNE,
    FX_PITCH,
    FX_VOCODER,
    FX_RINGMOD,
    FX_BITCRUSHER,
    FX_RADIO,
    FX_DELAY,
    FX_REVERB,
    FX_IR_REVERB,
    LIMITER,
    OUTPUT_GAIN,
];

/// Identifier of the input gain stage.
pub const INPUT_GAIN_ID: ProcessorId = INPUT_GAIN.processor_id;

/// Id of the input gain parameter.
pub const INPUT_GAIN_PARAM_ID: &str = "input_gain.gain_db";
/// Id of the noise gate threshold, which "learn silence" overwrites on the audio thread.
pub const GATE_THRESHOLD_PARAM_ID: &str = "gate.threshold_db";

/// Lowest gain the UI offers on the gain stages (the DSP handle reaches down to silence).
const GAIN_UI_MIN_DB: f32 = MIN_INPUT_GAIN_DB;
const GAIN_STAGE_START_DB: f32 = 0.0;

/// Option ids of the equaliser band kinds, parallel to [`BiquadFilterKind::ALL`].
pub const EQ_KIND_IDS: [&str; 7] = [
    "low_pass",
    "high_pass",
    "band_pass",
    "notch",
    "peaking",
    "low_shelf",
    "high_shelf",
];

/// Option ids of the saturation characters, parallel to [`SATURATION_CHARACTERS`].
const SATURATION_CHARACTER_IDS: [&str; 2] = ["symmetric", "asymmetric"];
const SATURATION_CHARACTERS: [Character; 2] = [Character::Symmetric, Character::Asymmetric];

/// Option ids of the auto-tune keys (pitch classes, C = 0), in semitone order.
pub const AUTOTUNE_KEY_IDS: [&str; 12] = [
    "c", "c_sharp", "d", "d_sharp", "e", "f", "f_sharp", "g", "g_sharp", "a", "a_sharp", "b",
];

/// Option ids of the auto-tune scales, indexed by the DSP's `SCALE_*` constants.
pub const AUTOTUNE_SCALE_IDS: [&str; 5] = [
    "chromatic",
    "major",
    "natural_minor",
    "pentatonic_major",
    "pentatonic_minor",
];

/// Whole steps of the vocoder band count.
const VOCODER_BANDS_STEP: f32 = 1.0;

/// Everything [`assemble`] produces, index-aligned: `descriptors[i]` describes `targets[i]`.
pub(crate) struct Assembly {
    /// Processors in chain order.
    pub(crate) processors: Vec<(ProcessorId, Box<dyn Processor>)>,
    pub(crate) descriptors: Vec<ParamDescriptor>,
    pub(crate) targets: Vec<ParamTarget>,
    pub(crate) meters: MeterSources,
    pub(crate) controls: ChainControls,
}

/// Control-side ends of the chain's parameterless stages.
pub(crate) struct ChainControls {
    pub(crate) mute: MuteHandle,
    pub(crate) radio: RadioParams,
    pub(crate) ir_reverb: IrReverbControl,
    pub(crate) input_tap: TapReader,
    pub(crate) output_tap: TapReader,
}

/// Builds fresh processors with their DSP defaults, and the parameter table that controls them.
/// The processors come in the default slot order; the chain builder re-orders them.
pub(crate) fn assemble() -> Assembly {
    let mut assembler = Assembler::new();
    assembler.input_gain();
    let input_tap = assembler.visual_tap(INPUT_TAP_ID);
    let (denoiser, denoise_engine) = assembler.denoise();
    let gate = assembler.gate();
    assembler.eq();
    let compressor = assembler.compressor();
    let deesser = assembler.deesser();
    assembler.saturation();
    assembler.fx_autotune();
    assembler.fx_pitch();
    assembler.fx_vocoder();
    assembler.fx_ringmod();
    assembler.fx_bitcrusher();
    let radio = assembler.fx_radio();
    assembler.fx_delay();
    assembler.fx_reverb();
    let ir_reverb = assembler.fx_ir_reverb();
    let limiter = assembler.limiter();
    assembler.output_gain();
    let mute = assembler.mute_stage();
    let loudness = assembler.loudness_tap();
    let output_tap = assembler.visual_tap(OUTPUT_TAP_ID);
    let (descriptors, targets) = assembler.table.finish();
    Assembly {
        processors: assembler.processors,
        descriptors,
        targets,
        meters: MeterSources {
            gate,
            denoiser,
            denoise_engine,
            compressor,
            deesser,
            limiter,
            loudness,
        },
        controls: ChainControls {
            mute,
            radio,
            ir_reverb,
            input_tap,
            output_tap,
        },
    }
}

struct Assembler {
    table: ParamTableBuilder,
    processors: Vec<(ProcessorId, Box<dyn Processor>)>,
    current: ProcessorId,
}

impl Assembler {
    fn new() -> Self {
        Self {
            table: ParamTableBuilder::new(),
            processors: Vec::new(),
            current: ProcessorId(0),
        }
    }

    /// Opens a module: its on/off switch (if any) is its first parameter.
    fn begin(&mut self, info: &ModuleInfo) {
        self.table.module(info.id);
        self.current = info.processor_id;
        if info.can_be_disabled {
            self.table
                .enabled_with_default(info.processor_id, !is_fx_module(info.id));
        }
    }

    fn push(&mut self, processor: impl Processor + 'static) {
        self.processors.push((self.current, Box::new(processor)));
    }

    fn input_gain(&mut self) {
        self.begin(&INPUT_GAIN);
        let processor = GainProcessor::new(GAIN_STAGE_START_DB);
        self.gain_param(&processor);
        self.push(processor);
    }

    fn output_gain(&mut self) {
        self.begin(&OUTPUT_GAIN);
        let processor = GainProcessor::new(GAIN_STAGE_START_DB);
        self.gain_param(&processor);
        self.push(processor);
    }

    fn gain_param(&mut self, processor: &GainProcessor) {
        self.table.float_limited(
            "gain_db",
            ParamUnit::Db,
            &processor.gain_param(),
            GAIN_UI_MIN_DB,
            GAIN_MAX_DB,
        );
    }

    fn denoise(&mut self) -> (DenoiserParams, EngineControl) {
        self.begin(&DENOISE);
        let processor = DenoiseSelector::new();
        let params = processor.params();
        let control = processor.control();
        let (engine_get, engine_set) = (control.clone(), control.clone());
        self.table.choice(
            "engine",
            &DenoiseEngine::IDS,
            move || engine_get.requested().index(),
            move |option| {
                if let Some(engine) = DenoiseEngine::from_index(option) {
                    engine_set.request(engine);
                }
            },
        );
        self.table.float("mix", ParamUnit::Percent, &params.mix);
        self.table.float(
            "attenuation_limit_db",
            ParamUnit::Db,
            &params.attenuation_limit_db,
        );
        self.push(processor);
        (params, control)
    }

    fn gate(&mut self) -> NoiseGateParams {
        self.begin(&GATE);
        let processor = NoiseGate::new();
        let params = processor.params();
        self.table
            .float("threshold_db", ParamUnit::Db, &params.threshold_db);
        self.table
            .float("hysteresis_db", ParamUnit::Db, &params.hysteresis_db);
        self.table.float("ratio", ParamUnit::Ratio, &params.ratio);
        self.table
            .float("range_db", ParamUnit::Db, &params.range_db);
        self.table
            .float("attack_ms", ParamUnit::Ms, &params.attack_ms);
        self.table.float("hold_ms", ParamUnit::Ms, &params.hold_ms);
        self.table
            .float("release_ms", ParamUnit::Ms, &params.release_ms);
        self.push(processor);
        params
    }

    fn eq(&mut self) {
        self.begin(&EQ);
        let processor = ParametricEq::new();
        for (index, band) in processor.params().iter().enumerate() {
            self.table.group(Some(eq_band_group(index)));
            self.table.boolean("enabled", &band.enabled);
            let (kind_get, kind_set) = (band.kind.clone(), band.kind.clone());
            self.table.choice(
                "kind",
                &EQ_KIND_IDS,
                move || kind_index(kind_get.get()),
                move |option| {
                    if let Some(kind) = BiquadFilterKind::ALL.get(option) {
                        kind_set.set(*kind);
                    }
                },
            );
            self.table
                .float("frequency_hz", ParamUnit::Hz, &band.frequency_hz);
            self.table.float("gain_db", ParamUnit::Db, &band.gain_db);
            self.table.float("q", ParamUnit::Unitless, &band.q);
        }
        self.table.group(None);
        self.push(processor);
    }

    fn compressor(&mut self) -> CompressorParams {
        self.begin(&COMPRESSOR);
        let processor = Compressor::new();
        let params = processor.params();
        self.table
            .float("threshold_db", ParamUnit::Db, &params.threshold_db);
        self.table.float("ratio", ParamUnit::Ratio, &params.ratio);
        self.table.float("knee_db", ParamUnit::Db, &params.knee_db);
        self.table
            .float("attack_ms", ParamUnit::Ms, &params.attack_ms);
        self.table
            .float("release_ms", ParamUnit::Ms, &params.release_ms);
        self.table
            .float("makeup_db", ParamUnit::Db, &params.makeup_db);
        self.table.boolean("auto_makeup", &params.auto_makeup);
        self.table.float("mix", ParamUnit::Percent, &params.mix);
        self.push(processor);
        params
    }

    fn deesser(&mut self) -> DeEsserParams {
        self.begin(&DEESSER);
        let processor = DeEsser::new();
        let params = processor.params();
        self.table
            .float("frequency_hz", ParamUnit::Hz, &params.frequency_hz);
        self.table
            .float("threshold_db", ParamUnit::Db, &params.threshold_db);
        self.table.float("ratio", ParamUnit::Ratio, &params.ratio);
        self.table
            .float("range_db", ParamUnit::Db, &params.range_db);
        self.table
            .float("attack_ms", ParamUnit::Ms, &params.attack_ms);
        self.table
            .float("release_ms", ParamUnit::Ms, &params.release_ms);
        self.table.boolean("listen", &params.listen);
        self.push(processor);
        params
    }

    fn saturation(&mut self) {
        self.begin(&SATURATION);
        let processor = Saturator::new();
        let params = processor.params();
        self.table
            .float("drive_db", ParamUnit::Db, &params.drive_db);
        self.table.float("mix", ParamUnit::Percent, &params.mix);
        self.table
            .float("output_db", ParamUnit::Db, &params.output_db);
        let (character_get, character_set) = (params.character.clone(), params.character.clone());
        self.table.choice(
            "character",
            &SATURATION_CHARACTER_IDS,
            move || {
                SATURATION_CHARACTERS
                    .iter()
                    .position(|character| *character == character_get.get())
                    .unwrap_or_default()
            },
            move |option| {
                if let Some(character) = SATURATION_CHARACTERS.get(option) {
                    character_set.set(*character);
                }
            },
        );
        self.push(processor);
    }

    /// Appends the loudness tap: no parameters and no switch, so the table is untouched.
    fn loudness_tap(&mut self) -> LoudnessReader {
        let tap = LoudnessTap::new();
        let reader = tap.reader();
        self.processors.push((LOUDNESS_TAP_ID, Box::new(tap)));
        reader
    }

    /// Appends a visualiser tap: no parameters and no switch.
    fn visual_tap(&mut self, id: ProcessorId) -> TapReader {
        let (tap, reader) = tap_pair();
        self.processors.push((id, Box::new(tap)));
        reader
    }

    /// Appends the software mute stage: no parameters and no switch.
    fn mute_stage(&mut self) -> MuteHandle {
        let stage = MuteStage::new();
        let handle = stage.handle();
        self.processors.push((MUTE_STAGE_ID, Box::new(stage)));
        handle
    }

    fn limiter(&mut self) -> LimiterParams {
        self.begin(&LIMITER);
        let processor = Limiter::new();
        let params = processor.params();
        self.table
            .float("ceiling_db", ParamUnit::Db, &params.ceiling_db);
        self.table
            .float("release_ms", ParamUnit::Ms, &params.release_ms);
        self.push(processor);
        params
    }

    fn fx_autotune(&mut self) {
        self.begin(&FX_AUTOTUNE);
        let processor = AutoTune::new();
        let params = processor.params();
        self.index_choice("key", &AUTOTUNE_KEY_IDS, &params.key);
        self.index_choice("scale", &AUTOTUNE_SCALE_IDS, &params.scale);
        self.table
            .float("speed_ms", ParamUnit::Ms, &params.speed_ms);
        self.table
            .float("amount", ParamUnit::Percent, &params.amount);
        self.push(processor);
    }

    fn fx_vocoder(&mut self) {
        self.begin(&FX_VOCODER);
        let processor = Vocoder::new();
        let params = processor.params();
        self.table.float_stepped(
            "bands",
            ParamUnit::Unitless,
            &params.bands,
            VOCODER_BANDS_STEP,
        );
        self.table
            .float("carrier_hz", ParamUnit::Hz, &params.carrier_hz);
        self.table.float("noise", ParamUnit::Percent, &params.noise);
        self.table
            .float("release_ms", ParamUnit::Ms, &params.release_ms);
        self.table.float("mix", ParamUnit::Percent, &params.mix);
        self.push(processor);
    }

    /// A choice whose option `i` is the integer `i` of a [`FloatParam`] that counts from zero.
    fn index_choice(&mut self, name: &str, options: &'static [&'static str], param: &FloatParam) {
        let (read, write) = (param.clone(), param.clone());
        self.table.choice(
            name,
            options,
            move || read.get().round().max(0.0) as usize,
            move |option| write.set(option as f32),
        );
    }

    fn fx_pitch(&mut self) {
        self.begin(&FX_PITCH);
        let processor = PitchFormantShifter::new();
        let params = processor.params();
        self.table.float(
            "pitch_semitones",
            ParamUnit::Unitless,
            &params.pitch_semitones,
        );
        self.table.float(
            "formant_semitones",
            ParamUnit::Unitless,
            &params.formant_semitones,
        );
        self.push(processor);
    }

    fn fx_ringmod(&mut self) {
        self.begin(&FX_RINGMOD);
        let processor = RingModulator::new();
        let params = processor.params();
        self.table
            .float("carrier_hz", ParamUnit::Hz, &params.carrier_hz);
        self.table.float("mix", ParamUnit::Percent, &params.mix);
        self.push(processor);
    }

    fn fx_bitcrusher(&mut self) {
        self.begin(&FX_BITCRUSHER);
        let processor = Bitcrusher::new();
        let params = processor.params();
        self.table
            .float("bit_depth", ParamUnit::Unitless, &params.bit_depth);
        self.table
            .float("sample_rate_hz", ParamUnit::Hz, &params.sample_rate_hz);
        self.table.float("mix", ParamUnit::Percent, &params.mix);
        self.push(processor);
    }

    fn fx_radio(&mut self) -> RadioParams {
        self.begin(&FX_RADIO);
        let processor = Radio::new();
        let params = processor.params();
        self.table
            .float("low_cut_hz", ParamUnit::Hz, &params.low_cut_hz);
        self.table
            .float("high_cut_hz", ParamUnit::Hz, &params.high_cut_hz);
        self.table
            .float("drive_db", ParamUnit::Db, &params.drive_db);
        self.table
            .float("noise_level", ParamUnit::Percent, &params.noise_level);
        self.table
            .float("beep_level", ParamUnit::Percent, &params.beep_level);
        self.table.float("mix", ParamUnit::Percent, &params.mix);
        self.push(processor);
        params
    }

    fn fx_delay(&mut self) {
        self.begin(&FX_DELAY);
        let processor = Delay::new();
        let params = processor.params();
        self.table.float("time_ms", ParamUnit::Ms, &params.time_ms);
        self.table
            .float("feedback", ParamUnit::Percent, &params.feedback);
        self.table
            .float("damping_hz", ParamUnit::Hz, &params.damping_hz);
        self.table.boolean("ping_pong", &params.ping_pong);
        self.table.float("mix", ParamUnit::Percent, &params.mix);
        self.push(processor);
    }

    fn fx_reverb(&mut self) {
        self.begin(&FX_REVERB);
        let processor = Reverb::new();
        let params = processor.params();
        self.table.float("size", ParamUnit::Percent, &params.size);
        self.table
            .float("decay_time_s", ParamUnit::Unitless, &params.decay_time_s);
        self.table
            .float("damping", ParamUnit::Percent, &params.damping);
        self.table
            .float("pre_delay_ms", ParamUnit::Ms, &params.pre_delay_ms);
        self.table.float("mix", ParamUnit::Percent, &params.mix);
        self.push(processor);
    }

    fn fx_ir_reverb(&mut self) -> IrReverbControl {
        self.begin(&FX_IR_REVERB);
        let (processor, control) = IrReverb::with_control();
        let params = control.params();
        // The slot is applied by the service (it has to load the file); the table only stores it.
        let selected = Arc::new(AtomicUsize::new(0));
        let (selected_get, selected_set) = (Arc::clone(&selected), selected);
        self.table.choice(
            "ir",
            &IR_CHOICE_IDS,
            move || selected_get.load(Ordering::Relaxed),
            move |option| selected_set.store(option, Ordering::Relaxed),
        );
        self.table
            .float("pre_delay_ms", ParamUnit::Ms, &params.pre_delay_ms);
        self.table.float("mix", ParamUnit::Percent, &params.mix);
        self.push(processor);
        control
    }
}

fn kind_index(kind: BiquadFilterKind) -> usize {
    BiquadFilterKind::ALL
        .iter()
        .position(|candidate| *candidate == kind)
        .unwrap_or_default()
}

/// Group id of the equaliser band with the 0-based `index` (`band1` ... `band8`).
fn eq_band_group(index: usize) -> String {
    format!("band{}", index + 1)
}

/// Id of one parameter of an equaliser band (`eq.band3.gain_db`).
pub fn eq_param_id(index: usize, name: &str) -> String {
    format!("{}.{}.{name}", EQ.id, eq_band_group(index))
}

/// The equaliser bands described by `values` (a complete, sanitised parameter map), for drawing
/// the response curve. Anything missing or malformed reads as the DSP default.
pub(crate) fn eq_band_settings(
    values: &BTreeMap<String, ParamValue>,
) -> [EqBandSettings; EQ_BAND_COUNT] {
    let defaults = ParametricEq::new().settings();
    std::array::from_fn(|index| {
        let default = defaults[index];
        let float = |name: &str, fallback: f32| {
            values
                .get(&eq_param_id(index, name))
                .and_then(ParamValue::as_float)
                .unwrap_or(fallback)
        };
        let kind = values
            .get(&eq_param_id(index, "kind"))
            .and_then(ParamValue::as_choice)
            .and_then(|id| EQ_KIND_IDS.iter().position(|candidate| *candidate == id))
            .and_then(|position| BiquadFilterKind::ALL.get(position).copied())
            .unwrap_or(default.kind);
        EqBandSettings {
            enabled: values
                .get(&eq_param_id(index, "enabled"))
                .and_then(ParamValue::as_bool)
                .unwrap_or(default.enabled),
            kind,
            frequency_hz: float("frequency_hz", default.frequency_hz),
            gain_db: float("gain_db", default.gain_db),
            q: float("q", default.q),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain_order::{ChainOrder, slot_ids};

    #[test]
    fn processors_are_assembled_in_the_default_slot_order() {
        let assembly = assemble();
        let ids: Vec<ProcessorId> = assembly.processors.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, slot_ids(&ChainOrder::default()));
        let modules: Vec<ProcessorId> = ids
            .iter()
            .copied()
            .filter(|id| MODULES.iter().any(|info| info.processor_id == *id))
            .collect();
        let expected: Vec<ProcessorId> = MODULES.iter().map(|info| info.processor_id).collect();
        assert_eq!(modules, expected);
    }

    #[test]
    fn the_deesser_sits_after_the_compressor_and_before_the_saturator() {
        let position = |info: &ModuleInfo| MODULES.iter().position(|module| module == info);
        assert_eq!(
            position(&DEESSER),
            position(&COMPRESSOR).map(|index| index + 1)
        );
        assert_eq!(
            position(&SATURATION),
            position(&DEESSER).map(|index| index + 1)
        );
    }

    #[test]
    fn existing_processor_ids_are_stable() {
        let ids: Vec<u32> = [
            INPUT_GAIN,
            DENOISE,
            GATE,
            EQ,
            COMPRESSOR,
            SATURATION,
            LIMITER,
            OUTPUT_GAIN,
        ]
        .iter()
        .map(|info| info.processor_id.0)
        .collect();
        assert_eq!(ids, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(DEESSER.processor_id, ProcessorId(9));
        assert_eq!(LOUDNESS_TAP_ID, ProcessorId(10));
        assert_eq!(INPUT_TAP_ID, ProcessorId(11));
        assert_eq!(OUTPUT_TAP_ID, ProcessorId(12));
        assert_eq!(MUTE_STAGE_ID, ProcessorId(13));
        let fx_ids: Vec<u32> = FX_MODULES.iter().map(|info| info.processor_id.0).collect();
        assert_eq!(fx_ids, [20, 14, 21, 15, 16, 17, 18, 19, 22]);
        assert!(
            FX_MODULES
                .iter()
                .all(|info| !info.is_reorderable && info.can_be_disabled)
        );
        assert!(MODULES.iter().filter(|m| m.is_reorderable).count() == 7);
    }

    #[test]
    fn the_stages_around_the_modules_are_not_modules() {
        let assembly = assemble();
        assert_eq!(
            assembly.processors.last().map(|(id, _)| *id),
            Some(OUTPUT_TAP_ID)
        );
        for id in [LOUDNESS_TAP_ID, INPUT_TAP_ID, OUTPUT_TAP_ID, MUTE_STAGE_ID] {
            assert!(MODULES.iter().all(|info| info.processor_id != id));
        }
        assert!(assembly.descriptors.iter().all(|d| d.module != "loudness"));
    }

    #[test]
    fn module_ids_and_processor_ids_are_unique() {
        for (index, info) in MODULES.iter().enumerate() {
            for other in &MODULES[index + 1..] {
                assert_ne!(info.id, other.id);
                assert_ne!(info.processor_id, other.processor_id);
            }
        }
    }

    #[test]
    fn eq_kind_ids_follow_the_dsp_kinds() {
        assert_eq!(EQ_KIND_IDS.len(), BiquadFilterKind::ALL.len());
        for (id, kind) in EQ_KIND_IDS.iter().zip(BiquadFilterKind::ALL) {
            assert_eq!(*id, to_snake_case(&format!("{kind:?}")));
        }
    }

    #[test]
    fn saturation_character_ids_follow_the_dsp_characters() {
        assert_eq!(SATURATION_CHARACTER_IDS.len(), SATURATION_CHARACTERS.len());
        for (id, character) in SATURATION_CHARACTER_IDS.iter().zip(SATURATION_CHARACTERS) {
            assert_eq!(*id, to_snake_case(&format!("{character:?}")));
        }
    }

    #[test]
    fn autotune_choices_follow_the_dsp_scales_and_keys() {
        use fs_voice_fx::pitch::autotune::{SCALE_MAX, SCALE_PENTATONIC_MINOR};
        assert_eq!(AUTOTUNE_SCALE_IDS.len(), usize::from(SCALE_MAX) + 1);
        assert_eq!(
            AUTOTUNE_SCALE_IDS[usize::from(SCALE_PENTATONIC_MINOR)],
            "pentatonic_minor"
        );
        let params = AutoTune::new().params();
        assert_eq!(AUTOTUNE_KEY_IDS.len() as f32, params.key.max() + 1.0);
    }

    #[test]
    fn the_fx_block_is_autotune_first_and_the_new_modules_start_disabled() {
        let order: Vec<&str> = FX_MODULES.iter().map(|info| info.id).collect();
        assert_eq!(
            order,
            [
                "fx_autotune",
                "fx_pitch",
                "fx_vocoder",
                "fx_ringmod",
                "fx_bitcrusher",
                "fx_radio",
                "fx_delay",
                "fx_reverb",
                "fx_ir_reverb"
            ]
        );
        let assembly = assemble();
        for id in ["fx_autotune.enabled", "fx_vocoder.enabled"] {
            let descriptor = assembly.descriptors.iter().find(|d| d.id == id).unwrap();
            assert_eq!(descriptor.default, ParamValue::Bool(false), "{id}");
        }
    }

    fn to_snake_case(name: &str) -> String {
        let mut snake = String::new();
        for (index, character) in name.chars().enumerate() {
            if character.is_uppercase() && index > 0 {
                snake.push('_');
            }
            snake.extend(character.to_lowercase());
        }
        snake
    }

    /// Fundamental near `guess` by normalised autocorrelation of `signal`.
    fn fundamental(signal: &[f32], rate: f32, guess: f32) -> f32 {
        let lo = (rate / (guess * 1.2)) as usize;
        let hi = (rate / (guess / 1.2)) as usize;
        let correlation = |lag: usize| {
            let (mut xy, mut xx, mut yy) = (0.0_f64, 0.0_f64, 0.0_f64);
            for (a, b) in signal.iter().zip(&signal[lag..]) {
                xy += f64::from(*a) * f64::from(*b);
                xx += f64::from(*a).powi(2);
                yy += f64::from(*b).powi(2);
            }
            xy / (xx * yy).sqrt().max(1e-30)
        };
        let lag = (lo..=hi)
            .max_by(|&a, &b| correlation(a).total_cmp(&correlation(b)))
            .unwrap();
        let (a, b, c) = (correlation(lag - 1), correlation(lag), correlation(lag + 1));
        let offset = 0.5 * (a - c) / (a - 2.0 * b + c);
        rate / (lag as f32 + offset as f32)
    }

    /// The key and scale reach the DSP as strings through the same choice
    /// closures the service writes, and they change the notes it tunes to.
    #[test]
    fn autotune_key_and_scale_choices_change_the_tuned_note() {
        use fs_dsp::processor::{AudioBuffer, ProcessSpec};
        const RATE: f32 = 48_000.0;
        // 40 cents above C#4 (MIDI 61).
        let input_hz = 440.0 * ((61.4_f32 - 69.0) / 12.0).exp2();
        for (key, scale, expected_note) in [
            ("c", "chromatic", 61.0_f32),
            ("c", "major", 62.0),
            ("d", "major", 61.0),
            ("c", "pentatonic_minor", 60.0),
            ("a", "pentatonic_minor", 62.0),
        ] {
            let mut assembly = assemble();
            let write = |assembly: &Assembly, id: &str, value: ParamValue| {
                let position = assembly
                    .descriptors
                    .iter()
                    .position(|descriptor| descriptor.id == id)
                    .unwrap();
                let target = &assembly.targets[position];
                match (target, &value) {
                    (ParamTarget::Choice { options, set, .. }, ParamValue::Choice(option)) => {
                        set(options.iter().position(|o| o == option).unwrap());
                    }
                    (ParamTarget::Float(param), ParamValue::Float(number)) => param.set(*number),
                    _ => panic!("{id}: unexpected target"),
                }
                assert_eq!(target.read(), Some(value), "{id} did not reach the DSP");
            };
            write(
                &assembly,
                "fx_autotune.key",
                ParamValue::Choice(key.to_owned()),
            );
            write(
                &assembly,
                "fx_autotune.scale",
                ParamValue::Choice(scale.to_owned()),
            );
            write(&assembly, "fx_autotune.speed_ms", ParamValue::Float(0.0));
            write(&assembly, "fx_autotune.amount", ParamValue::Float(1.0));
            let (_, tuner) = assembly
                .processors
                .iter_mut()
                .find(|(id, _)| *id == FX_AUTOTUNE.processor_id)
                .unwrap();
            let spec = ProcessSpec {
                sample_rate: RATE,
                max_block_frames: 480,
                channels: 1,
            };
            tuner.prepare(&spec);
            let mut buffer = AudioBuffer::for_spec(&spec);
            let mut output = Vec::new();
            for block in 0..150 {
                for (i, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
                    let t = (block * 480 + i) as f32 / RATE;
                    let phase = std::f32::consts::TAU * input_hz * t;
                    *sample = 0.4 * phase.sin() + 0.2 * (2.0 * phase).sin();
                }
                tuner.process(&mut buffer);
                output.extend_from_slice(buffer.channel(0));
            }
            let expected_hz = 440.0 * ((expected_note - 69.0) / 12.0).exp2();
            let measured = fundamental(&output[48_000..60_000], RATE, expected_hz);
            let cents = 1_200.0 * (measured / expected_hz).log2();
            assert!(
                cents.abs() < 10.0,
                "key {key}, scale {scale}: {measured} Hz is {cents} cents from MIDI {expected_note}"
            );
        }
    }

    #[test]
    fn eq_settings_default_to_the_dsp_defaults_for_an_empty_map() {
        let bands = eq_band_settings(&BTreeMap::new());
        assert_eq!(bands, ParametricEq::new().settings());
    }
}
