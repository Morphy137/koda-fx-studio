//! Global shortcut bindings persisted in `settings.json`.
//!
//! `core-service` owns validation and persistence of the configured accelerator strings (`None`
//! leaves an action unbound). OS-level hotkey registration lives in the desktop shell (`app/src-tauri`).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::ServiceError;

pub const DEFAULT_PREV_CHARACTER_SHORTCUT: &str = "Ctrl+Shift+F9";
pub const DEFAULT_NEXT_CHARACTER_SHORTCUT: &str = "Ctrl+Shift+F10";
pub const DEFAULT_TOGGLE_FX_SHORTCUT: &str = "Ctrl+Shift+F11";
pub const DEFAULT_HOLD_FX_SHORTCUT: &str = "Ctrl+Shift+F12";
const MAX_SHORTCUT_CHARS: usize = 64;

/// Configurable global shortcut accelerators. `None` unbinds that action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutBindings {
    pub next_character: Option<String>,
    pub prev_character: Option<String>,
    pub toggle_fx: Option<String>,
    pub hold_fx: Option<String>,
    pub toggle_stream_mode: Option<String>,
}

impl Default for ShortcutBindings {
    fn default() -> Self {
        Self {
            next_character: Some(DEFAULT_NEXT_CHARACTER_SHORTCUT.to_owned()),
            prev_character: Some(DEFAULT_PREV_CHARACTER_SHORTCUT.to_owned()),
            toggle_fx: Some(DEFAULT_TOGGLE_FX_SHORTCUT.to_owned()),
            hold_fx: Some(DEFAULT_HOLD_FX_SHORTCUT.to_owned()),
            toggle_stream_mode: None,
        }
    }
}

impl ShortcutBindings {
    /// The configured accelerators, unbound actions skipped.
    pub(crate) fn bound(&self) -> impl Iterator<Item = &str> {
        [
            &self.next_character,
            &self.prev_character,
            &self.toggle_fx,
            &self.hold_fx,
            &self.toggle_stream_mode,
        ]
        .into_iter()
        .filter_map(|binding| binding.as_deref())
    }

    /// Validates and trims every non-`None` binding, rejecting invalid syntax and duplicate
    /// accelerators across actions.
    pub fn validated(self) -> Result<Self, ServiceError> {
        let next_character = normalize_binding(self.next_character)?;
        let prev_character = normalize_binding(self.prev_character)?;
        let toggle_fx = normalize_binding(self.toggle_fx)?;
        let hold_fx = normalize_binding(self.hold_fx)?;
        let toggle_stream_mode = normalize_binding(self.toggle_stream_mode)?;

        let mut seen = HashSet::new();
        for binding in [
            next_character.as_deref(),
            prev_character.as_deref(),
            toggle_fx.as_deref(),
            hold_fx.as_deref(),
            toggle_stream_mode.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            let key = canonical_binding_key(binding);
            if !seen.insert(key) {
                return Err(ServiceError::InvalidShortcut(
                    "duplicate global shortcut binding across actions",
                ));
            }
        }

        Ok(Self {
            next_character,
            prev_character,
            toggle_fx,
            hold_fx,
            toggle_stream_mode,
        })
    }

    /// Reads shortcut bindings from JSON tolerantly: missing or invalid fields keep their defaults,
    /// explicit `null` keeps an action unbound (`None`), and on-disk collisions unbind the later
    /// conflicting field rather than failing settings load.
    pub(crate) fn from_value_lenient(value: Option<&Value>) -> Self {
        let defaults = Self::default();
        let Some(Value::Object(map)) = value else {
            return defaults;
        };
        let mut loaded = Self {
            next_character: binding_field(map, "next_character", defaults.next_character),
            prev_character: binding_field(map, "prev_character", defaults.prev_character),
            toggle_fx: binding_field(map, "toggle_fx", defaults.toggle_fx),
            hold_fx: binding_field(map, "hold_fx", defaults.hold_fx),
            toggle_stream_mode: binding_field(
                map,
                "toggle_stream_mode",
                defaults.toggle_stream_mode,
            ),
        };
        loaded.deduplicate_lenient();
        loaded
    }

    fn deduplicate_lenient(&mut self) {
        let mut seen = HashSet::new();
        for slot in [
            &mut self.next_character,
            &mut self.prev_character,
            &mut self.toggle_fx,
            &mut self.hold_fx,
            &mut self.toggle_stream_mode,
        ] {
            if let Some(binding) = slot.as_deref()
                && !seen.insert(canonical_binding_key(binding))
            {
                *slot = None;
            }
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

pub(crate) fn normalize_binding(raw: Option<String>) -> Result<Option<String>, ServiceError> {
    let Some(text) = raw else {
        return Ok(None);
    };
    let trimmed = text.trim();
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
    Ok(Some(parts.join("+")))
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
    }

    #[test]
    fn none_and_valid_custom_shortcuts_validate() {
        let custom = ShortcutBindings {
            next_character: Some(" Ctrl+Shift+Right ".to_owned()),
            prev_character: None,
            toggle_fx: Some("Alt+F8".to_owned()),
            hold_fx: Some("F13".to_owned()),
            toggle_stream_mode: None,
        };
        let validated = custom.validated().unwrap();
        assert_eq!(
            validated.next_character.as_deref(),
            Some("Ctrl+Shift+Right")
        );
        assert_eq!(validated.prev_character, None);
    }

    #[test]
    fn empty_malformed_or_duplicate_shortcuts_are_rejected() {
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
        ];
        for bad in cases {
            let err = bad.validated().unwrap_err();
            assert_eq!(err.code(), "audio.invalid_shortcut");
        }
    }

    #[test]
    fn lenient_parser_handles_missing_null_bad_and_duplicate_values() {
        let parsed = ShortcutBindings::from_value_lenient(Some(&json!({
            "next_character": "Ctrl+Alt+N",
            "prev_character": null,
            "toggle_fx": 42,
            "hold_fx": "alt+ctrl+n"
        })));
        assert_eq!(parsed.next_character.as_deref(), Some("Ctrl+Alt+N"));
        assert_eq!(parsed.prev_character, None);
        assert_eq!(
            parsed.toggle_fx.as_deref(),
            Some(DEFAULT_TOGGLE_FX_SHORTCUT)
        );
        // Duplicate of next_character cleared leniently.
        assert_eq!(parsed.hold_fx, None);
    }
}
