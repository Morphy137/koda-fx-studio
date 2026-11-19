//! The `.fspreset` file format of user presets:
//!
//! ```text
//! { "format": "fspreset", "version": 1, "name": "My voice", "created_at": "2026-11-11T10:20:30Z",
//!   "values": { "<parameter id>": <number | bool | option id>, .. },
//!   "chain_order": ["denoise", "gate", ..] }
//! ```
//!
//! Files are untrusted (they can be imported from anywhere), so parsing checks the format tag,
//! the version, the size and the nesting depth, and sanitises everything it keeps: values go
//! through the parameter registry (unknown ids dropped, floats clamped, missing ones defaulted)
//! and the order is repaired into a valid permutation.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::chain_order::ChainOrder;
use crate::error::ServiceError;
use crate::params::ParamValue;
use crate::presets::is_preserved_param;
use crate::registry::{ParamMap, registry};

/// Value of the `format` field.
pub const PRESET_FORMAT: &str = "fspreset";
/// The file version this build reads and writes.
pub const PRESET_VERSION: u64 = 1;
/// File extension, without the dot.
pub const PRESET_EXTENSION: &str = "fspreset";
/// Largest preset file that is read, in bytes.
pub const MAX_PRESET_FILE_BYTES: u64 = 64 * 1024;
/// Deepest JSON nesting accepted (a valid preset nests three levels).
pub const MAX_PRESET_JSON_DEPTH: usize = 6;
/// Longest preset name, in characters.
pub const MAX_PRESET_NAME_CHARS: usize = 60;
/// Longest `created_at` text kept, in characters.
const MAX_CREATED_AT_CHARS: usize = 40;

/// A validated, sanitised user preset.
#[derive(Debug, Clone, PartialEq)]
pub struct PresetFile {
    pub name: String,
    /// ISO 8601 UTC time of creation; empty when the file did not say.
    pub created_at: String,
    /// A complete map of every parameter except the preserved ones (the input gain).
    pub values: ParamMap,
    pub chain_order: ChainOrder,
}

impl PresetFile {
    /// A preset of the given chain values: the preserved parameters are left out, the rest is
    /// sanitised.
    pub(crate) fn new(
        name: String,
        created_at: String,
        chain: &ParamMap,
        chain_order: ChainOrder,
    ) -> Self {
        Self {
            name,
            created_at,
            values: values_without_preserved(registry().sanitize(chain)),
            chain_order,
        }
    }

    /// Parses and validates the contents of a preset file.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ServiceError> {
        if bytes.len() as u64 > MAX_PRESET_FILE_BYTES {
            return Err(ServiceError::PresetFileTooLarge {
                limit: MAX_PRESET_FILE_BYTES,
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
        if map.get("format").and_then(Value::as_str) != Some(PRESET_FORMAT) {
            return Err(ServiceError::InvalidPresetFile(
                "the file is not a Koda FX preset",
            ));
        }
        check_version(&map)?;
        let name = map
            .get("name")
            .and_then(Value::as_str)
            .and_then(normalize_name)
            .ok_or(ServiceError::InvalidPresetFile("the preset has no name"))?;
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
        let chain_order = map
            .get("chain_order")
            .and_then(Value::as_array)
            .map(|ids| {
                let ids: Vec<&str> = ids.iter().filter_map(Value::as_str).collect();
                ChainOrder::from_ids_lenient(&ids)
            })
            .unwrap_or_default();
        Ok(Self {
            name,
            created_at,
            values: values_without_preserved(registry().sanitize(&raw_values)),
            chain_order,
        })
    }

    /// The file contents.
    pub fn to_bytes(&self) -> Vec<u8> {
        let document = json!({
            "format": PRESET_FORMAT,
            "version": PRESET_VERSION,
            "name": self.name,
            "created_at": self.created_at,
            "values": self.values,
            "chain_order": self.chain_order.ids(),
        });
        serde_json::to_vec_pretty(&document).unwrap_or_default()
    }
}

fn check_version(map: &Map<String, Value>) -> Result<(), ServiceError> {
    match map.get("version").and_then(Value::as_u64) {
        Some(PRESET_VERSION) => Ok(()),
        Some(version) if version > PRESET_VERSION => {
            Err(ServiceError::UnsupportedPresetVersion(version))
        }
        _ => Err(ServiceError::InvalidPresetFile(
            "the file version is missing or invalid",
        )),
    }
}

fn values_without_preserved(mut values: ParamMap) -> ParamMap {
    values.retain(|id, _| !is_preserved_param(id));
    values
}

/// The nesting depth of `value`: 1 for a scalar, one more per enclosing array or object.
pub(crate) fn json_depth(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(json_depth).max().unwrap_or(0),
        Value::Object(map) => 1 + map.values().map(json_depth).max().unwrap_or(0),
        _ => 1,
    }
}

/// A usable display name: control characters become spaces, the ends are trimmed and the length
/// is capped. `None` when nothing is left.
pub(crate) fn normalize_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let trimmed: String = cleaned.trim().chars().take(MAX_PRESET_NAME_CHARS).collect();
    let trimmed = trimmed.trim_end().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::INPUT_GAIN_PARAM_ID;

