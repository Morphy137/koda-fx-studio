//! Global shortcut bindings persisted in `settings.json`.
//!
//! `core-service` owns validation and persistence of the configured accelerator strings (`None`
//! leaves a core action unbound; absent map entries leave dynamic targets unbound). OS-level
//! hotkey registration lives in the desktop shell (`app/src-tauri`).

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::ServiceError;

pub const DEFAULT_PREV_CHARACTER_SHORTCUT: &str = "Ctrl+Shift+F9";
pub const DEFAULT_NEXT_CHARACTER_SHORTCUT: &str = "Ctrl+Shift+F10";
pub const DEFAULT_TOGGLE_FX_SHORTCUT: &str = "Ctrl+Shift+F11";
pub const DEFAULT_HOLD_FX_SHORTCUT: &str = "Ctrl+Shift+F12";
const MAX_SHORTCUT_CHARS: usize = 64;
const MAX_TARGET_ID_CHARS: usize = 128;

/// Configurable global shortcut accelerators. `None` unbinds that core action, and empty maps
/// leave dynamic module/preset/character targets unbound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutBindings {
    pub toggle_engine: Option<String>,
    pub toggle_mute: Option<String>,
    pub toggle_hw_mute: Option<String>,
    pub toggle_monitor: Option<String>,
    pub toggle_stream_mode: Option<String>,
    pub next_preset: Option<String>,
    pub prev_preset: Option<String>,
    pub toggle_fx: Option<String>,
    pub hold_fx: Option<String>,
    pub next_character: Option<String>,
    pub prev_character: Option<String>,
    pub radio_ptt: Option<String>,
    pub bleep: Option<String>,
    pub stop_all_sounds: Option<String>,
    pub modules: BTreeMap<String, String>,
    pub presets: BTreeMap<String, String>,
    pub characters: BTreeMap<String, String>,
}

impl Default for ShortcutBindings {
    fn default() -> Self {
        Self {
            toggle_engine: None,
            toggle_mute: None,
            toggle_hw_mute: None,
            toggle_monitor: None,
            toggle_stream_mode: None,
            next_preset: None,
            prev_preset: None,
            toggle_fx: Some(DEFAULT_TOGGLE_FX_SHORTCUT.to_owned()),
            hold_fx: Some(DEFAULT_HOLD_FX_SHORTCUT.to_owned()),
            next_character: Some(DEFAULT_NEXT_CHARACTER_SHORTCUT.to_owned()),
            prev_character: Some(DEFAULT_PREV_CHARACTER_SHORTCUT.to_owned()),
            radio_ptt: None,
            bleep: None,
            stop_all_sounds: None,
            modules: BTreeMap::new(),
            presets: BTreeMap::new(),
            characters: BTreeMap::new(),
        }
    }
}

