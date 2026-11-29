//! Tuning note (2026-11-11): the first version of these presets sounded almost
//! alike on the K688 used as the reference. Measured speech on that microphone peaks around
//! -18 dBFS with an RMS near -34 dBFS, so compressor thresholds of -20 to
//! -26 dBFS were hardly ever crossed. Thresholds now sit at -30 to -38 dBFS and
//! the equaliser and saturation moves are deliberately bolder, so each preset
//! has a clearly different character. "radio" is a broadcast-announcer voice
//! (deep, dense, bright); the band-limited walkie-talkie effect belongs to the
//! voice effects of a later phase.
//! Factory presets (roadmap 2.10): named sets of parameter values, defined as data.
//!
//! A preset lists only the values that differ from the DSP defaults; resolving it starts from the
//! defaults, so every parameter has a defined value afterwards. The input gain is the one
//! exception: it calibrates the microphone, not the sound, so presets leave it untouched.
//!
//! **These are starting points** for a dynamic cardioid USB microphone used close to the mouth
//! (the Fifine K688 is the reference). They were chosen from typical voice-chain practice, not
//! tuned by ear: expect to adjust them while listening.
//!
//! The de-esser sits after the compressor (compression raises sibilance) and is switched on in the
//! presets that add compression makeup or presence on top: `podcast`, `radio` (strongest) and
//! `gaming` (mild, since the 3.8 kHz lift is small and listeners often use small headset drivers).
//! `natural` stays untouched and `warm` already rolls the highs off. All de-esser values are
//! untuned starting points; the `listen` switch is meant for finding the right frequency by ear.
//!
//! Echo cancellation (AEC3, first in the chain) is on wherever the voice is likely to go to a call
//! or a stream, where the far end or the game played on speakers (or leaking from open headphones)
//! would otherwise come back through the microphone: `natural` (the everyday default), `gaming`
//! (`high` strength: loud game audio, and a residual that slips past it would open the gate),
//! `radio` (streaming voice) and `warm`. It is off in `podcast`, a recording preset normally used
//! with closed headphones, where there is nothing to cancel and the cleanest path (no 9 ms of AEC3
//! latency, no 80 Hz high-pass of its own) is preferred. With nothing playing it removes nothing.
//!
//! Defaults worth remembering when reading the tables: the equaliser has eight bands, all enabled
//! and flat: band 1 is an 80 Hz high-pass, bands 2-7 are peaking bells at 150, 350, 800, 1800,
//! 3800 and 7000 Hz (Q 1) and band 8 is a high shelf at 10 kHz. Only the differences are listed.

use serde::Serialize;

use crate::error::ServiceError;
use crate::modules::{INPUT_GAIN_PARAM_ID, is_fx_param};
use crate::params::ParamValue;
use crate::registry::{ParamMap, registry};

/// Maximum noise reduction of the transparent presets, in dB. The compressors that follow the
/// denoiser add up to 3 dB of makeup, so a lower cap (it was 10 dB) left steady hiss audible.
const NATURAL_DENOISE_LIMIT_DB: f32 = 30.0;

/// Maximum noise reduction of the presets that compress harder (up to 10 dB of makeup after the
/// denoiser), in dB: residual hiss is raised by the makeup gain, so it must be cut deeper first.
const STRONG_DENOISE_LIMIT_DB: f32 = 40.0;

/// Preset applied on first start.
pub const DEFAULT_PRESET_ID: &str = "natural";

/// A value in the preset tables (const-friendly counterpart of [`ParamValue`]).
#[derive(Debug, Clone, Copy)]
enum Value {
    Float(f32),
    Bool(bool),
    Choice(&'static str),
}

impl Value {
    fn to_param_value(self) -> ParamValue {
        match self {
            Self::Float(value) => ParamValue::Float(value),
            Self::Bool(value) => ParamValue::Bool(value),
            Self::Choice(option) => ParamValue::Choice(option.to_owned()),
        }
    }
}

use Value::{Bool, Choice, Float};

/// One factory preset: an id and the values it changes from the defaults.
struct Preset {
    id: &'static str,
    values: &'static [(&'static str, Value)],
}

