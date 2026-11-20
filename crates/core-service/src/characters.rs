//! Factory voice-character presets, an independent preset domain that controls only `fx_*`
//! parameters without touching the user's voice chain or input gain.

use serde::Serialize;

use crate::error::ServiceError;
use crate::modules::is_fx_param;
use crate::params::ParamValue;
use crate::presets::PresetKind;
use crate::registry::{ParamMap, registry};

#[derive(Clone, Copy)]
enum Val {
    Float(f32),
    Bool(bool),
    /// The id of one of a choice parameter's options.
    Choice(&'static str),
}

impl From<Val> for ParamValue {
    fn from(value: Val) -> Self {
        match value {
            Val::Float(v) => Self::Float(v),
            Val::Bool(v) => Self::Bool(v),
            Val::Choice(id) => Self::Choice(id.to_owned()),
        }
    }
}

struct CharacterPreset {
    id: &'static str,
    overrides: &'static [(&'static str, Val)],
}

/// Exact character ids in UI display order.
pub const CHARACTER_IDS: [&str; 15] = [
    "none",
    "high",
    "deep",
    "chipmunk",
    "giant",
    "demon",
    "alien",
    "ghost",
    "robot",
    "child",
    "elder",
    "radio",
    "megaphone",
    "synth",
    "tuned",
];