impl ShortcutBindings {
    /// Core action slots in deduplication priority order (defaulted actions first so legacy
    /// bindings win when an older file gains a colliding manual entry).
    fn core_slots_mut(&mut self) -> [(&'static str, &mut Option<String>); 14] {
        [
            ("next_character", &mut self.next_character),
            ("prev_character", &mut self.prev_character),
            ("toggle_fx", &mut self.toggle_fx),
            ("hold_fx", &mut self.hold_fx),
            ("toggle_engine", &mut self.toggle_engine),
            ("toggle_mute", &mut self.toggle_mute),
            ("toggle_hw_mute", &mut self.toggle_hw_mute),
            ("toggle_monitor", &mut self.toggle_monitor),
            ("toggle_stream_mode", &mut self.toggle_stream_mode),
            ("next_preset", &mut self.next_preset),
            ("prev_preset", &mut self.prev_preset),
            ("radio_ptt", &mut self.radio_ptt),
            ("bleep", &mut self.bleep),
            ("stop_all_sounds", &mut self.stop_all_sounds),
        ]
    }

    fn core_bindings(&self) -> [Option<&str>; 14] {
        [
            self.toggle_engine.as_deref(),
            self.toggle_mute.as_deref(),
            self.toggle_hw_mute.as_deref(),
            self.toggle_monitor.as_deref(),
            self.toggle_stream_mode.as_deref(),
            self.next_preset.as_deref(),
            self.prev_preset.as_deref(),
            self.toggle_fx.as_deref(),
            self.hold_fx.as_deref(),
            self.next_character.as_deref(),
            self.prev_character.as_deref(),
            self.radio_ptt.as_deref(),
            self.bleep.as_deref(),
            self.stop_all_sounds.as_deref(),
        ]
    }

    /// All configured accelerators across core actions and dynamic maps, unbound entries skipped.
    pub(crate) fn bound(&self) -> impl Iterator<Item = &str> {
        self.core_bindings()
            .into_iter()
            .flatten()
            .chain(self.modules.values().map(String::as_str))
            .chain(self.presets.values().map(String::as_str))
            .chain(self.characters.values().map(String::as_str))
    }

    /// Validates and trims every core binding and every entry in `modules`, `presets`, and
    /// `characters`, rejecting empty target IDs, malformed accelerators, and duplicate bindings
    /// across all core actions and dynamic targets.
    pub fn validated(mut self) -> Result<Self, ServiceError> {
        for (_, slot) in self.core_slots_mut() {
            *slot = normalize_binding(slot.take())?;
        }
        self.modules = validate_target_map(self.modules)?;
        self.presets = validate_target_map(self.presets)?;
        self.characters = validate_target_map(self.characters)?;

        let mut seen = HashSet::new();
        for binding in self.bound() {
            let key = canonical_binding_key(binding);
            if !seen.insert(key) {
                return Err(ServiceError::InvalidShortcut(
                    "duplicate global shortcut binding across actions",
                ));
            }
        }
        Ok(self)
    }

    /// Reads shortcut bindings from JSON tolerantly: missing or invalid fields keep their defaults,
    /// explicit `null` keeps a core action unbound (`None`), invalid dynamic map entries are
    /// skipped, and on-disk collisions drop the later conflicting binding rather than failing load.
    pub(crate) fn from_value_lenient(value: Option<&Value>) -> Self {
        let mut loaded = Self::default();
        let Some(Value::Object(map)) = value else {
            return loaded;
        };
        for (key, slot) in loaded.core_slots_mut() {
            let fallback = slot.take();
            *slot = binding_field(map, key, fallback);
        }
        loaded.modules = binding_map_field(map, "modules");
        loaded.presets = binding_map_field(map, "presets");
        loaded.characters = binding_map_field(map, "characters");
        loaded.deduplicate_lenient();
        loaded
    }

    fn deduplicate_lenient(&mut self) {
        let mut seen = HashSet::new();
        for (_, slot) in self.core_slots_mut() {
            if let Some(binding) = slot.as_deref()
                && !seen.insert(canonical_binding_key(binding))
            {
                *slot = None;
            }
        }
        for map in [&mut self.modules, &mut self.presets, &mut self.characters] {
            map.retain(|_, binding| seen.insert(canonical_binding_key(binding)));
        }
    }
}

fn binding_field(map: &Map<String, Value>, key: &str, fallback: Option<String>) -> Option<String> {
    let Some(raw) = map.get(key) else {
        return fallback;
    };
    let Ok(parsed) = Option::<String>::deserialize(raw) else {
        return fallback;
    };
    normalize_binding(parsed).unwrap_or(fallback)
}

fn binding_map_field(map: &Map<String, Value>, key: &str) -> BTreeMap<String, String> {
    let Some(Value::Object(entries)) = map.get(key) else {
        return BTreeMap::new();
    };
    let mut parsed = BTreeMap::new();
    for (raw_id, raw_binding) in entries {
        let Some(id) = normalize_target_id(raw_id) else {
            continue;
        };
        let Ok(binding) = String::deserialize(raw_binding) else {
            continue;
        };
        let Ok(normalized) = normalize_binding_str(&binding) else {
            continue;
        };
        parsed.entry(id).or_insert(normalized);
    }
    parsed
}

fn normalize_target_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_TARGET_ID_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(trimmed.to_owned())
}