    fn document(overrides: Value) -> Vec<u8> {
        let mut base = json!({
            "format": "fspreset",
            "version": 1,
            "name": "Test",
            "created_at": "2026-11-11T10:20:30Z",
            "values": { "compressor.ratio": 6.0 },
            "chain_order": ["limiter", "gate"],
        });
        if let (Value::Object(base), Value::Object(extra)) = (&mut base, overrides) {
            for (key, value) in extra {
                if value.is_null() {
                    base.remove(&key);
                } else {
                    base.insert(key, value);
                }
            }
        }
        serde_json::to_vec(&base).unwrap()
    }

    fn parse(overrides: Value) -> Result<PresetFile, ServiceError> {
        PresetFile::from_bytes(&document(overrides))
    }

    #[test]
    fn a_preset_saved_before_the_denoise_engine_existed_gets_the_standard_engine() {
        let preset = parse(json!({})).unwrap();
        assert_eq!(
            preset.values["denoise.engine"],
            ParamValue::Choice("standard".into())
        );
        let chosen = parse(json!({ "values": { "denoise.engine": "high_quality" } })).unwrap();
        assert_eq!(
            chosen.values["denoise.engine"],
            ParamValue::Choice("high_quality".into())
        );
    }

    #[test]
    fn a_valid_file_is_parsed_and_completed() {
        let preset = parse(json!({})).unwrap();
        assert_eq!(preset.name, "Test");
        assert_eq!(preset.created_at, "2026-11-11T10:20:30Z");
        assert_eq!(preset.values["compressor.ratio"], ParamValue::Float(6.0));
        let defaults = registry().defaults();
        let expected_count = defaults.keys().filter(|id| !is_preserved_param(id)).count();
        assert_eq!(preset.values["gate.hold_ms"], defaults["gate.hold_ms"]);
        assert_eq!(
            preset.values.len(),
            expected_count,
            "complete, without input gain or fx_* params"
        );
        assert_eq!(&preset.chain_order.ids()[..2], ["limiter", "gate"]);
    }

    #[test]
    fn the_input_gain_and_fx_params_are_never_part_of_a_preset() {
        let preset = parse(json!({
            "values": {
                INPUT_GAIN_PARAM_ID: 12.0,
                "fx_pitch.enabled": true,
                "fx_pitch.pitch_semitones": 6.0,
            }
        }))
        .unwrap();
        assert!(!preset.values.contains_key(INPUT_GAIN_PARAM_ID));
        assert!(!preset.values.keys().any(|id| is_preserved_param(id)));

        let mut source = registry().defaults();
        source.insert("fx_reverb.enabled".to_owned(), ParamValue::Bool(true));
        let captured = PresetFile::new(
            "Clean Capture".to_owned(),
            "2026-11-15T00:00:00Z".to_owned(),
            &source,
            ChainOrder::default(),
        );
        assert!(!captured.values.keys().any(|id| is_preserved_param(id)));
    }

    #[test]
    fn values_are_sanitised() {
        let preset = parse(json!({ "values": {
            "compressor.ratio": 1.0e9,
            "gate.threshold_db": "loud",
            "saturation.character": "fuzz",
            "limiter.enabled": 1,
            "nope.nothing": 3.0,
            "eq.band2.kind": "notch",
            "gate.enabled": null,
        } }))
        .unwrap();
        let defaults = registry().defaults();
        let ratio = &registry().descriptors()[registry().position("compressor.ratio").unwrap()];
        assert_eq!(
            preset.values["compressor.ratio"],
            ParamValue::Float(ratio.max)
        );
        assert_eq!(
            preset.values["gate.threshold_db"],
            defaults["gate.threshold_db"]
        );
        assert_eq!(
            preset.values["saturation.character"],
            defaults["saturation.character"]
        );
        assert_eq!(
            preset.values["limiter.enabled"],
            defaults["limiter.enabled"]
        );
        assert!(!preset.values.contains_key("nope.nothing"));
        assert_eq!(
            preset.values["eq.band2.kind"],
            ParamValue::Choice("notch".to_owned())
        );
        assert_eq!(preset.values["gate.enabled"], defaults["gate.enabled"]);
    }

