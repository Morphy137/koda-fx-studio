//! The soundboard library file: `soundboard.json` next to the settings.
//!
//! ```text
//! { "schema_version": 1, "next_id": 7, "mix": {..}, "sounds": [ {..}, .. ] }
//! ```
//!
//! Loading never fails on content: a field that is missing or has the wrong type takes its
//! default, an entry without a file path is skipped, and a file that is not a usable document at
//! all is set aside as a `.bak` (nothing is overwritten) while an empty library is used.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::mix::SoundboardMix;
use super::model::{
    Analysis, DEFAULT_SOUND_VOLUME, FileStamp, MAX_LIBRARY_SOUNDS, MAX_SOUND_NAME_CHARS,
    MAX_SOUND_VOLUME, OVERVIEW_POINTS, SHORT_SOUND_MS, SOUND_COLOURS, SoundMode, SoundRecord,
    id_to_string, parse_id,
};
use crate::storage::atomic_file::{LimitedReadError, quarantine, read_limited};
use crate::storage::{MAX_SETTINGS_FILE_BYTES, StorageNotice};

/// Name of the library file inside the data directory.
pub const LIBRARY_FILE_NAME: &str = "soundboard.json";
/// The schema version this build writes.
const CURRENT_SCHEMA_VERSION: u64 = 1;
const NOTICE_RECOVERED: &str = "soundboard_recovered";
/// Name of a sound whose file name gives nothing usable.
pub(crate) const FALLBACK_SOUND_NAME: &str = "Sound";

/// Everything the library file holds.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Library {
    pub(crate) sounds: Vec<SoundRecord>,
    pub(crate) next_id: u32,
    pub(crate) mix: SoundboardMix,
}

/// Reads the library at `path`. A missing file is an empty library; a file that cannot be used
/// is moved aside and reported.
pub(crate) fn load(path: &Path, now: SystemTime) -> (Library, Option<StorageNotice>) {
    let bytes = match read_limited(path, MAX_SETTINGS_FILE_BYTES) {
        Ok(bytes) => bytes,
        Err(LimitedReadError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return (Library::default(), None);
        }
        Err(LimitedReadError::Io(error)) => return recover(path, &error.to_string(), now),
        Err(LimitedReadError::TooLarge) => {
            return recover(path, "the file is unreasonably large", now);
        }
    };
    match decode(&bytes) {
        Ok(library) => (library, None),
        Err(reason) => recover(path, &reason, now),
    }
}

fn recover(path: &Path, reason: &str, now: SystemTime) -> (Library, Option<StorageNotice>) {
    let backup_path = quarantine(path, now)
        .ok()
        .map(|moved| moved.display().to_string());
    let notice = StorageNotice {
        code: NOTICE_RECOVERED,
        backup_path,
        reason: reason.to_owned(),
    };
    (Library::default(), Some(notice))
}