/// Parameters chain presets never overwrite (and user presets never store).
pub(crate) const PRESERVED_PARAMS: [&str; 1] = [INPUT_GAIN_PARAM_ID];

/// True when `id` belongs outside chain presets (`input_gain.gain_db` and all `fx_*` parameters).
pub(crate) fn is_preserved_param(id: &str) -> bool {
    PRESERVED_PARAMS.contains(&id) || is_fx_param(id)
}

/// Transparent: removes rumble and steady background noise, tames dynamics gently, adds nothing
/// else. 80 Hz high-pass, noise suppression (at most 30 dB of reduction), 2:1 compression, limiter at -1 dBFS.
const NATURAL: Preset = Preset {
    id: "natural",
    values: &[
        ("echo_cancel.enabled", Bool(true)),
        ("echo_cancel.strength", Choice("normal")),
        ("denoise.enabled", Bool(true)),
        (
            "denoise.attenuation_limit_db",
            Float(NATURAL_DENOISE_LIMIT_DB),
        ),
        ("gate.enabled", Bool(false)),
        ("eq.enabled", Bool(true)),
        ("compressor.enabled", Bool(true)),
        ("compressor.threshold_db", Float(-30.0)),
        ("compressor.ratio", Float(2.0)),
        ("compressor.knee_db", Float(8.0)),
        ("compressor.attack_ms", Float(15.0)),
        ("compressor.release_ms", Float(150.0)),
        ("compressor.makeup_db", Float(2.0)),
        ("deesser.enabled", Bool(false)),
        ("saturation.enabled", Bool(false)),
        ("limiter.enabled", Bool(true)),
        ("limiter.ceiling_db", Float(-1.0)),
    ],
};

/// Clear and controlled for long recordings: more low-mid control (the "boxy" proximity buildup of
/// a close dynamic microphone), a presence boost around 3.8 kHz, a touch of air, 3.5:1 compression
/// with makeup gain and a limiter at -1.5 dBFS that leaves headroom for lossy codecs.
const PODCAST: Preset = Preset {
    id: "podcast",
    values: &[
        ("echo_cancel.enabled", Bool(false)),
        ("denoise.enabled", Bool(true)),
        (
            "denoise.attenuation_limit_db",
            Float(STRONG_DENOISE_LIMIT_DB),
        ),
        ("gate.enabled", Bool(false)),
        ("eq.enabled", Bool(true)),
        ("eq.band1.frequency_hz", Float(90.0)),
        ("eq.band2.gain_db", Float(1.5)),
        ("eq.band3.gain_db", Float(-4.0)),
        ("eq.band3.q", Float(1.2)),
        ("eq.band6.gain_db", Float(5.0)),
        ("eq.band6.q", Float(0.9)),
        ("eq.band8.gain_db", Float(3.0)),
        ("compressor.enabled", Bool(true)),
        ("compressor.threshold_db", Float(-34.0)),
        ("compressor.ratio", Float(3.5)),
        ("compressor.knee_db", Float(6.0)),
        ("compressor.attack_ms", Float(10.0)),
        ("compressor.release_ms", Float(120.0)),
        ("compressor.makeup_db", Float(7.0)),
        ("deesser.enabled", Bool(true)),
        ("deesser.frequency_hz", Float(6_500.0)),
        ("deesser.threshold_db", Float(-40.0)),
        ("deesser.ratio", Float(3.0)),
        ("deesser.range_db", Float(8.0)),
        ("saturation.enabled", Bool(false)),
        ("limiter.enabled", Bool(true)),
        ("limiter.ceiling_db", Float(-1.5)),
    ],
};