fn validate_target_map(
    raw: BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, ServiceError> {
    let mut normalized = BTreeMap::new();
    for (raw_id, raw_binding) in raw {
        let id = normalize_target_id(&raw_id).ok_or(ServiceError::InvalidShortcut(
            "shortcut target id must not be empty or malformed",
        ))?;
        let binding = normalize_binding_str(&raw_binding)?;
        if normalized.insert(id, binding).is_some() {
            return Err(ServiceError::InvalidShortcut(
                "duplicate shortcut target id",
            ));
        }
    }
    Ok(normalized)
}

pub(crate) fn normalize_binding(raw: Option<String>) -> Result<Option<String>, ServiceError> {
    raw.as_deref().map(normalize_binding_str).transpose()
}

fn normalize_binding_str(raw: &str) -> Result<String, ServiceError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ServiceError::InvalidShortcut(
            "shortcut binding must not be empty; use null to unbind",
        ));
    }
    if trimmed.chars().count() > MAX_SHORTCUT_CHARS || trimmed.chars().any(char::is_control) {
        return Err(ServiceError::InvalidShortcut(
            "shortcut binding exceeds maximum length or contains control characters",
        ));
    }
    let mut parts = Vec::new();
    for part in trimmed.split('+') {
        let token = part.trim();
        if token.is_empty() || token.chars().any(char::is_whitespace) {
            return Err(ServiceError::InvalidShortcut(
                "shortcut binding contains an empty or malformed key token",
            ));
        }
        parts.push(token);
    }
    if let Some(last) = parts.last()
        && is_modifier_token(last)
    {
        return Err(ServiceError::InvalidShortcut(
            "shortcut binding must end with a non-modifier key",
        ));
    }
    Ok(parts.join("+"))
}

fn is_modifier_token(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "ctrl"
            | "control"
            | "shift"
            | "alt"
            | "super"
            | "cmd"
            | "command"
            | "meta"
            | "commandorcontrol"
            | "cmdorctrl"
    )
}