/// Parses the text of a library file; the error says why the whole document is unusable.
pub(crate) fn decode(bytes: &[u8]) -> Result<Library, String> {
    if bytes.trim_ascii().is_empty() {
        return Ok(Library::default());
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let Value::Object(document) = value else {
        return Err("the document is not a JSON object".to_owned());
    };
    let version = document
        .get("schema_version")
        .and_then(Value::as_u64)
        .unwrap_or(CURRENT_SCHEMA_VERSION);
    if version > CURRENT_SCHEMA_VERSION {
        return Err(format!("written by schema version {version}"));
    }
    let mix = field(&document, "mix", SoundboardMix::default()).sanitised();
    let entries = document
        .get("sounds")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let sounds = sounds_from(entries);
    let next_id = next_free_id(&sounds, field(&document, "next_id", 0));
    Ok(Library {
        sounds,
        next_id,
        mix,
    })
}

/// The entries that can be used, with unique ids, in file order.
fn sounds_from(entries: &[Value]) -> Vec<SoundRecord> {
    let mut parsed: Vec<(Option<u32>, SoundRecord)> = entries
        .iter()
        .filter_map(Value::as_object)
        .filter_map(record_from)
        .take(MAX_LIBRARY_SOUNDS)
        .collect();
    let mut seen = HashSet::new();
    for (id, _) in &mut parsed {
        if id.is_some_and(|id| !seen.insert(id)) {
            *id = None;
        }
    }
    let mut next = parsed
        .iter()
        .filter_map(|(id, _)| *id)
        .max()
        .map_or(1, |max| max.saturating_add(1));
    parsed
        .into_iter()
        .map(|(id, mut record)| {
            record.id = id.unwrap_or_else(|| {
                let fresh = next;
                next = next.saturating_add(1);
                fresh
            });
            record
        })
        .collect()
}

fn record_from(map: &Map<String, Value>) -> Option<(Option<u32>, SoundRecord)> {
    let path: PathBuf = field::<String>(map, "path", String::new()).into();
    if path.as_os_str().is_empty() {
        return None;
    }
    let id = map.get("id").and_then(Value::as_str).and_then(parse_id);
    let name = field::<String>(map, "name", String::new());
    let name = clean_name(&name)
        .or_else(|| default_name(&path))
        .unwrap_or_else(|| FALLBACK_SOUND_NAME.to_owned());
    let volume = field(map, "volume", DEFAULT_SOUND_VOLUME);
    let trim_start_ms = field(map, "trim_start_ms", 0u32);
    let trim_end_ms =
        field::<Option<u32>>(map, "trim_end_ms", None).filter(|end| *end > trim_start_ms);
    let colour = map
        .get("colour")
        .and_then(Value::as_str)
        .filter(|colour| SOUND_COLOURS.contains(colour))
        .unwrap_or(SOUND_COLOURS[0])
        .to_owned();
    let shortcut = field::<Option<String>>(map, "shortcut", None);
    Some((
        id,
        SoundRecord {
            id: 0,
            name,
            path,
            volume: clamp_volume(volume),
            trim_start_ms,
            trim_end_ms,
            mode: field(map, "mode", SoundMode::default()),
            colour,
            shortcut,
            analysis: map.get("analysis").and_then(analysis_from),
        },
    ))
}

/// The stored analysis of a long sound, or `None` when it is missing or cannot be trusted (a
/// duration that does not make a long sound, an overview that is too big or out of range).
fn analysis_from(value: &Value) -> Option<Analysis> {
    let map = value.as_object()?;
    let duration_ms: u32 = field(map, "duration_ms", 0);
    let overview: Vec<f32> = field(map, "overview", Vec::new());
    let valid = duration_ms > SHORT_SOUND_MS
        && !overview.is_empty()
        && overview.len() <= OVERVIEW_POINTS
        && overview
            .iter()
            .all(|peak| peak.is_finite() && (0.0..=1.0).contains(peak));
    valid.then_some(())?;
    Some(Analysis {
        duration_ms,
        overview,
        stamp: FileStamp {
            bytes: map.get("file_bytes")?.as_u64()?,
            modified_ms: map.get("modified_ms")?.as_u64()?,
        },
    })
}

fn next_free_id(sounds: &[SoundRecord], stored: u32) -> u32 {
    let after_last = sounds
        .iter()
        .map(|sound| sound.id)
        .max()
        .map_or(1, |max| max.saturating_add(1));
    after_last.max(stored).max(1)
}

/// Reads `key` of `map` as a `T`, or `fallback` when it is missing or has the wrong type.
fn field<T: DeserializeOwned>(map: &Map<String, Value>, key: &str, fallback: T) -> T {
    map.get(key)
        .and_then(|value| T::deserialize(value).ok())
        .unwrap_or(fallback)
}

pub(crate) fn clamp_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, MAX_SOUND_VOLUME)
    } else {
        DEFAULT_SOUND_VOLUME
    }
}