/// The "broadcast voice": low-end warmth (low shelf at 180 Hz), a strong presence lift at 3.8 kHz,
/// heavy 6:1 compression with fast timing and a lot of makeup, light asymmetric saturation for
/// density, and a faster limiter release.
const RADIO: Preset = Preset {
    id: "radio",
    values: &[
        ("echo_cancel.enabled", Bool(true)),
        ("echo_cancel.strength", Choice("normal")),
        ("denoise.enabled", Bool(true)),
        (
            "denoise.attenuation_limit_db",
            Float(STRONG_DENOISE_LIMIT_DB),
        ),
        ("gate.enabled", Bool(false)),
        ("eq.enabled", Bool(true)),
        ("eq.band1.frequency_hz", Float(60.0)),
        ("eq.band2.kind", Choice("low_shelf")),
        ("eq.band2.frequency_hz", Float(160.0)),
        ("eq.band2.gain_db", Float(6.0)),
        ("eq.band2.q", Float(0.7)),
        ("eq.band3.gain_db", Float(-4.0)),
        ("eq.band6.gain_db", Float(5.0)),
        ("eq.band6.q", Float(0.9)),
        ("eq.band8.gain_db", Float(4.0)),
        ("compressor.enabled", Bool(true)),
        ("compressor.threshold_db", Float(-38.0)),
        ("compressor.ratio", Float(6.0)),
        ("compressor.knee_db", Float(4.0)),
        ("compressor.attack_ms", Float(3.0)),
        ("compressor.release_ms", Float(80.0)),
        ("compressor.makeup_db", Float(10.0)),
        ("deesser.enabled", Bool(true)),
        ("deesser.frequency_hz", Float(6_000.0)),
        ("deesser.threshold_db", Float(-42.0)),
        ("deesser.ratio", Float(4.0)),
        ("deesser.range_db", Float(10.0)),
        ("saturation.enabled", Bool(true)),
        ("saturation.drive_db", Float(8.0)),
        ("saturation.mix", Float(0.5)),
        ("saturation.character", Choice("asymmetric")),
        ("limiter.enabled", Bool(true)),
        ("limiter.ceiling_db", Float(-1.0)),
        ("limiter.release_ms", Float(60.0)),
    ],
};

/// For voice chat next to a mechanical keyboard and fans: unrestricted denoise plus a tight gate
/// (-42 dBFS threshold, fast attack, 120 ms hold), a higher 100 Hz high-pass, a little more
/// intelligibility at 3.8 kHz with less harshness at 7 kHz, and moderate 3:1 compression.
const GAMING: Preset = Preset {
    id: "gaming",
    values: &[
        ("echo_cancel.enabled", Bool(true)),
        ("echo_cancel.strength", Choice("normal")),
        ("denoise.enabled", Bool(true)),
        ("denoise.attenuation_limit_db", Float(100.0)),
        ("gate.enabled", Bool(true)),
        ("gate.threshold_db", Float(-42.0)),
        ("gate.hysteresis_db", Float(5.0)),
        ("gate.attack_ms", Float(1.0)),
        ("gate.hold_ms", Float(120.0)),
        ("gate.release_ms", Float(150.0)),
        ("eq.enabled", Bool(true)),
        ("eq.band1.frequency_hz", Float(100.0)),
        ("eq.band3.gain_db", Float(-2.0)),
        ("eq.band6.gain_db", Float(2.0)),
        ("eq.band7.gain_db", Float(-2.0)),
        ("compressor.enabled", Bool(true)),
        ("compressor.threshold_db", Float(-20.0)),
        ("compressor.ratio", Float(3.0)),
        ("compressor.knee_db", Float(6.0)),
        ("compressor.attack_ms", Float(8.0)),
        ("compressor.release_ms", Float(100.0)),
        ("compressor.makeup_db", Float(3.0)),
        ("deesser.enabled", Bool(true)),
        ("deesser.frequency_hz", Float(7_000.0)),
        ("deesser.threshold_db", Float(-30.0)),
        ("deesser.ratio", Float(3.0)),
        ("deesser.range_db", Float(6.0)),
        ("saturation.enabled", Bool(false)),
        ("limiter.enabled", Bool(true)),
        ("limiter.ceiling_db", Float(-1.5)),
        ("limiter.release_ms", Float(60.0)),
    ],
};

