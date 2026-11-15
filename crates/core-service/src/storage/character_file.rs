//! The `.fscharacter` file format of user characters (saved voices):
//!
//! ```text
//! { "format": "fscharacter", "version": 1, "name": "My voice", "created_at": "2026-11-11T10:20:30Z",
//!   "values": { "<fx parameter id>": <number | bool | option id>, .. } }
//! ```
//!
//! A character holds only `fx_*` parameters. Parsing is as defensive as for presets: the format
//! tag, version, size and nesting are checked, values go through the parameter registry (unknown
//! ids dropped, floats clamped, missing ones defaulted, non-`fx_*` ids ignored).

use serde::Deserialize;
use serde_json::{Value, json};

use super::preset_file::{
    MAX_PRESET_FILE_BYTES, MAX_PRESET_JSON_DEPTH, json_depth, normalize_name,
};
use crate::error::ServiceError;
use crate::modules::is_fx_param;
use crate::params::ParamValue;
use crate::registry::{ParamMap, registry};

/// Value of the `format` field.
pub const CHARACTER_FORMAT: &str = "fscharacter";
/// The file version this build reads and writes.
pub const CHARACTER_VERSION: u64 = 1;
/// File extension, without the dot.
pub const CHARACTER_EXTENSION: &str = "fscharacter";
/// Largest character file that is read, in bytes.
pub const MAX_CHARACTER_FILE_BYTES: u64 = MAX_PRESET_FILE_BYTES;
/// Longest `created_at` text kept, in characters.
const MAX_CREATED_AT_CHARS: usize = 40;

/// A validated, sanitised user character.
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterFile {
    pub name: String,
    /// ISO 8601 UTC time of creation; empty when the file did not say.
    pub created_at: String,
    /// A complete map of every `fx_*` parameter.
    pub values: ParamMap,
}

impl CharacterFile {
    /// A character of the `fx_*` values found in `chain`.
    pub(crate) fn new(name: String, created_at: String, chain: &ParamMap) -> Self {
        Self {
            name,
            created_at,
            values: fx_values(chain),
        }
    }

    /// Parses and validates the contents of a character file.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ServiceError> {
        if bytes.len() as u64 > MAX_CHARACTER_FILE_BYTES {
            return Err(ServiceError::PresetFileTooLarge {
                limit: MAX_CHARACTER_FILE_BYTES,
            });
        }
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|_| ServiceError::InvalidPresetFile("the file is not valid JSON"))?;
        if json_depth(&value) > MAX_PRESET_JSON_DEPTH {
            return Err(ServiceError::InvalidPresetFile(
                "the JSON is nested too deeply",
            ));
        }
        let Value::Object(map) = value else {
            return Err(ServiceError::InvalidPresetFile(
                "the document is not an object",
            ));
        };
        if map.get("format").and_then(Value::as_str) != Some(CHARACTER_FORMAT) {
            return Err(ServiceError::InvalidPresetFile(
                "the file is not a Fifine Studio character",
            ));
        }
        match map.get("version").and_then(Value::as_u64) {
            Some(CHARACTER_VERSION) => {}
            Some(version) if version > CHARACTER_VERSION => {
                return Err(ServiceError::UnsupportedPresetVersion(version));
            }
            _ => {
                return Err(ServiceError::InvalidPresetFile(
                    "the file version is missing or invalid",
                ));
            }
        }
        let name = map
            .get("name")
            .and_then(Value::as_str)
            .and_then(normalize_name)
            .ok_or(ServiceError::InvalidPresetFile("the character has no name"))?;
        let created_at = map
            .get("created_at")
            .and_then(Value::as_str)
            .filter(|text| text.chars().count() <= MAX_CREATED_AT_CHARS)
            .unwrap_or_default()
            .to_owned();
        let raw_values: ParamMap = map
            .get("values")
            .and_then(Value::as_object)
            .map(|object| {
                object
                    .iter()
                    .filter_map(|(id, value)| {
                        ParamValue::deserialize(value)
                            .ok()
                            .map(|value| (id.clone(), value))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            name,
            created_at,
            values: fx_values(&raw_values),
        })
    }

    /// The file contents.
    pub fn to_bytes(&self) -> Vec<u8> {
        let document = json!({
            "format": CHARACTER_FORMAT,
            "version": CHARACTER_VERSION,
            "name": self.name,
            "created_at": self.created_at,
            "values": self.values,
        });
        serde_json::to_vec_pretty(&document).unwrap_or_default()
    }
}