const CHARACTERS: [CharacterPreset; 15] = [
    CharacterPreset {
        id: "none",
        overrides: &[],
    },
    CharacterPreset {
        id: "high",
        overrides: &[
            ("fx_pitch.enabled", Val::Bool(true)),
            ("fx_pitch.pitch_semitones", Val::Float(5.0)),
            ("fx_pitch.formant_semitones", Val::Float(2.5)),
        ],
    },
    CharacterPreset {
        id: "deep",
        overrides: &[
            ("fx_pitch.enabled", Val::Bool(true)),
            ("fx_pitch.pitch_semitones", Val::Float(-5.0)),
            ("fx_pitch.formant_semitones", Val::Float(-2.5)),
        ],
    },
    CharacterPreset {
        id: "chipmunk",
        overrides: &[
            ("fx_pitch.enabled", Val::Bool(true)),
            ("fx_pitch.pitch_semitones", Val::Float(12.0)),
            ("fx_pitch.formant_semitones", Val::Float(9.0)),
        ],
    },
    CharacterPreset {
        id: "giant",
        overrides: &[
            ("fx_pitch.enabled", Val::Bool(true)),
            ("fx_pitch.pitch_semitones", Val::Float(-5.0)),
            ("fx_pitch.formant_semitones", Val::Float(-9.0)),
            ("fx_reverb.enabled", Val::Bool(true)),
            ("fx_reverb.size", Val::Float(0.85)),
            ("fx_reverb.decay_time_s", Val::Float(2.0)),
            ("fx_reverb.damping", Val::Float(0.6)),
            ("fx_reverb.pre_delay_ms", Val::Float(45.0)),
            ("fx_reverb.mix", Val::Float(0.25)),
        ],
    },
    CharacterPreset {
        id: "demon",
        overrides: &[
            ("fx_pitch.enabled", Val::Bool(true)),
            ("fx_pitch.pitch_semitones", Val::Float(-12.0)),
            ("fx_pitch.formant_semitones", Val::Float(-6.0)),
            ("fx_ringmod.enabled", Val::Bool(true)),
            ("fx_ringmod.carrier_hz", Val::Float(30.0)),
            ("fx_ringmod.mix", Val::Float(0.25)),
            ("fx_reverb.enabled", Val::Bool(true)),
            ("fx_reverb.size", Val::Float(0.9)),
            ("fx_reverb.decay_time_s", Val::Float(2.5)),
            ("fx_reverb.damping", Val::Float(0.85)),
            ("fx_reverb.pre_delay_ms", Val::Float(15.0)),
            ("fx_reverb.mix", Val::Float(0.3)),
        ],
    },
    CharacterPreset {
        id: "alien",
        overrides: &[
            ("fx_pitch.enabled", Val::Bool(true)),
            ("fx_pitch.pitch_semitones", Val::Float(2.5)),
            ("fx_pitch.formant_semitones", Val::Float(-5.0)),
            ("fx_ringmod.enabled", Val::Bool(true)),
            ("fx_ringmod.carrier_hz", Val::Float(135.0)),
            ("fx_ringmod.mix", Val::Float(0.55)),
            ("fx_delay.enabled", Val::Bool(true)),
            ("fx_delay.time_ms", Val::Float(90.0)),
            ("fx_delay.feedback", Val::Float(0.45)),
            ("fx_delay.damping_hz", Val::Float(6500.0)),
            ("fx_delay.ping_pong", Val::Bool(true)),
            ("fx_delay.mix", Val::Float(0.25)),
        ],
    },
    CharacterPreset {
        id: "ghost",
        overrides: &[
            ("fx_pitch.enabled", Val::Bool(true)),
            ("fx_pitch.pitch_semitones", Val::Float(0.0)),
            ("fx_pitch.formant_semitones", Val::Float(3.0)),
            // A whisper layer: the vocoder with a pure noise carrier.
            ("fx_vocoder.enabled", Val::Bool(true)),
            ("fx_vocoder.noise", Val::Float(1.0)),
            ("fx_vocoder.mix", Val::Float(0.5)),
            // A slow amplitude waver.
            ("fx_ringmod.enabled", Val::Bool(true)),
            ("fx_ringmod.carrier_hz", Val::Float(10.0)),
            ("fx_ringmod.mix", Val::Float(0.2)),
            ("fx_reverb.enabled", Val::Bool(true)),
            ("fx_reverb.size", Val::Float(0.95)),
            ("fx_reverb.decay_time_s", Val::Float(5.0)),
            ("fx_reverb.damping", Val::Float(0.3)),
            ("fx_reverb.pre_delay_ms", Val::Float(90.0)),
            ("fx_reverb.mix", Val::Float(0.45)),
        ],
    },
    CharacterPreset {
        id: "robot",
        overrides: &[
            ("fx_ringmod.enabled", Val::Bool(true)),
            ("fx_ringmod.carrier_hz", Val::Float(50.0)),
            ("fx_ringmod.mix", Val::Float(0.35)),
            ("fx_bitcrusher.enabled", Val::Bool(true)),
            ("fx_bitcrusher.bit_depth", Val::Float(10.0)),
            ("fx_bitcrusher.sample_rate_hz", Val::Float(16000.0)),
            ("fx_bitcrusher.mix", Val::Float(0.3)),
            ("fx_delay.enabled", Val::Bool(true)),
            ("fx_delay.time_ms", Val::Float(12.0)),
            ("fx_delay.feedback", Val::Float(0.3)),
            ("fx_delay.damping_hz", Val::Float(4000.0)),
            ("fx_delay.ping_pong", Val::Bool(false)),
            ("fx_delay.mix", Val::Float(0.18)),
        ],
    },
    CharacterPreset {
        id: "child",
        overrides: &[
            ("fx_pitch.enabled", Val::Bool(true)),
            ("fx_pitch.pitch_semitones", Val::Float(7.0)),
            ("fx_pitch.formant_semitones", Val::Float(6.0)),
        ],
    },
    CharacterPreset {
        id: "elder",
        overrides: &[
            ("fx_pitch.enabled", Val::Bool(true)),
            ("fx_pitch.pitch_semitones", Val::Float(1.0)),
            ("fx_pitch.formant_semitones", Val::Float(-3.0)),
            ("fx_radio.enabled", Val::Bool(true)),
            ("fx_radio.low_cut_hz", Val::Float(180.0)),
            ("fx_radio.high_cut_hz", Val::Float(5200.0)),
            ("fx_radio.drive_db", Val::Float(4.0)),
            ("fx_radio.noise_level", Val::Float(0.0)),
            ("fx_radio.beep_level", Val::Float(0.0)),
            ("fx_radio.mix", Val::Float(0.45)),
        ],
    },
    CharacterPreset {
        id: "radio",
        overrides: &[
            ("fx_bitcrusher.enabled", Val::Bool(true)),
            ("fx_bitcrusher.bit_depth", Val::Float(10.0)),
            ("fx_bitcrusher.sample_rate_hz", Val::Float(12000.0)),
            ("fx_bitcrusher.mix", Val::Float(0.25)),
            ("fx_radio.enabled", Val::Bool(true)),
            ("fx_radio.low_cut_hz", Val::Float(380.0)),
            ("fx_radio.high_cut_hz", Val::Float(2900.0)),
            ("fx_radio.drive_db", Val::Float(12.0)),
            ("fx_radio.noise_level", Val::Float(0.0)),
            ("fx_radio.beep_level", Val::Float(0.55)),
            ("fx_radio.mix", Val::Float(1.0)),
        ],
    },
    CharacterPreset {
        id: "megaphone",
        overrides: &[
            ("fx_radio.enabled", Val::Bool(true)),
            ("fx_radio.low_cut_hz", Val::Float(520.0)),
            ("fx_radio.high_cut_hz", Val::Float(3600.0)),
            ("fx_radio.drive_db", Val::Float(18.0)),
            ("fx_radio.noise_level", Val::Float(0.0)),
            ("fx_radio.beep_level", Val::Float(0.0)),
            ("fx_radio.mix", Val::Float(1.0)),
            ("fx_delay.enabled", Val::Bool(true)),
            ("fx_delay.time_ms", Val::Float(85.0)),
            ("fx_delay.feedback", Val::Float(0.22)),
            ("fx_delay.damping_hz", Val::Float(3500.0)),
            ("fx_delay.ping_pong", Val::Bool(false)),
            ("fx_delay.mix", Val::Float(0.25)),
            ("fx_reverb.enabled", Val::Bool(true)),
            ("fx_reverb.size", Val::Float(0.55)),
            ("fx_reverb.decay_time_s", Val::Float(1.1)),
            ("fx_reverb.damping", Val::Float(0.4)),
            ("fx_reverb.pre_delay_ms", Val::Float(18.0)),
            ("fx_reverb.mix", Val::Float(0.2)),
        ],
    },
    CharacterPreset {
        id: "synth",
        overrides: &[
            ("fx_vocoder.enabled", Val::Bool(true)),
            ("fx_vocoder.bands", Val::Float(32.0)),
            ("fx_vocoder.carrier_hz", Val::Float(130.0)),
            ("fx_vocoder.noise", Val::Float(0.0)),
            ("fx_vocoder.release_ms", Val::Float(15.0)),
            ("fx_vocoder.mix", Val::Float(1.0)),
            ("fx_reverb.enabled", Val::Bool(true)),
            ("fx_reverb.size", Val::Float(0.35)),
            ("fx_reverb.decay_time_s", Val::Float(0.8)),
            ("fx_reverb.damping", Val::Float(0.5)),
            ("fx_reverb.pre_delay_ms", Val::Float(10.0)),
            ("fx_reverb.mix", Val::Float(0.12)),
        ],
    },
    CharacterPreset {
        id: "tuned",
        overrides: &[
            ("fx_autotune.enabled", Val::Bool(true)),
            ("fx_autotune.key", Val::Choice("c")),
            // Pentatonic steps are wider than major ones, so the effect is
            // easier to hear on speech, whose pitch glides between notes.
            ("fx_autotune.scale", Val::Choice("pentatonic_major")),
            ("fx_autotune.speed_ms", Val::Float(0.0)),
            ("fx_autotune.amount", Val::Float(1.0)),
        ],
    },
];

