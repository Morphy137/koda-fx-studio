//! The `settings.json` document: its schema, migrations and tolerant parsing.
//!
//! ```text
//! { "schema_version": 1, "audio": {..}, "chain_order": [..], "behavior": {..}, "ui": {..},
//!   "last_session": {..} }
//! ```
//!
//! Loading never fails on content: unknown fields are ignored, missing or wrongly typed fields
//! take their defaults, and parameter values go through the registry (unknown ids dropped,
//! floats clamped). Only text that is not a JSON object at all is rejected, so that the caller
//! can set the file aside.
//!
//! **Adding schema version 2:** bump [`CURRENT_SCHEMA_VERSION`], write
//! `fn migrate_v1_to_v2(value: Value) -> Value` (it must set `schema_version` to 2) and append it
//! to [`MIGRATIONS`]. Old files then pass through every step in order.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::behavior::BehaviorSettings;
use crate::chain_order::ChainOrder;
use crate::last_session::LastSession;
use crate::params::ParamValue;
use crate::registry::ParamMap;
use crate::settings::AudioSettings;
use crate::shortcuts::ShortcutBindings;
use crate::ui_prefs;

/// The schema version this build writes.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;
const SCHEMA_VERSION_KEY: &str = "schema_version";

/// One step of the migration chain: upgrades a document by exactly one schema version.
pub(crate) type Migration = fn(Value) -> Value;

/// `MIGRATIONS[n]` upgrades schema version `n` to `n + 1`. Version 0 is "no version": an empty
/// file or a document without `schema_version`.
pub(crate) const MIGRATIONS: [Migration; CURRENT_SCHEMA_VERSION as usize] = [migrate_v0_to_v1];

/// Everything `settings.json` holds.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsFile {
    pub audio: AudioSettings,
    pub chain_order: ChainOrder,
    pub behavior: BehaviorSettings,
    pub shortcuts: ShortcutBindings,
    /// The frontend's preferences, opaque to the backend.
    pub ui: Map<String, Value>,
    /// What the application was doing when it last ran.
    pub last_session: LastSession,
}

impl Default for SettingsFile {
    fn default() -> Self {
        Self {
            audio: AudioSettings::default(),
            chain_order: ChainOrder::default(),
            behavior: BehaviorSettings::default(),
            shortcuts: ShortcutBindings::default(),
            ui: Map::new(),
            last_session: LastSession::default(),
        }
    }
}

/// Why a settings document was rejected as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParseError {
    /// Not valid JSON.
    Syntax(String),
    /// Valid JSON, but not an object.
    NotAnObject,
}

/// A parsed document and the schema version it was written with.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Parsed {
    pub(crate) file: SettingsFile,
    pub(crate) written_version: u64,
}

/// Parses the text of a settings file. Empty text is the oldest schema (version 0) and yields
/// defaults.
pub(crate) fn parse(bytes: &[u8]) -> Result<Parsed, ParseError> {
    let value = if bytes.trim_ascii().is_empty() {
        json!({})
    } else {
        serde_json::from_slice::<Value>(bytes)
            .map_err(|error| ParseError::Syntax(error.to_string()))?
    };
    if !value.is_object() {
        return Err(ParseError::NotAnObject);
    }
    let written_version = version_of(&value);
    let migrated = migrate(value, &MIGRATIONS);
    Ok(Parsed {
        file: SettingsFile::from_object(&migrated),
        written_version,
    })
}