/// A rounder, softer voice: low shelf at 180 Hz (+3 dB), a little less mud at 350 Hz, gently
/// reduced highs (-2 dB at 7 kHz, -3 dB high shelf at 8 kHz), 2.5:1 compression with a slow
/// attack, and low-drive asymmetric saturation for warmth.
const WARM: Preset = Preset {
    id: "warm",
    values: &[
        ("echo_cancel.enabled", Bool(true)),
        ("echo_cancel.strength", Choice("normal")),
        ("denoise.enabled", Bool(true)),
        (
            "denoise.attenuation_limit_db",
            Float(NATURAL_DENOISE_LIMIT_DB),
        ),
        ("gate.enabled", Bool(false)),
        ("eq.enabled", Bool(true)),
        ("eq.band1.frequency_hz", Float(60.0)),
        ("eq.band2.kind", Choice("low_shelf")),
        ("eq.band2.frequency_hz", Float(200.0)),
        ("eq.band2.gain_db", Float(5.0)),
        ("eq.band2.q", Float(0.7)),
        ("eq.band4.gain_db", Float(1.0)),
        ("eq.band6.gain_db", Float(-2.0)),
        ("eq.band7.gain_db", Float(-3.0)),
        ("eq.band8.frequency_hz", Float(6_000.0)),
        ("eq.band8.gain_db", Float(-6.0)),
        ("compressor.enabled", Bool(true)),
        ("compressor.threshold_db", Float(-30.0)),
        ("compressor.ratio", Float(2.5)),
        ("compressor.knee_db", Float(10.0)),
        ("compressor.attack_ms", Float(20.0)),
        ("compressor.release_ms", Float(180.0)),
        ("compressor.makeup_db", Float(3.0)),
        ("deesser.enabled", Bool(false)),
        ("saturation.enabled", Bool(true)),
        ("saturation.drive_db", Float(6.0)),
        ("saturation.mix", Float(0.5)),
        ("saturation.character", Choice("asymmetric")),
        ("limiter.enabled", Bool(true)),
        ("limiter.ceiling_db", Float(-1.0)),
    ],
};

/// Every factory preset, in the order the UI lists them.
const PRESETS: [Preset; 5] = [NATURAL, PODCAST, RADIO, GAMING, WARM];

/// Whether a preset ships with the application or was saved by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetKind {
    Factory,
    User,
}

/// A preset in the list the UI shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PresetEntry {
    /// A factory id (`natural`) or a user id (`user:my-voice`).
    pub id: String,
    pub kind: PresetKind,
    /// The display name of a user preset or of a renamed built-in; `None` for built-ins still
    /// named by their id, which the UI localises.
    pub name: Option<String>,
    /// True for a built-in the user has saved over (its values and maybe its name differ from the
    /// factory ones); always false for user presets.
    pub overridden: bool,
}

/// The factory presets as list entries, in display order.
pub fn factory_entries() -> Vec<PresetEntry> {
    PRESETS
        .iter()
        .map(|preset| PresetEntry {
            id: preset.id.to_owned(),
            kind: PresetKind::Factory,
            name: None,
            overridden: false,
        })
        .collect()
}

/// The ids of the factory presets, in display order. Names are localised by the UI.
pub fn list_presets() -> Vec<&'static str> {
    PRESETS.iter().map(|preset| preset.id).collect()
}

/// True if `id` names a factory preset.
pub fn is_preset(id: &str) -> bool {
    PRESETS.iter().any(|preset| preset.id == id)
}

/// The complete parameter map the preset `id` produces when applied on top of `current`.
///
/// Starts from the DSP defaults, keeps every preserved parameter (`input_gain` and `fx_*`) from
/// `current`, then writes the preset's values (clamped into range).
pub(crate) fn resolve(id: &str, current: &ParamMap) -> Result<ParamMap, ServiceError> {
    let preset = PRESETS
        .iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| ServiceError::UnknownPreset(id.to_owned()))?;
    let registry = registry();
    let mut values = registry.defaults();
    let sanitized_current = registry.sanitize(current);
    for (param_id, value) in &sanitized_current {
        if is_preserved_param(param_id) {
            values.insert(param_id.clone(), value.clone());
        }
    }
    for (param_id, value) in preset.values {
        if is_preserved_param(param_id) {
            continue;
        }
        let (_, coerced) = registry.validate(param_id, &value.to_param_value())?;
        values.insert((*param_id).to_owned(), coerced);
    }
    Ok(registry.sanitize(&values))
}

