//! Backend access to the UI dictionaries, for the few strings the backend itself shows: the tray
//! menu and tooltip, and the file dialogs. The JSON files are the frontend's own and are embedded
//! at compile time, so the backend and the UI can never disagree.

use std::sync::OnceLock;

use serde_json::Value;

const ENGLISH: &str = include_str!("../../../app/src/lib/i18n/locales/en.json");
const SPANISH: &str = include_str!("../../../app/src/lib/i18n/locales/es.json");

/// The locale used when none is stored or the stored one is not supported.
pub const DEFAULT_LOCALE: &str = "en";
/// Every locale the application ships.
pub const SUPPORTED_LOCALES: [&str; 2] = ["en", "es"];

/// The tray and dialog keys the backend reads; both dictionaries must define all of them.
pub const BACKEND_KEYS: [&str; 12] = [
    "tray.show_window",
    "tray.hide_window",
    "tray.mute",
    "tray.stream_mode",
    "tray.presets",
    "tray.start_engine",
    "tray.stop_engine",
    "tray.quit",
    "tray.tooltip.app",
    "tray.tooltip.engine_running",
    "tray.tooltip.engine_stopped",
    "tray.tooltip.muted",
];
/// Key of the label of the preset file type in the file dialogs.
pub const PRESET_FILTER_KEY: &str = "audio.preset_file_filter";
/// Key of the label of the audio file type in the soundboard file dialog.
pub const SOUND_FILTER_KEY: &str = "audio.sound_file_filter";
/// Key of the label of the VB-Cable driver pack in the first-run file dialog.
pub const PACK_FILTER_KEY: &str = "setup.cable.pack_filter";

struct Dictionaries {
    english: Value,
    spanish: Value,
}

fn dictionaries() -> &'static Dictionaries {
    static DICTIONARIES: OnceLock<Dictionaries> = OnceLock::new();
    DICTIONARIES.get_or_init(|| Dictionaries {
        english: serde_json::from_str(ENGLISH).unwrap_or(Value::Null),
        spanish: serde_json::from_str(SPANISH).unwrap_or(Value::Null),
    })
}

/// The supported locale closest to `raw` (`es`, `es-MX`, `ES_ar` give `es`; anything else `en`).
pub fn normalize(raw: &str) -> &'static str {
    let language = raw
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    SUPPORTED_LOCALES
        .iter()
        .copied()
        .find(|supported| *supported == language)
        .unwrap_or(DEFAULT_LOCALE)
}

fn lookup<'a>(dictionary: &'a Value, key: &str) -> Option<&'a str> {
    key.split('.')
        .try_fold(dictionary, |node, part| node.get(part))
        .and_then(Value::as_str)
}

/// The text for `key` in `locale`; falls back to English, then to the key itself.
pub fn translate(locale: &str, key: &str) -> String {
    let dictionaries = dictionaries();
    let primary = match normalize(locale) {
        "es" => &dictionaries.spanish,
        _ => &dictionaries.english,
    };
    lookup(primary, key)
        .or_else(|| lookup(&dictionaries.english, key))
        .unwrap_or(key)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::list_presets;

    fn defined(dictionary: &Value, key: &str) -> bool {
        lookup(dictionary, key).is_some_and(|text| !text.is_empty())
    }

    #[test]
    fn every_backend_key_exists_in_both_locales() {
        let dictionaries = dictionaries();
        for (name, dictionary) in [("en", &dictionaries.english), ("es", &dictionaries.spanish)] {
            for key in BACKEND_KEYS {
                assert!(defined(dictionary, key), "{name}: missing `{key}`");
            }
            assert!(
                defined(dictionary, PRESET_FILTER_KEY),
                "{name}: filter label"
            );
            for preset in list_presets() {
                let key = format!("audio.preset.{preset}");
                assert!(defined(dictionary, &key), "{name}: missing `{key}`");
            }
        }
    }

    #[test]
    fn the_locales_differ_where_they_should() {
        assert_eq!(translate("en", "tray.quit"), "Quit Koda FX");
        assert_ne!(translate("es", "tray.quit"), translate("en", "tray.quit"));
        assert!(translate("es", "tray.show_window").contains("ventana"));
    }

    #[test]
    fn locales_are_normalised() {
        assert_eq!(normalize("es"), "es");
        assert_eq!(normalize("ES"), "es");
        assert_eq!(normalize("es-MX"), "es");
        assert_eq!(normalize("es_AR"), "es");
        assert_eq!(normalize("en-GB"), "en");
        assert_eq!(normalize("fr"), "en");
        assert_eq!(normalize(""), "en");
    }

    #[test]
    fn an_unknown_key_falls_back_to_itself() {
        assert_eq!(translate("es", "tray.no_such_key"), "tray.no_such_key");
        assert_eq!(translate("fr", "tray.quit"), translate("en", "tray.quit"));
    }
}