/// A name trimmed and cut to the allowed length; `None` when nothing is left.
pub(crate) fn clean_name(name: &str) -> Option<String> {
    let trimmed: String = name.trim().chars().take(MAX_SOUND_NAME_CHARS).collect();
    let trimmed = trimmed.trim_end().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// The file name without its extension, as a default sound name.
pub(crate) fn default_name(path: &Path) -> Option<String> {
    path.file_stem()
        .and_then(|stem| clean_name(&stem.to_string_lossy()))
}

/// The bytes of the library file for `library`.
pub(crate) fn encode(library: &Library) -> Vec<u8> {
    let sounds: Vec<Value> = library
        .sounds
        .iter()
        .map(|sound| {
            json!({
                "id": id_to_string(sound.id),
                "name": sound.name,
                "path": sound.path.to_string_lossy(),
                "volume": sound.volume,
                "trim_start_ms": sound.trim_start_ms,
                "trim_end_ms": sound.trim_end_ms,
                "mode": sound.mode,
                "colour": sound.colour,
                "shortcut": sound.shortcut,
                "analysis": sound.analysis.as_ref().map(|analysis| json!({
                    "duration_ms": analysis.duration_ms,
                    "overview": analysis.overview,
                    "file_bytes": analysis.stamp.bytes,
                    "modified_ms": analysis.stamp.modified_ms,
                })),
            })
        })
        .collect();
    let document = json!({
        "schema_version": CURRENT_SCHEMA_VERSION,
        "next_id": library.next_id,
        "mix": library.mix,
        "sounds": sounds,
    });
    serde_json::to_vec_pretty(&document).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::atomic_file::test_support::TempDir;

    fn record(id: u32, name: &str) -> SoundRecord {
        SoundRecord {
            id,
            name: name.to_owned(),
            path: PathBuf::from(format!("C:/sounds/{name}.wav")),
            volume: 0.5,
            trim_start_ms: 100,
            trim_end_ms: Some(900),
            mode: SoundMode::Toggle,
            colour: "blue".to_owned(),
            shortcut: Some("Ctrl+Alt+1".to_owned()),
            analysis: None,
        }
    }

    #[test]
    fn a_library_round_trips() {
        let library = Library {
            sounds: vec![record(3, "airhorn"), record(9, "applause")],
            next_id: 12,
            mix: SoundboardMix {
                cable_volume: 0.5,
                monitor_volume: 2.0,
                monitor_enabled: true,
                duck_enabled: true,
                duck_depth_db: 18.0,
            },
        };
        assert_eq!(decode(&encode(&library)).unwrap(), library);
    }

    #[test]
    fn the_analysis_of_a_long_sound_round_trips_and_untrusted_ones_are_dropped() {
        let mut long = record(1, "long");
        long.analysis = Some(Analysis {
            duration_ms: 300_000,
            overview: vec![0.0, 0.5, 1.0],
            stamp: FileStamp {
                bytes: 4_096,
                modified_ms: 1_700_000_000_000,
            },
        });
        let library = Library {
            sounds: vec![long],
            next_id: 2,
            mix: SoundboardMix::default(),
        };
        assert_eq!(decode(&encode(&library)).unwrap(), library);

        let bad = decode(
            br#"{"sounds":[
                {"path":"a.wav","analysis":{"duration_ms":1000,"overview":[0.1],"file_bytes":1,"modified_ms":1}},
                {"path":"b.wav","analysis":{"duration_ms":120000,"overview":[2.0],"file_bytes":1,"modified_ms":1}},
                {"path":"c.wav","analysis":{"duration_ms":120000,"overview":[0.1]}},
                {"path":"d.wav","analysis":"nonsense"},
                {"path":"e.wav","analysis":{"duration_ms":120000,"overview":[0.1],"file_bytes":1,"modified_ms":1}}
            ]}"#,
        )
        .unwrap();
        let kept: Vec<bool> = bad.sounds.iter().map(|s| s.analysis.is_some()).collect();
        assert_eq!(kept, [false, false, false, false, true]);
    }

    #[test]
    fn missing_and_malformed_fields_take_defaults_and_unusable_entries_are_skipped() {
        let library = decode(
            br#"{"sounds":[
                {"path":"a.wav"},
                {"name":"no path"},
                {"id":"snd-4","path":"b.wav","name":"  ","volume":"loud","colour":"magenta","mode":"loop","trim_start_ms":500,"trim_end_ms":200},
                {"id":"snd-4","path":"c.wav","volume":99},
                5
            ]}"#,
        )
        .unwrap();
        assert_eq!(library.sounds.len(), 3);
        let first = &library.sounds[0];
        assert_eq!((first.name.as_str(), first.volume), ("a", 1.0));
        assert_eq!(first.colour, "accent");
        let second = &library.sounds[1];
        assert_eq!(second.id, 4);
        assert_eq!(second.name, "b");
        assert_eq!(second.mode, SoundMode::Loop);
        assert_eq!(
            second.trim_end_ms, None,
            "an end before the start is dropped"
        );
        let third = &library.sounds[2];
        assert_eq!(third.volume, MAX_SOUND_VOLUME);
        let ids: HashSet<u32> = library.sounds.iter().map(|sound| sound.id).collect();
        assert_eq!(ids.len(), 3, "ids are unique");
        assert!(library.next_id > 4);
    }

    #[test]
    fn a_missing_file_is_an_empty_library_and_an_old_document_has_default_mix() {
        let dir = TempDir::new();
        let path = dir.path().join(LIBRARY_FILE_NAME);
        let (library, notice) = load(&path, SystemTime::now());
        assert!(library.sounds.is_empty() && notice.is_none());
        assert!(!path.exists());
        let old = decode(br#"{"schema_version":1,"sounds":[]}"#).unwrap();
        assert_eq!(old.mix, SoundboardMix::default());
    }

    #[test]
    fn a_corrupt_or_newer_file_is_set_aside_not_overwritten() {
        for content in [&b"{ not json"[..], b"[1]", br#"{"schema_version":9}"#] {
            let dir = TempDir::new();
            let path = dir.path().join(LIBRARY_FILE_NAME);
            std::fs::write(&path, content).unwrap();
            let (library, notice) = load(&path, SystemTime::UNIX_EPOCH);
            assert!(library.sounds.is_empty());
            let notice = notice.unwrap();
            assert_eq!(notice.code, "soundboard_recovered");
            let backup = PathBuf::from(notice.backup_path.unwrap());
            assert_eq!(std::fs::read(backup).unwrap(), content);
            assert!(!path.exists());
        }
    }

    #[test]
    fn at_most_the_library_limit_is_read() {
        let entries: Vec<String> = (0..MAX_LIBRARY_SOUNDS + 5)
            .map(|index| format!(r#"{{"path":"s{index}.wav"}}"#))
            .collect();
        let text = format!(r#"{{"sounds":[{}]}}"#, entries.join(","));
        assert_eq!(
            decode(text.as_bytes()).unwrap().sounds.len(),
            MAX_LIBRARY_SOUNDS
        );
    }
}