pub(crate) fn canonical_binding_key(binding: &str) -> String {
    let mut parts: Vec<String> = binding
        .split('+')
        .map(|part| match part.trim().to_ascii_lowercase().as_str() {
            "control" | "commandorcontrol" | "cmdorctrl" => "ctrl".to_owned(),
            "command" => "cmd".to_owned(),
            other => other.to_owned(),
        })
        .collect();
    if let Some(last) = parts.pop() {
        parts.sort();
        parts.push(last);
    }
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn stream_mode_binding_is_persisted_and_rejects_action_conflicts() {
        let bindings = ShortcutBindings::from_value_lenient(Some(&json!({
            "toggle_stream_mode": "Ctrl+Alt+S"
        })));
        assert_eq!(
            serde_json::to_value(&bindings).unwrap()["toggle_stream_mode"],
            "Ctrl+Alt+S"
        );
        let collision = ShortcutBindings::from_value_lenient(Some(&json!({
            "toggle_stream_mode": "Shift+Control+F11"
        })));
        assert_eq!(
            serde_json::to_value(collision).unwrap()["toggle_stream_mode"],
            serde_json::Value::Null
        );
        let mut value = serde_json::to_value(bindings).unwrap();
        value["toggle_stream_mode"] = json!("Shift+Control+F11");
        let invalid: ShortcutBindings = serde_json::from_value(value).unwrap();
        assert!(invalid.validated().is_err());
    }

    #[test]
    fn defaults_are_valid_and_unique() {
        let defaults = ShortcutBindings::default();
        assert_eq!(defaults.clone().validated().unwrap(), defaults);
        assert_eq!(defaults.toggle_engine, None);
        assert_eq!(defaults.toggle_mute, None);
        assert_eq!(defaults.toggle_hw_mute, None);
        assert_eq!(defaults.toggle_monitor, None);
        assert_eq!(defaults.toggle_stream_mode, None);
        assert_eq!(defaults.next_preset, None);
        assert_eq!(defaults.prev_preset, None);
        assert_eq!(defaults.radio_ptt, None);
        assert_eq!(defaults.bleep, None);
        assert_eq!(defaults.stop_all_sounds, None);
        assert!(defaults.modules.is_empty());
        assert!(defaults.presets.is_empty());
        assert!(defaults.characters.is_empty());
    }

    #[test]
    fn none_and_valid_custom_shortcuts_validate() {
        let mut custom = ShortcutBindings {
            toggle_engine: Some(" Ctrl+Alt+E ".to_owned()),
            toggle_mute: Some("Ctrl+Alt+M".to_owned()),
            next_character: Some(" Ctrl+Shift+Right ".to_owned()),
            prev_character: None,
            toggle_fx: Some("Alt+F8".to_owned()),
            hold_fx: Some("F13".to_owned()),
            radio_ptt: Some("F14".to_owned()),
            stop_all_sounds: Some("Ctrl+Alt+X".to_owned()),
            ..Default::default()
        };
        custom
            .modules
            .insert(" gate ".to_owned(), " Ctrl+Alt+G ".to_owned());
        custom
            .presets
            .insert("user:my-voice".to_owned(), "Ctrl+Alt+1".to_owned());
        custom
            .characters
            .insert("robot".to_owned(), "Ctrl+Alt+2".to_owned());

        let validated = custom.validated().unwrap();
        assert_eq!(validated.toggle_engine.as_deref(), Some("Ctrl+Alt+E"));
        assert_eq!(
            validated.next_character.as_deref(),
            Some("Ctrl+Shift+Right")
        );
        assert_eq!(validated.prev_character, None);
        assert_eq!(
            validated.modules.get("gate").map(String::as_str),
            Some("Ctrl+Alt+G")
        );
        assert_eq!(
            validated.presets.get("user:my-voice").map(String::as_str),
            Some("Ctrl+Alt+1")
        );
        assert_eq!(
            validated.characters.get("robot").map(String::as_str),
            Some("Ctrl+Alt+2")
        );
    }

    #[test]
    fn empty_malformed_or_duplicate_shortcuts_are_rejected() {
        let mut empty_module_key = ShortcutBindings::default();
        empty_module_key
            .modules
            .insert("  ".to_owned(), "Ctrl+Alt+G".to_owned());

        let mut bad_preset_accel = ShortcutBindings::default();
        bad_preset_accel
            .presets
            .insert("natural".to_owned(), "Ctrl+Shift".to_owned());

        let mut dup_core_vs_module = ShortcutBindings {
            toggle_mute: Some("Ctrl+Alt+M".to_owned()),
            ..Default::default()
        };
        dup_core_vs_module
            .modules
            .insert("gate".to_owned(), "Alt+Control+m".to_owned());

        let mut dup_preset_vs_character = ShortcutBindings::default();
        dup_preset_vs_character
            .presets
            .insert("podcast".to_owned(), "Ctrl+Alt+9".to_owned());
        dup_preset_vs_character
            .characters
            .insert("robot".to_owned(), "Alt+Ctrl+9".to_owned());

        let cases = [
            ShortcutBindings {
                next_character: Some("   ".to_owned()),
                ..Default::default()
            },
            ShortcutBindings {
                next_character: Some("Ctrl+".to_owned()),
                ..Default::default()
            },
            ShortcutBindings {
                next_character: Some("+F9".to_owned()),
                ..Default::default()
            },
            ShortcutBindings {
                next_character: Some("Ctrl+Shift".to_owned()),
                ..Default::default()
            },
            ShortcutBindings {
                next_character: Some("Shift+ctrl+f9".to_owned()),
                ..Default::default()
            },
            empty_module_key,
            bad_preset_accel,
            dup_core_vs_module,
            dup_preset_vs_character,
        ];
        for bad in cases {
            let err = bad.validated().unwrap_err();
            assert_eq!(err.code(), "audio.invalid_shortcut");
        }
    }

    #[test]
    fn bound_iterates_core_and_dynamic_maps() {
        let mut bindings = ShortcutBindings {
            toggle_engine: Some("Ctrl+Alt+E".to_owned()),
            ..Default::default()
        };
        bindings
            .modules
            .insert("fx_autotune".to_owned(), "Ctrl+Alt+A".to_owned());
        bindings
            .presets
            .insert("podcast".to_owned(), "Ctrl+Alt+P".to_owned());
        bindings
            .characters
            .insert("demon".to_owned(), "Ctrl+Alt+D".to_owned());

        let all: HashSet<&str> = bindings.bound().collect();
        assert_eq!(all.len(), 8);
        assert!(all.contains("Ctrl+Alt+E"));
        assert!(all.contains("Ctrl+Alt+A"));
        assert!(all.contains("Ctrl+Alt+P"));
        assert!(all.contains("Ctrl+Alt+D"));
        assert!(all.contains(DEFAULT_TOGGLE_FX_SHORTCUT));
    }

    #[test]
    fn lenient_parser_handles_missing_null_bad_and_duplicate_values() {
        let parsed = ShortcutBindings::from_value_lenient(Some(&json!({
            "next_character": "Ctrl+Alt+N",
            "prev_character": null,
            "toggle_fx": 42,
            "hold_fx": "alt+ctrl+n",
            "toggle_mute": "Ctrl+Alt+M",
            "modules": {
                "gate": "Ctrl+Alt+G",
                "": "Ctrl+Alt+Z",
                "bad": "Ctrl+",
                "dup_core": "Alt+Control+m"
            },
            "presets": {
                "podcast": "Ctrl+Alt+P",
                "dup_mod": "Alt+Ctrl+g"
            },
            "characters": "not-an-object"
        })));
        assert_eq!(parsed.next_character.as_deref(), Some("Ctrl+Alt+N"));
        assert_eq!(parsed.prev_character, None);
        assert_eq!(
            parsed.toggle_fx.as_deref(),
            Some(DEFAULT_TOGGLE_FX_SHORTCUT)
        );
        // Duplicate of next_character cleared leniently.
        assert_eq!(parsed.hold_fx, None);
        assert_eq!(parsed.toggle_mute.as_deref(), Some("Ctrl+Alt+M"));
        assert_eq!(
            parsed.modules,
            BTreeMap::from([("gate".to_owned(), "Ctrl+Alt+G".to_owned())])
        );
        assert_eq!(
            parsed.presets,
            BTreeMap::from([("podcast".to_owned(), "Ctrl+Alt+P".to_owned())])
        );
        assert!(parsed.characters.is_empty());
    }

    #[test]
    fn legacy_settings_json_deserializes_with_new_defaults() {
        let legacy: ShortcutBindings = serde_json::from_value(json!({
            "toggle_fx": "Alt+F8",
            "next_character": null
        }))
        .unwrap();
        assert_eq!(legacy.toggle_fx.as_deref(), Some("Alt+F8"));
        assert_eq!(legacy.next_character, None);
        assert_eq!(legacy.hold_fx.as_deref(), Some(DEFAULT_HOLD_FX_SHORTCUT));
        assert_eq!(legacy.toggle_engine, None);
        assert!(legacy.modules.is_empty());
        assert!(legacy.presets.is_empty());
        assert!(legacy.characters.is_empty());
    }
}
