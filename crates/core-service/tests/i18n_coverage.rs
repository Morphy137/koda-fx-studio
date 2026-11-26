//! Guards the UI translations: every parameter, option, module, preset, unit and error code the
//! backend can send must have a label in both locale files, and both files must define the same keys.

use std::collections::BTreeSet;

use fs_core_service::locale::{BACKEND_KEYS, PRESET_FILTER_KEY, SOUND_FILTER_KEY};
use fs_core_service::{AudioService, MODULES, ParamKind, ParamUnit};
use serde_json::Value;

const EN: &str = include_str!("../../../app/src/lib/i18n/locales/en.json");
const ES: &str = include_str!("../../../app/src/lib/i18n/locales/es.json");

/// Error codes of this service the UI must be able to explain (without the `audio.` prefix).
const ERROR_KEYS: [&str; 42] = [
    "unknown_param",
    "invalid_param_value",
    "unknown_preset",
    "unknown_character",
    "not_running",
    "gate_disabled",
    "settings_io",
    "invalid_chain_order",
    "invalid_preset_file",
    "unsupported_preset_version",
    "preset_file_too_large",
    "invalid_preset_name",
    "preset_name_conflict",
    "preset_read_only",
    "character_read_only",
    "invalid_ui_prefs",
    "invalid_shortcut",
    "shortcut_conflict",
    "sound_not_found",
    "sound_not_ready",
    "sound_limit_reached",
    "sound_memory_budget",
    "sound_file_missing",
    "sound_file_unreadable",
    "sound_unsupported_format",
    "sound_too_long",
    "sound_file_too_large",
    "sound_empty",
    "sound_load_failed",
    "sound_busy",
    "invalid_sound_settings",
    "invalid_sound_order",
    "route_unsupported",
    "route_not_routable",
    "route_unknown_device",
    "route_process_unavailable",
    "ir_not_found",
    "ir_file_missing",
    "ir_file_unreadable",
    "ir_unsupported_format",
    "ir_file_too_large",
    "ir_empty",
];
/// Notices the application raises at startup (`audio.notice.*`).
const NOTICE_KEYS: [&str; 7] = [
    "settings_unreadable",
    "settings_recovered",
    "settings_newer_version",
    "settings_unavailable",
    "engine_autostart_failed",
    "action_failed",
    "soundboard_recovered",
];
/// Labels of the loudness readout. The loudness tap is a meter of the chain output, deliberately
/// not a module: it has no `audio.module.*` label and no parameters.
const LOUDNESS_KEYS: [&str; 6] = ["title", "short_term", "momentary", "value", "idle", "hint"];
const UNITS: [ParamUnit; 6] = [
    ParamUnit::Db,
    ParamUnit::Ms,
    ParamUnit::Hz,
    ParamUnit::Ratio,
    ParamUnit::Percent,
    ParamUnit::Unitless,
];

fn locales() -> [(&'static str, Value); 2] {
    [
        ("en", serde_json::from_str(EN).unwrap()),
        ("es", serde_json::from_str(ES).unwrap()),
    ]
}

fn has_key(dictionary: &Value, key: &str) -> bool {
    key.split('.')
        .try_fold(dictionary, |node, part| node.get(part))
        .is_some_and(Value::is_string)
}

fn leaf_keys(prefix: &str, node: &Value, keys: &mut BTreeSet<String>) {
    match node {
        Value::Object(map) => {
            for (name, child) in map {
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                leaf_keys(&path, child, keys);
            }
        }
        _ => {
            keys.insert(prefix.to_owned());
        }
    }
}

#[test]
fn both_locales_define_the_same_keys() {
    let [(_, en), (_, es)] = locales();
    let (mut en_keys, mut es_keys) = (BTreeSet::new(), BTreeSet::new());
    leaf_keys("", &en, &mut en_keys);
    leaf_keys("", &es, &mut es_keys);
    let missing_in_es: Vec<_> = en_keys.difference(&es_keys).collect();
    let missing_in_en: Vec<_> = es_keys.difference(&en_keys).collect();
    assert!(
        missing_in_es.is_empty(),
        "missing in es.json: {missing_in_es:?}"
    );
    assert!(
        missing_in_en.is_empty(),
        "missing in en.json: {missing_in_en:?}"
    );
}

#[test]
fn every_parameter_option_module_and_preset_has_a_label() {
    let service = AudioService::new();
    for (name, locale) in locales() {
        let check = |key: String| assert!(has_key(&locale, &key), "{name}: missing `{key}`");
        for module in MODULES {
            check(format!("audio.module.{}", module.id));
        }
        for descriptor in service.describe_params() {
            let own = format!("audio.param.{}", descriptor.id);
            let shared = format!("audio.param.{}.{}", descriptor.module, descriptor.name);
            let is_module_switch = descriptor.name == "enabled" && descriptor.group.is_none();
            assert!(
                is_module_switch || has_key(&locale, &own) || has_key(&locale, &shared),
                "{name}: no label for parameter `{}`",
                descriptor.id
            );
            if descriptor.kind == ParamKind::Choice {
                for option in &descriptor.options {
                    check(format!(
                        "audio.option.{}.{}.{option}",
                        descriptor.module, descriptor.name
                    ));
                }
            }
        }
        for preset in service.list_presets() {
            check(format!("audio.preset.{preset}"));
            check(format!("audio.preset_hint.{preset}"));
        }
        for character in service.list_characters() {
            check(format!("audio.character.{character}"));
            check(format!("audio.character_hint.{character}"));
        }
        for unit in UNITS {
            let id = serde_json::to_value(unit).unwrap();
            check(format!("audio.unit.{}", id.as_str().unwrap()));
        }
        for code in ERROR_KEYS {
            check(format!("audio.error.{code}"));
        }
        for code in NOTICE_KEYS {
            check(format!("audio.notice.{code}"));
        }
        for key in BACKEND_KEYS {
            check(key.to_owned());
        }
        check(PRESET_FILTER_KEY.to_owned());
        check(SOUND_FILTER_KEY.to_owned());
    }
}

#[test]
fn the_loudness_readout_is_labelled_but_is_not_a_module() {
    let service = AudioService::new();
    assert!(MODULES.iter().all(|module| module.id != "loudness"));
    assert!(
        service
            .describe_params()
            .iter()
            .all(|descriptor| descriptor.module != "loudness")
    );
    for (name, locale) in locales() {
        for key in LOUDNESS_KEYS {
            let full = format!("audio.loudness.{key}");
            assert!(has_key(&locale, &full), "{name}: missing `{full}`");
        }
        assert!(
            !has_key(&locale, "audio.module.loudness"),
            "{name}: the loudness meter has no module section"
        );
    }
}