/// The complete parameter map a user preset produces when applied on top of `current`: the
/// defaults, preserved parameters (`input_gain` and `fx_*`) of `current`, then the preset's
/// values. Unknown ids and invalid values are ignored, floats are clamped. Like [`resolve`], but
/// forgiving.
pub(crate) fn resolve_user(values: &ParamMap, current: &ParamMap) -> ParamMap {
    let registry = registry();
    let mut resolved = registry.defaults();
    let sanitized_current = registry.sanitize(current);
    for (param_id, value) in &sanitized_current {
        if is_preserved_param(param_id) {
            resolved.insert(param_id.clone(), value.clone());
        }
    }
    for (id, value) in values {
        if is_preserved_param(id) {
            continue;
        }
        if let Ok((_, coerced)) = registry.validate(id, value) {
            resolved.insert(id.clone(), coerced);
        }
    }
    registry.sanitize(&resolved)
}

/// Returns `true` when every chain-preset parameter (ignoring preserved `input_gain` and `fx_*`
/// parameters) in `current` matches `expected`.
pub fn preset_matches(expected: &ParamMap, current: &ParamMap) -> bool {
    registry().descriptors().iter().all(|descriptor| {
        if is_preserved_param(&descriptor.id) {
            return true;
        }
        expected.get(&descriptor.id) == current.get(&descriptor.id)
    })
}