fn version_of(value: &Value) -> u64 {
    value
        .get(SCHEMA_VERSION_KEY)
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

/// Runs the steps of `steps` that lie between the document's version and the end of the chain.
/// A document newer than the chain passes through untouched.
pub(crate) fn migrate(value: Value, steps: &[Migration]) -> Value {
    let from = usize::try_from(version_of(&value)).unwrap_or(usize::MAX);
    steps
        .iter()
        .skip(from)
        .fold(value, |document, step| step(document))
}

/// Version 0 (empty or unversioned) to version 1: adopts the document as it is, tolerant
/// parsing fills in everything the first schema defines.
fn migrate_v0_to_v1(mut value: Value) -> Value {
    if let Value::Object(map) = &mut value {
        map.insert(SCHEMA_VERSION_KEY.to_owned(), json!(1));
    }
    value
}

impl SettingsFile {
    /// Reads the fields of an already migrated document, one by one.
    pub(crate) fn from_object(value: &Value) -> Self {
        let chain_order = value
            .get("chain_order")
            .and_then(Value::as_array)
            .map(|ids| {
                let ids: Vec<&str> = ids.iter().filter_map(Value::as_str).collect();
                ChainOrder::from_ids_lenient(&ids)
            })
            .unwrap_or_default();
        Self {
            audio: audio_from_value(value.get("audio")),
            chain_order,
            behavior: BehaviorSettings::from_value_lenient(value.get("behavior")),
            shortcuts: ShortcutBindings::from_value_lenient(value.get("shortcuts")),
            ui: ui_prefs::from_value_lenient(value.get("ui")),
            last_session: LastSession::from_value_lenient(value.get("last_session")),
        }
    }

    /// The document as it is written to disk.
    pub fn to_json(&self) -> Value {
        let mut audio = serde_json::to_value(&self.audio).unwrap_or_default();
        if let Value::Object(map) = &mut audio {
            // Monitoring always starts off (like software mute), so it is never persisted.
            map.remove("monitor_enabled");
        }
        json!({
            SCHEMA_VERSION_KEY: CURRENT_SCHEMA_VERSION,
            "audio": audio,
            "chain_order": self.chain_order.ids(),
            "behavior": self.behavior,
            "shortcuts": self.shortcuts,
            "ui": self.ui,
            "last_session": self.last_session,
        })
    }
}

/// Reads `key` of `map` as a `T`, or `fallback` when it is missing or has the wrong type.
fn field<T: DeserializeOwned>(map: &Map<String, Value>, key: &str, fallback: T) -> T {
    map.get(key)
        .and_then(|value| T::deserialize(value).ok())
        .unwrap_or(fallback)
}

/// The audio settings in `value`, field by field, then sanitised through the registry.
fn audio_from_value(value: Option<&Value>) -> AudioSettings {
    let defaults = AudioSettings::default();
    let Some(Value::Object(map)) = value else {
        return defaults;
    };
    let chain = map
        .get("chain")
        .and_then(Value::as_object)
        .map_or_else(|| defaults.chain.clone(), chain_from_object);
    AudioSettings {
        capture_device_id: field(map, "capture_device_id", defaults.capture_device_id),
        cable_device_id: field(map, "cable_device_id", defaults.cable_device_id),
        monitor_device_id: field(map, "monitor_device_id", defaults.monitor_device_id),
        // Monitoring always starts off; any legacy `"monitor_enabled": true` on disk is ignored.
        monitor_enabled: defaults.monitor_enabled,
        monitor_gain_db: field(map, "monitor_gain_db", defaults.monitor_gain_db),
        feedback_auto_duck: field(map, "feedback_auto_duck", defaults.feedback_auto_duck),
        input_gain_db: defaults.input_gain_db,
        chain,
        preset: field(map, "preset", defaults.preset),
        character: field(map, "character", defaults.character),
        fx_enabled: field(map, "fx_enabled", defaults.fx_enabled),
    }
    .sanitized()
}

/// The parameter values of `object` that parse as values at all; the registry handles the rest.
fn chain_from_object(object: &Map<String, Value>) -> ParamMap {
    object
        .iter()
        .filter_map(|(id, value)| {
            ParamValue::deserialize(value)
                .ok()
                .map(|value| (id.clone(), value))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::INPUT_GAIN_PARAM_ID;
    use crate::registry::registry;

    fn parse_text(text: &str) -> Parsed {
        parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn empty_input_is_version_zero_and_yields_defaults() {
        for text in ["", "   \n\t "] {
            let parsed = parse_text(text);
            assert_eq!(parsed.written_version, 0);
            assert_eq!(parsed.file, SettingsFile::default());
        }
        assert_eq!(parse_text("{}").file, SettingsFile::default());
    }

    #[test]
    fn a_document_round_trips() {
        let mut file = SettingsFile::default();
        file.audio.capture_device_id = Some("mic".to_owned());
        file.audio.monitor_device_id = Some("headphones".to_owned());
        file.audio.monitor_enabled = true;
        file.audio.monitor_gain_db = -7.5;
        file.audio
            .chain
            .insert(INPUT_GAIN_PARAM_ID.to_owned(), ParamValue::Float(4.0));
        file.audio
            .chain
            .insert("gate.threshold_db".to_owned(), ParamValue::Float(-52.5));
        file.audio.preset = None;
        file.behavior = BehaviorSettings {
            start_engine_on_launch: false,
            resume_engine_state: false,
            launch_at_login: true,
            close_to_tray: false,
            start_minimized: true,
            silence_soundboard_when_muted: true,
        };
        file.last_session = LastSession {
            engine_running: Some(false),
            window: Some(crate::last_session::WindowGeometry {
                x: 10,
                y: 20,
                width: 1200,
                height: 800,
                maximized: false,
            }),
        };
        file.chain_order = ChainOrder::from_ids_lenient(&["limiter", "saturation", "eq", "gate"]);
        file.ui.insert("theme".to_owned(), json!("dark"));
        let text = serde_json::to_string_pretty(&file.to_json()).unwrap();
        let parsed = parse_text(&text);
        assert_eq!(parsed.written_version, 1);
        let mut expected = file;
        expected.audio.monitor_enabled = false;
        expected.audio = expected.audio.sanitized();
        assert_eq!(parsed.file, expected);
    }

    #[test]
    fn the_written_document_has_the_documented_shape() {
        let json = SettingsFile::default().to_json();
        assert_eq!(json["schema_version"], 1);
        assert!(json["audio"]["chain"].is_object());
        assert!(
            json["audio"].get("monitor_enabled").is_none(),
            "monitoring always starts off and is never persisted"
        );
        assert_eq!(json["chain_order"].as_array().unwrap().len(), 7);
        assert_eq!(json["behavior"]["start_engine_on_launch"], true);
        assert_eq!(json["shortcuts"]["next_character"], "Ctrl+Shift+F10");
        assert!(json["ui"].as_object().unwrap().is_empty());
        assert!(json.get("muted").is_none(), "the mute is never persisted");
    }

    #[test]
    fn old_settings_and_character_shortcuts_round_trip() {
        let old = parse_text(
            r#"{ "schema_version": 1,
                 "audio": { "capture_device_id": "mic", "preset": "podcast" },
                 "chain_order": ["denoise", "gate", "eq", "compressor", "deesser", "saturation", "limiter"] }"#,
        );
        assert_eq!(old.file.audio.character.as_deref(), Some("none"));
        assert!(old.file.audio.fx_enabled);
        assert_eq!(old.file.shortcuts, ShortcutBindings::default());

        let null_char = parse_text(r#"{ "audio": { "character": null, "fx_enabled": false } }"#);
        assert_eq!(null_char.file.audio.character, None);
        assert!(!null_char.file.audio.fx_enabled);

        let unknown_char = parse_text(r#"{ "audio": { "character": "wizard" } }"#);
        assert_eq!(unknown_char.file.audio.character, None);

        let mut custom = SettingsFile::default();
        custom.audio.character = Some("robot".to_owned());
        custom.audio.fx_enabled = false;
        custom.shortcuts = ShortcutBindings {
            next_character: Some("Ctrl+Shift+N".to_owned()),
            prev_character: None,
            toggle_fx: Some("F14".to_owned()),
            hold_fx: Some("F15".to_owned()),
            toggle_stream_mode: None,
            ..ShortcutBindings::default()
        };
        let bytes = serde_json::to_vec(&custom.to_json()).unwrap();
        let restored = parse(&bytes).unwrap().file;
        assert_eq!(restored.audio.character.as_deref(), Some("robot"));
        assert!(!restored.audio.fx_enabled);
        assert_eq!(restored.shortcuts, custom.shortcuts);
    }

    #[test]
    fn legacy_monitor_enabled_true_loads_without_error_and_starts_off() {
        let parsed = parse_text(
            r#"{ "schema_version": 1,
                 "audio": {
                     "monitor_enabled": true,
                     "monitor_device_id": "headphones",
                     "monitor_gain_db": -9.5
                 } }"#,
        );
        assert!(!parsed.file.audio.monitor_enabled);
        assert_eq!(
            parsed.file.audio.monitor_device_id.as_deref(),
            Some("headphones")
        );
        assert_eq!(parsed.file.audio.monitor_gain_db, -9.5);
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_ones_defaulted() {
        let parsed = parse_text(
            r#"{ "schema_version": 1, "mystery": 1,
                 "audio": { "capture_device_id": "mic", "extra": true },
                 "behavior": { "close_to_tray": false, "future": 2 } }"#,
        );
        assert_eq!(parsed.file.audio.capture_device_id.as_deref(), Some("mic"));
        assert_eq!(parsed.file.audio.chain, AudioSettings::default().chain);
        assert!(!parsed.file.behavior.close_to_tray);
        assert!(parsed.file.behavior.start_engine_on_launch);
        assert_eq!(parsed.file.chain_order, ChainOrder::default());
        assert!(parsed.file.ui.is_empty());
    }

    #[test]
    fn wrongly_typed_fields_fall_back_one_by_one() {
        let parsed = parse_text(
            r#"{ "audio": { "capture_device_id": 7, "monitor_enabled": "yes",
                            "monitor_gain_db": -3.0, "cable_device_id": "cable" },
                 "behavior": "nope", "chain_order": "nope", "ui": [1] }"#,
        );
        let audio = &parsed.file.audio;
        assert_eq!(audio.capture_device_id, None);
        assert!(!audio.monitor_enabled);
        assert_eq!(audio.monitor_gain_db, -3.0);
        assert_eq!(audio.cable_device_id.as_deref(), Some("cable"));
        assert_eq!(parsed.file.behavior, BehaviorSettings::default());
        assert_eq!(parsed.file.chain_order, ChainOrder::default());
        assert!(parsed.file.ui.is_empty());
    }

    #[test]
    fn chain_values_are_sanitised_through_the_registry() {
        let parsed = parse_text(
            r#"{ "audio": { "chain": {
                "compressor.ratio": 4.0,
                "gate.threshold_db": -9999.0,
                "limiter.enabled": "yes",
                "saturation.character": "fuzz",
                "obsolete.thing": 1.0,
                "eq.band1.gain_db": [1, 2] },
              "preset": "does_not_exist" } }"#,
        );
        let chain = &parsed.file.audio.chain;
        let defaults = registry().defaults();
        assert_eq!(chain.len(), defaults.len());
        assert!(!chain.contains_key("obsolete.thing"));
        assert_eq!(chain["compressor.ratio"], ParamValue::Float(4.0));
        let threshold =
            &registry().descriptors()[registry().position("gate.threshold_db").unwrap()];
        assert_eq!(chain["gate.threshold_db"], ParamValue::Float(threshold.min));
        assert_eq!(chain["limiter.enabled"], defaults["limiter.enabled"]);
        assert_eq!(
            chain["saturation.character"],
            defaults["saturation.character"]
        );
        assert_eq!(chain["eq.band1.gain_db"], defaults["eq.band1.gain_db"]);
        assert_eq!(parsed.file.audio.preset, None);
    }

    #[test]
    fn a_damaged_chain_order_is_repaired() {
        let parsed = parse_text(r#"{ "chain_order": ["limiter", "bogus", 5, "gate", "gate"] }"#);
        let ids = parsed.file.chain_order.ids();
        assert_eq!(&ids[..2], ["limiter", "gate"]);
        assert_eq!(ids.len(), 7);
    }

    #[test]
    fn text_that_is_not_an_object_is_rejected() {
        assert!(matches!(parse(b"{ nope"), Err(ParseError::Syntax(_))));
        assert_eq!(parse(b"[1,2]").unwrap_err(), ParseError::NotAnObject);
        assert_eq!(parse(b"\"text\"").unwrap_err(), ParseError::NotAnObject);
        assert_eq!(parse(b"null").unwrap_err(), ParseError::NotAnObject);
        assert!(matches!(
            parse(&[0xff, 0xfe, 0x00]),
            Err(ParseError::Syntax(_))
        ));
    }

    #[test]
    fn a_newer_document_is_read_tolerantly_and_reports_its_version() {
        let parsed =
            parse_text(r#"{ "schema_version": 99, "behavior": { "start_minimized": true } }"#);
        assert_eq!(parsed.written_version, 99);
        assert!(parsed.file.behavior.start_minimized);
    }

    fn fake_v1_to_v2(mut value: Value) -> Value {
        value["schema_version"] = json!(2);
        value["added_in_v2"] = json!(true);
        value
    }

    fn fake_v2_to_v3(mut value: Value) -> Value {
        value["schema_version"] = json!(3);
        value["added_in_v3"] = json!(value["added_in_v2"].clone());
        value
    }

    #[test]
    fn the_migration_chain_runs_every_step_from_the_written_version() {
        let steps: [Migration; 3] = [migrate_v0_to_v1, fake_v1_to_v2, fake_v2_to_v3];
        let from_nothing = migrate(json!({}), &steps);
        assert_eq!(from_nothing["schema_version"], 3);
        assert_eq!(from_nothing["added_in_v3"], true);
        let from_v1 = migrate(json!({ "schema_version": 1 }), &steps);
        assert_eq!(from_v1["schema_version"], 3);
        let from_v2 = migrate(json!({ "schema_version": 2, "added_in_v2": false }), &steps);
        assert_eq!(from_v2["added_in_v3"], false);
        let current = migrate(json!({ "schema_version": 3 }), &steps);
        assert!(current.get("added_in_v2").is_none(), "no step runs twice");
        let newer = migrate(json!({ "schema_version": 4 }), &steps);
        assert_eq!(newer["schema_version"], 4);
    }

    #[test]
    fn the_registered_chain_ends_at_the_current_version() {
        let migrated = migrate(json!({}), &MIGRATIONS);
        assert_eq!(migrated["schema_version"], CURRENT_SCHEMA_VERSION);
        assert_eq!(MIGRATIONS.len(), CURRENT_SCHEMA_VERSION as usize);
    }
}