/// A character in the list the UI shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CharacterEntry {
    /// A factory id (`robot`) or a user id (`user:my-voice`).
    pub id: String,
    pub kind: PresetKind,
    /// The display name of a user character; `None` for factory ones, whose names the UI
    /// localises from the id.
    pub name: Option<String>,
    /// True for a built-in the user has saved over (its values and maybe its name differ from the
    /// factory ones); always false for user characters.
    pub overridden: bool,
}

/// The id of the character that switches every effect off. It is the only one that cannot be
/// edited, renamed or deleted.
pub const NONE_ID: &str = "none";

/// Factory character ids in UI display order.
pub fn list_characters() -> &'static [&'static str] {
    &CHARACTER_IDS
}

/// Returns `true` when `id` names a known factory character.
pub fn is_character(id: &str) -> bool {
    CHARACTERS.iter().any(|character| character.id == id)
}

/// Computes the parameter map after applying `id` on top of `current`: non-FX parameters stay
/// untouched, all `fx_*` parameters reset to DSP defaults (`<id>.enabled = false`), and the
/// character's overrides are applied.
pub fn resolve(id: &str, current: &ParamMap) -> Result<ParamMap, ServiceError> {
    let character = CHARACTERS
        .iter()
        .find(|candidate| candidate.id == id)
        .ok_or_else(|| ServiceError::UnknownCharacter(id.to_owned()))?;
    let mut resolved = reset_fx(current);
    for &(param_id, value) in character.overrides {
        let (_, coerced) = registry().validate(param_id, &ParamValue::from(value))?;
        resolved.insert(param_id.to_owned(), coerced);
    }
    Ok(resolved)
}

/// Like [`resolve`] for a user character: its stored `fx_*` values replace the current ones, and
/// any `fx_*` parameter it does not mention takes its default. Other entries are ignored.
pub fn resolve_user(values: &ParamMap, current: &ParamMap) -> ParamMap {
    let mut resolved = reset_fx(current);
    let clean = registry().sanitize(values);
    for (param_id, value) in clean {
        if is_fx_param(&param_id) && values.contains_key(&param_id) {
            resolved.insert(param_id, value);
        }
    }
    resolved
}