/// The settings a fresh installation starts with: the default preset on a default chain.
pub(crate) fn initial_values() -> ParamMap {
    let defaults = registry().defaults();
    resolve(DEFAULT_PRESET_ID, &defaults).expect("the default preset is defined")
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn all_resolved() -> Vec<(&'static str, ParamMap)> {
        let defaults = registry().defaults();
        list_presets()
            .into_iter()
            .map(|id| (id, resolve(id, &defaults).unwrap()))
            .collect()
    }

    #[test]
    fn there_are_five_unique_presets_with_the_documented_ids() {
        let ids = list_presets();
        assert_eq!(ids, ["natural", "podcast", "radio", "gaming", "warm"]);
        let unique: HashSet<_> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len());
        assert!(is_preset(DEFAULT_PRESET_ID));
        assert!(!is_preset("nonexistent"));
    }

    #[test]
    fn every_preset_value_names_an_existing_parameter_and_is_in_range() {
        for preset in &PRESETS {
            for (param_id, value) in preset.values {
                let value = value.to_param_value();
                let (_, coerced) = registry()
                    .validate(param_id, &value)
                    .unwrap_or_else(|error| panic!("{}: {param_id}: {error}", preset.id));
                assert_eq!(coerced, value, "{}: {param_id} is out of range", preset.id);
            }
        }
    }

    #[test]
    fn no_preset_lists_a_parameter_twice() {
        for preset in &PRESETS {
            let ids: HashSet<_> = preset.values.iter().map(|(id, _)| *id).collect();
            assert_eq!(ids.len(), preset.values.len(), "{}", preset.id);
        }
    }

    #[test]
    fn resolved_presets_are_complete_and_valid() {
        for (id, values) in all_resolved() {
            assert_eq!(values.len(), registry().descriptors().len(), "{id}");
            assert_eq!(registry().sanitize(&values), values, "{id}");
        }
    }

    #[test]
    fn presets_differ_from_each_other() {
        let resolved = all_resolved();
        for (index, (id, values)) in resolved.iter().enumerate() {
            for (other_id, other_values) in &resolved[index + 1..] {
                assert_ne!(values, other_values, "{id} equals {other_id}");
            }
        }
    }

    #[test]
    fn presets_keep_the_input_gain_but_set_the_rest() {
        let mut current = registry().defaults();
        current.insert(INPUT_GAIN_PARAM_ID.to_owned(), ParamValue::Float(7.0));
        current.insert("limiter.ceiling_db".to_owned(), ParamValue::Float(-9.0));
        let resolved = resolve("natural", &current).unwrap();
        assert_eq!(resolved[INPUT_GAIN_PARAM_ID], ParamValue::Float(7.0));
        assert_eq!(resolved["limiter.ceiling_db"], ParamValue::Float(-1.0));
    }

    #[test]
    fn the_limiter_is_always_on_in_every_preset() {
        for (id, values) in all_resolved() {
            assert_eq!(values["limiter.enabled"], ParamValue::Bool(true), "{id}");
        }
    }

    #[test]
    fn natural_matches_the_documented_intent() {
        let values = initial_values();
        assert_eq!(values["eq.band1.enabled"], ParamValue::Bool(true));
        assert_eq!(
            values["eq.band1.kind"],
            ParamValue::Choice("high_pass".into())
        );
        assert_eq!(values["eq.band1.frequency_hz"], ParamValue::Float(80.0));
        assert_eq!(values["compressor.ratio"], ParamValue::Float(2.0));
        assert_eq!(values["limiter.ceiling_db"], ParamValue::Float(-1.0));
        assert_eq!(values["saturation.enabled"], ParamValue::Bool(false));
        assert_eq!(values["deesser.enabled"], ParamValue::Bool(false));
    }

    #[test]
    fn every_preset_suppresses_noise_deeper_than_its_compressor_makeup() {
        for (id, values) in all_resolved() {
            assert_eq!(values["denoise.enabled"], ParamValue::Bool(true), "{id}");
            let (ParamValue::Float(limit), ParamValue::Float(makeup)) = (
                &values["denoise.attenuation_limit_db"],
                &values["compressor.makeup_db"],
            ) else {
                panic!("{id}: denoise limit and makeup must be floats");
            };
            assert!(*limit >= NATURAL_DENOISE_LIMIT_DB, "{id}: limit {limit}");
            assert!(
                *limit >= 2.0 * makeup,
                "{id}: limit {limit} vs makeup {makeup}"
            );
        }
    }

    #[test]
    fn echo_cancellation_is_on_where_calls_and_streams_happen() {
        for (id, values) in all_resolved() {
            let enabled = values.get("echo_cancel.enabled") == Some(&ParamValue::Bool(true));
            assert_eq!(enabled, id != "podcast", "{id}");
        }
        let gaming = resolve("gaming", &registry().defaults()).expect("gaming");
        assert_eq!(
            gaming.get("echo_cancel.strength"),
            Some(&ParamValue::Choice("normal".to_owned()))
        );
    }

    #[test]
    fn user_presets_saved_before_echo_cancellation_get_the_default() {
        let mut old = registry().defaults();
        old.remove("echo_cancel.enabled");
        old.remove("echo_cancel.strength");
        let resolved = resolve_user(&old, &registry().defaults());
        assert_eq!(
            resolved.get("echo_cancel.enabled"),
            Some(&ParamValue::Bool(true))
        );
        assert_eq!(
            resolved.get("echo_cancel.strength"),
            Some(&ParamValue::Choice("normal".to_owned()))
        );
    }

    #[test]
    fn the_gaming_preset_has_unrestricted_denoise_and_a_gate() {
        let values = resolve("gaming", &registry().defaults()).unwrap();
        assert_eq!(
            values["denoise.attenuation_limit_db"],
            ParamValue::Float(100.0)
        );
        assert_eq!(values["gate.enabled"], ParamValue::Bool(true));
    }

    #[test]
    fn the_deesser_is_on_where_compression_and_presence_raise_sibilance() {
        let on: Vec<_> = all_resolved()
            .into_iter()
            .filter(|(_, values)| values["deesser.enabled"] == ParamValue::Bool(true))
            .map(|(id, _)| id)
            .collect();
        assert_eq!(on, ["podcast", "radio", "gaming"]);
    }

    #[test]
    fn presets_never_leave_the_deesser_in_listen_mode() {
        for (id, values) in all_resolved() {
            assert_eq!(values["deesser.listen"], ParamValue::Bool(false), "{id}");
        }
    }

    #[test]
    fn user_presets_resolve_like_factory_ones_but_forgivingly() {
        let mut current = registry().defaults();
        current.insert(INPUT_GAIN_PARAM_ID.to_owned(), ParamValue::Float(7.0));
        let mut stored = ParamMap::new();
        stored.insert(INPUT_GAIN_PARAM_ID.to_owned(), ParamValue::Float(-20.0));
        stored.insert("compressor.ratio".to_owned(), ParamValue::Float(1.0e9));
        stored.insert("gate.hold_ms".to_owned(), ParamValue::Bool(true));
        stored.insert("bogus.id".to_owned(), ParamValue::Float(1.0));
        let resolved = resolve_user(&stored, &current);
        assert_eq!(resolved.len(), registry().descriptors().len());
        assert_eq!(resolved[INPUT_GAIN_PARAM_ID], ParamValue::Float(7.0));
        let ratio = &registry().descriptors()[registry().position("compressor.ratio").unwrap()];
        assert_eq!(resolved["compressor.ratio"], ParamValue::Float(ratio.max));
        assert_eq!(
            resolved["gate.hold_ms"],
            registry().defaults()["gate.hold_ms"]
        );
        assert!(!resolved.contains_key("bogus.id"));
    }

    #[test]
    fn the_factory_entries_list_every_preset_without_names() {
        let entries = factory_entries();
        let ids: Vec<&str> = entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, list_presets());
        assert!(
            entries
                .iter()
                .all(|entry| entry.kind == PresetKind::Factory && entry.name.is_none())
        );
        let json = serde_json::to_value(&entries[0]).unwrap();
        assert_eq!(json["kind"], "factory");
    }

    #[test]
    fn unknown_preset_has_a_stable_error_code() {
        let error = resolve("nope", &registry().defaults()).unwrap_err();
        assert_eq!(error.code(), "audio.unknown_preset");
    }

    #[test]
    fn chain_presets_preserve_fx_params_and_match_regardless_of_fx_changes() {
        let mut current = registry().defaults();
        current.insert("fx_pitch.enabled".to_owned(), ParamValue::Bool(true));
        current.insert(
            "fx_pitch.pitch_semitones".to_owned(),
            ParamValue::Float(5.0),
        );
        current.insert("fx_radio.mix".to_owned(), ParamValue::Float(0.42));

        let podcast = resolve("podcast", &current).unwrap();
        assert_eq!(podcast["fx_pitch.enabled"], ParamValue::Bool(true));
        assert_eq!(podcast["fx_pitch.pitch_semitones"], ParamValue::Float(5.0));
        assert_eq!(podcast["fx_radio.mix"], ParamValue::Float(0.42));

        let baseline = resolve("podcast", &registry().defaults()).unwrap();
        assert!(preset_matches(&baseline, &podcast));

        let mut tweaked_fx = baseline.clone();
        tweaked_fx.insert("fx_reverb.enabled".to_owned(), ParamValue::Bool(true));
        tweaked_fx.insert("fx_reverb.mix".to_owned(), ParamValue::Float(0.8));
        assert!(preset_matches(&baseline, &tweaked_fx));

        let mut tweaked_voice = tweaked_fx.clone();
        tweaked_voice.insert("gate.enabled".to_owned(), ParamValue::Bool(true));
        assert!(!preset_matches(&baseline, &tweaked_voice));
    }

    #[test]
    fn every_chain_preset_leaves_the_autotune_and_vocoder_params_untouched() {
        let mut current = registry().defaults();
        let touched = [
            ("fx_autotune.enabled", ParamValue::Bool(true)),
            ("fx_autotune.key", ParamValue::Choice("d".to_owned())),
            (
                "fx_autotune.scale",
                ParamValue::Choice("natural_minor".to_owned()),
            ),
            ("fx_autotune.speed_ms", ParamValue::Float(120.0)),
            ("fx_vocoder.enabled", ParamValue::Bool(true)),
            ("fx_vocoder.bands", ParamValue::Float(30.0)),
            ("fx_vocoder.carrier_hz", ParamValue::Float(200.0)),
            ("fx_vocoder.mix", ParamValue::Float(0.5)),
        ];
        for (id, value) in &touched {
            current.insert((*id).to_owned(), value.clone());
        }
        for preset in list_presets() {
            let resolved = resolve(preset, &current).unwrap();
            for (id, value) in &touched {
                assert_eq!(&resolved[*id], value, "{preset}: {id}");
            }
        }
    }
}