/// The sanitised `fx_*` part of `values` (parameters it lacks take their default).
fn fx_values(values: &ParamMap) -> ParamMap {
    let mut clean = registry().sanitize(values);
    clean.retain(|id, _| is_fx_param(id));
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(overrides: Value) -> Vec<u8> {
        let mut base = json!({
            "format": "fscharacter",
            "version": 1,
            "name": "Test",
            "created_at": "2026-11-11T10:20:30Z",
            "values": {},
        });
        if let (Some(base), Value::Object(extra)) = (base.as_object_mut(), overrides) {
            base.extend(extra);
        }
        base.to_string().into_bytes()
    }

    #[test]
    fn a_character_round_trips_through_bytes() {
        let mut chain = registry().defaults();
        chain.insert("fx_pitch.enabled".to_owned(), ParamValue::Bool(true));
        chain.insert(
            "fx_pitch.pitch_semitones".to_owned(),
            ParamValue::Float(3.0),
        );
        chain.insert("gate.threshold_db".to_owned(), ParamValue::Float(-30.0));
        let file = CharacterFile::new("Mine".to_owned(), "2026-11-11T10:20:30Z".to_owned(), &chain);
        assert!(file.values.keys().all(|id| is_fx_param(id)));
        assert!(!file.values.contains_key("gate.threshold_db"));
        let parsed = CharacterFile::from_bytes(&file.to_bytes()).unwrap();
        assert_eq!(parsed, file);
        assert_eq!(
            parsed.values["fx_pitch.pitch_semitones"],
            ParamValue::Float(3.0)
        );
    }

    #[test]
    fn values_are_clamped_unknown_ids_dropped_and_missing_ones_defaulted() {
        let bytes = document(json!({ "values": {
            "fx_pitch.pitch_semitones": 900.0,
            "fx_future.thing": 1.0,
            "gate.threshold_db": -10.0,
            "fx_reverb.mix": "not a number",
        }}));
        let parsed = CharacterFile::from_bytes(&bytes).unwrap();
        let defaults = registry().defaults();
        let (_, clamped) = registry()
            .validate("fx_pitch.pitch_semitones", &ParamValue::Float(900.0))
            .unwrap();
        assert_eq!(parsed.values["fx_pitch.pitch_semitones"], clamped);
        assert!(!parsed.values.contains_key("fx_future.thing"));
        assert!(!parsed.values.contains_key("gate.threshold_db"));
        assert_eq!(parsed.values["fx_reverb.mix"], defaults["fx_reverb.mix"]);
        assert_eq!(parsed.values["fx_delay.mix"], defaults["fx_delay.mix"]);
    }

    #[test]
    fn bad_documents_are_refused() {
        assert!(CharacterFile::from_bytes(b"not json").is_err());
        assert!(CharacterFile::from_bytes(b"[]").is_err());
        assert!(CharacterFile::from_bytes(&document(json!({ "format": "fspreset" }))).is_err());
        assert!(CharacterFile::from_bytes(&document(json!({ "name": "   " }))).is_err());
        assert!(CharacterFile::from_bytes(&document(json!({ "version": 2 }))).is_err());
        assert!(CharacterFile::from_bytes(&document(json!({ "version": "1" }))).is_err());
        let huge = vec![b' '; MAX_CHARACTER_FILE_BYTES as usize + 1];
        assert!(CharacterFile::from_bytes(&huge).is_err());
    }
}