/// `current` sanitised, with every `fx_*` parameter at its default.
fn reset_fx(current: &ParamMap) -> ParamMap {
    let mut resolved = registry().sanitize(current);
    for (param_id, default_value) in registry().defaults() {
        if is_fx_param(&param_id) {
            resolved.insert(param_id, default_value);
        }
    }
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::{FX_COUNT, FX_MODULES};

    fn fx_module_ids() -> [&'static str; FX_COUNT] {
        FX_MODULES.map(|module| module.id)
    }

    #[test]
    fn list_characters_matches_contract_display_order() {
        assert_eq!(
            list_characters(),
            &[
                "none",
                "high",
                "deep",
                "chipmunk",
                "giant",
                "demon",
                "alien",
                "ghost",
                "robot",
                "child",
                "elder",
                "radio",
                "megaphone",
                "synth",
                "tuned",
            ]
        );
        assert_eq!(
            CHARACTERS.iter().map(|c| c.id).collect::<Vec<_>>(),
            CHARACTER_IDS
        );
    }

    #[test]
    fn every_character_override_is_valid_and_within_dsp_bounds() {
        for preset in CHARACTERS {
            for &(param_id, value) in preset.overrides {
                let raw = ParamValue::from(value);
                let (_, coerced) = registry()
                    .validate(param_id, &raw)
                    .unwrap_or_else(|e| panic!("{}.{param_id}: {e}", preset.id));
                assert_eq!(
                    coerced, raw,
                    "{}.{param_id} was clamped or coerced unexpectedly",
                    preset.id
                );
            }
        }
    }

    #[test]
    fn new_characters_use_the_new_modules_and_none_clears_them() {
        let tuned = resolve("tuned", &registry().defaults()).unwrap();
        assert_eq!(tuned["fx_autotune.enabled"], ParamValue::Bool(true));
        assert_eq!(tuned["fx_autotune.key"], ParamValue::Choice("c".to_owned()));
        assert_eq!(tuned["fx_autotune.speed_ms"], ParamValue::Float(0.0));
        assert_eq!(tuned["fx_vocoder.enabled"], ParamValue::Bool(false));
        let synth = resolve("synth", &tuned).unwrap();
        assert_eq!(synth["fx_vocoder.enabled"], ParamValue::Bool(true));
        assert_eq!(synth["fx_autotune.enabled"], ParamValue::Bool(false));
        let cleared = resolve("none", &synth).unwrap();
        assert_eq!(cleared["fx_vocoder.enabled"], ParamValue::Bool(false));
        assert_eq!(
            cleared["fx_vocoder.carrier_hz"],
            registry().defaults()["fx_vocoder.carrier_hz"]
        );
    }

    #[test]
    fn none_disables_all_fx_and_resets_all_fx_params_to_defaults() {
        let mut modified = resolve("demon", &registry().defaults()).unwrap();
        modified.insert("fx_bitcrusher.bit_depth".to_owned(), ParamValue::Float(2.0));
        modified.insert("eq.enabled".to_owned(), ParamValue::Bool(false));
        modified.insert("input_gain.gain_db".to_owned(), ParamValue::Float(6.0));

        let cleared = resolve("none", &modified).unwrap();
        let defaults = registry().defaults();
        for (id, default) in &defaults {
            if is_fx_param(id) {
                assert_eq!(cleared.get(id), Some(default), "{id}");
            }
        }
        for module in fx_module_ids() {
            assert_eq!(
                cleared.get(&format!("{module}.enabled")),
                Some(&ParamValue::Bool(false))
            );
        }
        assert_eq!(cleared.get("eq.enabled"), Some(&ParamValue::Bool(false)));
        assert_eq!(
            cleared.get("input_gain.gain_db"),
            Some(&ParamValue::Float(6.0))
        );
    }

    #[test]
    fn switching_characters_resets_unused_fx_modules_and_preserves_chain() {
        let mut base = registry().defaults();
        base.insert("gate.threshold_db".to_owned(), ParamValue::Float(-55.0));

        let demon = resolve("demon", &base).unwrap();
        assert_eq!(demon["fx_ringmod.enabled"], ParamValue::Bool(true));
        assert_eq!(demon["fx_reverb.enabled"], ParamValue::Bool(true));

        let chipmunk = resolve("chipmunk", &demon).unwrap();
        assert_eq!(chipmunk["fx_pitch.enabled"], ParamValue::Bool(true));
        assert_eq!(chipmunk["fx_ringmod.enabled"], ParamValue::Bool(false));
        assert_eq!(chipmunk["fx_delay.enabled"], ParamValue::Bool(false));
        assert_eq!(chipmunk["fx_reverb.enabled"], ParamValue::Bool(false));
        assert_eq!(
            chipmunk["fx_ringmod.carrier_hz"],
            registry().defaults()["fx_ringmod.carrier_hz"]
        );
        assert_eq!(chipmunk["gate.threshold_db"], ParamValue::Float(-55.0));
    }

    #[test]
    fn high_and_deep_only_shift_pitch_and_formant_moderately() {
        for (id, sign) in [("high", 1.0_f32), ("deep", -1.0_f32)] {
            let preset = CHARACTERS.iter().find(|c| c.id == id).unwrap();
            let params: Vec<&str> = preset.overrides.iter().map(|(param, _)| *param).collect();
            assert_eq!(
                params,
                [
                    "fx_pitch.enabled",
                    "fx_pitch.pitch_semitones",
                    "fx_pitch.formant_semitones"
                ],
                "{id}"
            );
            let resolved = resolve(id, &registry().defaults()).unwrap();
            for param in ["fx_pitch.pitch_semitones", "fx_pitch.formant_semitones"] {
                let ParamValue::Float(semitones) = resolved[param] else {
                    panic!("{id}.{param} is not a float");
                };
                assert!(
                    semitones * sign > 0.0 && semitones.abs() <= 6.0,
                    "{id}.{param}"
                );
            }
        }
    }

    fn pitch_and_formant(id: &str) -> (f32, f32) {
        let resolved = resolve(id, &registry().defaults()).unwrap();
        let float = |param: &str| match resolved[param] {
            ParamValue::Float(value) => value,
            _ => panic!("{id}.{param} is not a float"),
        };
        (
            float("fx_pitch.pitch_semitones"),
            float("fx_pitch.formant_semitones"),
        )
    }

    #[test]
    fn pitch_voices_are_ordered_and_clearly_apart() {
        let ids = [
            "high", "deep", "chipmunk", "giant", "demon", "child", "elder",
        ];
        let voices: Vec<(&str, (f32, f32))> =
            ids.iter().map(|&id| (id, pitch_and_formant(id))).collect();
        for (i, &(a, (pitch_a, formant_a))) in voices.iter().enumerate() {
            for &(b, (pitch_b, formant_b)) in &voices[i + 1..] {
                let distance = (pitch_a - pitch_b).hypot(formant_a - formant_b);
                assert!(distance >= 2.0, "{a} and {b} are only {distance} st apart");
            }
        }
        let pitch = |id: &str| pitch_and_formant(id).0;
        let formant = |id: &str| pitch_and_formant(id).1;
        // Cartoon extremes outdo the natural voices in both controls.
        assert!(pitch("chipmunk") > pitch("child") && pitch("child") > pitch("high"));
        assert!(formant("chipmunk") > formant("child") && formant("child") > formant("high"));
        assert!(ids.iter().all(|&id| pitch("demon") <= pitch(id)));
        assert!(ids.iter().all(|&id| formant("giant") <= formant(id)));
        // A natural voice moves pitch more than formant; a child's small
        // throat and an elder's longer one move the formant at least as far.
        assert!(formant("high") < pitch("high") && formant("deep") > pitch("deep"));
        assert!(formant("child") >= 0.8 * pitch("child"));
        assert!(formant("elder") < 0.0 && formant("elder") < pitch("elder"));
    }

    #[test]
    fn ghost_is_a_whisper_in_a_space_not_an_echo() {
        let ghost = resolve("ghost", &registry().defaults()).unwrap();
        assert_eq!(ghost["fx_delay.enabled"], ParamValue::Bool(false));
        assert_eq!(ghost["fx_vocoder.enabled"], ParamValue::Bool(true));
        assert_eq!(ghost["fx_vocoder.noise"], ParamValue::Float(1.0));
        assert_eq!(ghost["fx_reverb.enabled"], ParamValue::Bool(true));
    }

    #[test]
    fn no_character_sets_static_and_its_default_is_zero() {
        assert_eq!(
            registry().defaults()["fx_radio.noise_level"],
            ParamValue::Float(0.0)
        );
        for preset in CHARACTERS {
            for &(param_id, value) in preset.overrides {
                if param_id == "fx_radio.noise_level" {
                    assert!(
                        matches!(value, Val::Float(amount) if amount == 0.0),
                        "{}",
                        preset.id
                    );
                }
            }
        }
    }

    #[test]
    fn unknown_character_returns_error() {
        let err = resolve("wizard", &registry().defaults()).unwrap_err();
        assert_eq!(err.code(), "audio.unknown_character");
    }
}
