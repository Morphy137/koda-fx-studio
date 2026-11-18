//! The frontend's own preferences (theme, accent, motion, locale, sidebar state...), stored as an
//! opaque JSON object. The backend only guards its size and shape.

use serde_json::{Map, Value};

use crate::error::ServiceError;

/// Largest serialised size of the preferences object, in bytes.
pub const MAX_UI_PREFS_BYTES: usize = 64 * 1024;
/// Key of the UI language inside the preferences; read by the tray menu.
pub const LOCALE_KEY: &str = "locale";

/// Checks that `value` is a JSON object that serialises to at most [`MAX_UI_PREFS_BYTES`].
pub(crate) fn validate(value: Value) -> Result<Map<String, Value>, ServiceError> {
    let Value::Object(map) = value else {
        return Err(ServiceError::InvalidUiPrefs {
            limit: MAX_UI_PREFS_BYTES,
        });
    };
    let size = serde_json::to_vec(&map).map_or(usize::MAX, |bytes| bytes.len());
    if size > MAX_UI_PREFS_BYTES
        || map.get("communications_executables").is_some_and(|value| {
            value.as_array().is_none_or(|items| {
                items.len() > 128
                    || items.iter().any(|item| {
                        item.as_str().is_none_or(|name| {
                            name.len() > 255
                                || name.len() <= 4
                                || !name.to_ascii_lowercase().ends_with(".exe")
                                || name.chars().any(|c| {
                                    c.is_control()
                                        || matches!(
                                            c,
                                            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                                        )
                                })
                                || name.trim() != name
                        })
                    })
            })
        })
    {
        return Err(ServiceError::InvalidUiPrefs {
            limit: MAX_UI_PREFS_BYTES,
        });
    }
    Ok(map)
}

/// The preferences found in a settings file: only an object within the size limit is kept.
pub(crate) fn from_value_lenient(value: Option<&Value>) -> Map<String, Value> {
    value
        .cloned()
        .and_then(|value| validate(value).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn communications_executables_reject_invalid_names_without_changing_other_preferences() {
        let mut audio = crate::AudioService::new();
        audio.set_ui_prefs(json!({"theme":"dark"})).unwrap();
        assert!(
            audio
                .set_ui_prefs(json!({"communications_executables":["../bad.exe"]}))
                .is_err()
        );
        assert_eq!(audio.ui_prefs(), json!({"theme":"dark"}));
    }

    #[test]
    fn an_object_is_accepted_unchanged() {
        let value = json!({ "theme": "dark", "nested": { "a": [1, 2, 3] } });
        let map = validate(value.clone()).unwrap();
        assert_eq!(Value::Object(map), value);
    }

    #[test]
    fn anything_but_an_object_is_rejected() {
        for value in [
            json!(null),
            json!([1]),
            json!("text"),
            json!(3),
            json!(true),
        ] {
            let error = validate(value).unwrap_err();
            assert_eq!(error.code(), "audio.invalid_ui_prefs");
        }
    }

    #[test]
    fn an_oversized_object_is_rejected() {
        let big = json!({ "blob": "x".repeat(MAX_UI_PREFS_BYTES) });
        assert_eq!(validate(big).unwrap_err().code(), "audio.invalid_ui_prefs");
        let just_fits = json!({ "blob": "x".repeat(MAX_UI_PREFS_BYTES - 20) });
        assert!(validate(just_fits).is_ok());
    }

    #[test]
    fn a_damaged_value_in_a_file_becomes_an_empty_object() {
        assert!(from_value_lenient(Some(&json!(5))).is_empty());
        assert!(from_value_lenient(None).is_empty());
        let kept = from_value_lenient(Some(&json!({ "locale": "es" })));
        assert_eq!(kept[LOCALE_KEY], "es");
    }
}