    #[test]
    fn a_missing_order_means_the_default_order() {
        let preset = parse(json!({ "chain_order": null })).unwrap();
        assert_eq!(preset.chain_order, ChainOrder::default());
        let damaged = parse(json!({ "chain_order": ["bogus", "bogus"] })).unwrap();
        assert_eq!(damaged.chain_order, ChainOrder::default());
    }

    #[test]
    fn the_wrong_format_or_version_is_rejected_with_stable_codes() {
        let cases = [
            (json!({ "format": "other" }), "audio.invalid_preset_file"),
            (json!({ "format": 3 }), "audio.invalid_preset_file"),
            (json!({ "format": null }), "audio.invalid_preset_file"),
            (json!({ "version": null }), "audio.invalid_preset_file"),
            (json!({ "version": "1" }), "audio.invalid_preset_file"),
            (json!({ "version": 0 }), "audio.invalid_preset_file"),
            (json!({ "version": 2 }), "audio.unsupported_preset_version"),
            (json!({ "name": null }), "audio.invalid_preset_file"),
            (json!({ "name": "   " }), "audio.invalid_preset_file"),
            (json!({ "name": 5 }), "audio.invalid_preset_file"),
        ];
        for (overrides, code) in cases {
            let error = parse(overrides.clone()).unwrap_err();
            assert_eq!(error.code(), code, "{overrides}");
        }
    }

    #[test]
    fn broken_oversized_and_deeply_nested_files_are_rejected() {
        for bytes in [
            &b""[..],
            b"not json",
            b"[1, 2]",
            b"\"fspreset\"",
            b"{\"format\":\"fspreset\"",
        ] {
            let error = PresetFile::from_bytes(bytes).unwrap_err();
            assert_eq!(error.code(), "audio.invalid_preset_file");
        }
        let huge = vec![b' '; MAX_PRESET_FILE_BYTES as usize + 1];
        assert_eq!(
            PresetFile::from_bytes(&huge).unwrap_err().code(),
            "audio.preset_file_too_large"
        );
        let nested = format!("{}1{}", "[".repeat(5_000), "]".repeat(5_000));
        assert_eq!(
            PresetFile::from_bytes(nested.as_bytes())
                .unwrap_err()
                .code(),
            "audio.invalid_preset_file",
            "serde_json's own recursion limit also guards against a stack overflow"
        );
        let mut deep = json!({ "format": "fspreset", "version": 1, "name": "x" });
        deep["values"] = json!({ "a": { "b": { "c": { "d": { "e": { "f": 1 } } } } } });
        let error = PresetFile::from_bytes(&serde_json::to_vec(&deep).unwrap()).unwrap_err();
        assert_eq!(error.code(), "audio.invalid_preset_file");
    }

    #[test]
    fn names_are_normalised() {
        assert_eq!(normalize_name("  My voice \n").as_deref(), Some("My voice"));
        assert_eq!(normalize_name("a\tb").as_deref(), Some("a b"));
        assert_eq!(normalize_name(" \t "), None);
        let long = "x".repeat(MAX_PRESET_NAME_CHARS + 20);
        assert_eq!(
            normalize_name(&long).unwrap().chars().count(),
            MAX_PRESET_NAME_CHARS
        );
        assert_eq!(
            normalize_name("Voz de Ñandú ✓").as_deref(),
            Some("Voz de Ñandú ✓")
        );
    }

    #[test]
    fn serialising_and_parsing_round_trips() {
        let mut chain = registry().defaults();
        chain.insert("gate.threshold_db".to_owned(), ParamValue::Float(-48.5));
        let order = ChainOrder::from_ids_lenient(&["limiter", "saturation"]);
        let preset = PresetFile::new(
            "Round trip".to_owned(),
            "2026-01-02T03:04:05Z".to_owned(),
            &chain,
            order,
        );
        let text = String::from_utf8(preset.to_bytes()).unwrap();
        assert!(text.contains("\"format\": \"fspreset\""));
        assert!(text.contains("\"version\": 1"));
        assert_eq!(PresetFile::from_bytes(text.as_bytes()).unwrap(), preset);
    }
}
