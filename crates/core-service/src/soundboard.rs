//! Standalone soundboard library persistence.

use crate::storage::atomic_file::{LimitedReadError, read_limited, write_atomic};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// One stored sound reference. Availability is recalculated on load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundboardEntry {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    #[serde(default = "default_volume")]
    pub volume: f32,
    #[serde(default)]
    pub trim_start: f64,
    #[serde(default)]
    pub trim_end: Option<f64>,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub shortcut: Option<String>,
    #[serde(default)]
    pub available: bool,
}

fn default_volume() -> f32 {
    1.0
}
fn default_mode() -> String {
    "one_shot".to_owned()
}

impl Default for SoundboardEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            path: PathBuf::new(),
            volume: default_volume(),
            trim_start: 0.0,
            trim_end: None,
            mode: default_mode(),
            colour: None,
            shortcut: None,
            available: false,
        }
    }
}

/// A soundboard library.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundboardLibrary {
    pub entries: Vec<SoundboardEntry>,
}

#[derive(Serialize, Deserialize)]
struct Document {
    #[serde(default)]
    schema_version: u32,
    entries: Vec<SoundboardEntry>,
}

/// Stores the library separately from application settings.
pub struct SoundboardStore {
    path: PathBuf,
}

impl SoundboardStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join("soundboard.json"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> io::Result<SoundboardLibrary> {
        let bytes = match read_limited(&self.path, 4 * 1024 * 1024) {
            Ok(bytes) => bytes,
            Err(LimitedReadError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(SoundboardLibrary::default());
            }
            Err(LimitedReadError::Io(e)) => return Err(e),
            Err(LimitedReadError::TooLarge) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "library too large",
                ));
            }
        };
        let doc: Document = serde_json::from_slice(&bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if doc.schema_version > 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "unsupported soundboard schema version {}",
                    doc.schema_version
                ),
            ));
        }
        let mut library = SoundboardLibrary {
            entries: doc.entries,
        };
        for entry in &mut library.entries {
            entry.available = std::fs::File::open(&entry.path)
                .and_then(|file| file.metadata())
                .is_ok_and(|metadata| metadata.is_file());
        }
        Ok(library)
    }

    /// Refuses to replace an unreadable, malformed, oversized, or unsupported document.
    /// Callers must explicitly move such a file aside to start a new library.
    pub fn save(&self, library: &SoundboardLibrary) -> io::Result<()> {
        self.load()?;
        if library.entries.iter().any(|entry| {
            !entry.volume.is_finite()
                || !entry.trim_start.is_finite()
                || entry.trim_end.is_some_and(|end| !end.is_finite())
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "non-finite soundboard value",
            ));
        }
        let doc = Document {
            schema_version: 1,
            entries: library.entries.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&doc).map_err(io::Error::other)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "library too large",
            ));
        }
        write_atomic(&self.path, &bytes)
    }
}

// Serializes read-modify-write transactions across service instances in this process.
static LIBRARY_TRANSACTION: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl SoundboardStore {
    pub(crate) fn read_serialized(&self) -> io::Result<SoundboardLibrary> {
        let _guard = LIBRARY_TRANSACTION
            .lock()
            .map_err(|_| io::Error::other("soundboard lock poisoned"))?;
        self.load()
    }

    pub(crate) fn add_entry(&self, entry: SoundboardEntry) -> io::Result<()> {
        validate_entry(&entry)?;
        self.mutate(|library| {
            if library.entries.iter().any(|old| old.id == entry.id) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "soundboard ID already exists",
                ));
            }
            library.entries.push(entry);
            Ok(())
        })
    }

    pub(crate) fn update_entry(&self, entry: SoundboardEntry) -> io::Result<()> {
        validate_entry(&entry)?;
        self.mutate(|library| {
            let old = library
                .entries
                .iter_mut()
                .find(|old| old.id == entry.id)
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "soundboard ID not found")
                })?;
            *old = entry;
            Ok(())
        })
    }

    pub(crate) fn delete_entry(&self, id: &str) -> io::Result<()> {
        self.mutate(|library| {
            let index = library
                .entries
                .iter()
                .position(|entry| entry.id == id)
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "soundboard ID not found")
                })?;
            library.entries.remove(index);
            Ok(())
        })
    }

    fn mutate(
        &self,
        change: impl FnOnce(&mut SoundboardLibrary) -> io::Result<()>,
    ) -> io::Result<()> {
        let _guard = LIBRARY_TRANSACTION
            .lock()
            .map_err(|_| io::Error::other("soundboard lock poisoned"))?;
        let mut library = self.load()?;
        change(&mut library)?;
        self.save(&library)
    }
}

fn validate_entry(entry: &SoundboardEntry) -> io::Result<()> {
    if entry.id.trim().is_empty()
        || entry.name.trim().is_empty()
        || entry.path.as_os_str().is_empty()
        || !entry.volume.is_finite()
        || !(0.0..=1.0).contains(&entry.volume)
        || !entry.trim_start.is_finite()
        || entry.trim_start < 0.0
        || entry
            .trim_end
            .is_some_and(|end| !end.is_finite() || end <= entry.trim_start)
        || !matches!(entry.mode.as_str(), "one_shot" | "loop")
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid soundboard entry",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::atomic_file::test_support::TempDir;

    #[test]
    fn oversized_save_is_rejected_before_replacing_library() {
        let dir = TempDir::new();
        let store = SoundboardStore::new(dir.path());
        store.save(&SoundboardLibrary::default()).unwrap();
        let before = std::fs::read(store.path()).unwrap();
        let entry = SoundboardEntry {
            name: "x".repeat(4 * 1024 * 1024),
            ..Default::default()
        };
        assert!(
            store
                .save(&SoundboardLibrary {
                    entries: vec![entry]
                })
                .is_err()
        );
        assert_eq!(std::fs::read(store.path()).unwrap(), before);
    }

    #[test]
    fn save_rejects_nonfinite_values_without_damaging_the_existing_library() {
        let dir = TempDir::new();
        let store = SoundboardStore::new(dir.path());
        store.save(&SoundboardLibrary::default()).unwrap();
        let before = std::fs::read(store.path()).unwrap();
        let entry = SoundboardEntry {
            volume: f32::NAN,
            ..Default::default()
        };
        assert_eq!(
            store
                .save(&SoundboardLibrary {
                    entries: vec![entry]
                })
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(std::fs::read(store.path()).unwrap(), before);
    }

    #[test]
    fn legacy_unversioned_entries_get_defaults_and_current_fields_round_trip() {
        let dir = TempDir::new();
        let store = SoundboardStore::new(dir.path());
        std::fs::write(
            store.path(),
            br#"{"entries":[{"id":"a","name":"Old","path":"old.wav"}]}"#,
        )
        .unwrap();
        let mut library = store.load().unwrap();
        let entry = &mut library.entries[0];
        assert_eq!(entry.volume, 1.0);
        assert_eq!(entry.trim_start, 0.0);
        assert_eq!(entry.trim_end, None);
        assert_eq!(entry.mode, "one_shot");
        assert_eq!(entry.colour, None);
        assert_eq!(entry.shortcut, None);
        entry.volume = 0.5;
        entry.trim_start = 1.25;
        entry.trim_end = Some(2.5);
        entry.mode = "loop".into();
        entry.colour = Some("#123456".into());
        entry.shortcut = Some("Ctrl+1".into());
        store.save(&library).unwrap();
        assert_eq!(store.load().unwrap(), library);
    }

    #[test]
    fn availability_is_visible_in_serialized_entries() {
        let entry = SoundboardEntry {
            id: "1".into(),
            name: "sound".into(),
            path: "missing.wav".into(),
            available: false,
            ..Default::default()
        };
        assert_eq!(serde_json::to_value(entry).unwrap()["available"], false);
    }

    #[test]
    fn corrupt_document_cannot_be_silently_overwritten() {
        let dir = TempDir::new();
        let store = SoundboardStore::new(dir.path());
        let bad = b"{broken";
        std::fs::write(store.path(), bad).unwrap();
        assert_eq!(store.load().unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            store
                .save(&SoundboardLibrary::default())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(std::fs::read(store.path()).unwrap(), bad);
    }

    #[test]
    fn unsupported_versions_are_rejected_without_changing_the_file() {
        let dir = TempDir::new();
        let store = SoundboardStore::new(dir.path());
        for version in [2, 99] {
            let bytes = format!("{{\"schema_version\":{version},\"entries\":[]}}");
            std::fs::write(store.path(), &bytes).unwrap();
            assert_eq!(store.load().unwrap_err().kind(), io::ErrorKind::InvalidData);
            assert_eq!(std::fs::read_to_string(store.path()).unwrap(), bytes);
        }
    }

    #[test]
    fn entries_round_trip_and_availability_is_refreshed() {
        let dir = TempDir::new();
        let store = SoundboardStore::new(dir.path());
        let present = dir.path().join("present.wav");
        let missing = dir.path().join("missing.wav");
        std::fs::write(&present, b"arbitrary bytes").unwrap();
        let library = SoundboardLibrary {
            entries: vec![
                SoundboardEntry {
                    id: "1".into(),
                    name: "Present".into(),
                    path: present.clone(),
                    available: false,
                    ..Default::default()
                },
                SoundboardEntry {
                    id: "2".into(),
                    name: "Missing".into(),
                    path: missing.clone(),
                    available: true,
                    ..Default::default()
                },
            ],
        };
        store.save(&library).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.entries.len(), 2);
        assert_eq!(loaded.entries[0].path, present);
        assert!(loaded.entries[0].available);
        assert_eq!(loaded.entries[1].path, missing);
        assert!(!loaded.entries[1].available);
    }

    #[test]
    fn missing_library_is_empty_without_creating_a_file() {
        let dir = TempDir::new();
        let store = SoundboardStore::new(dir.path());
        let loaded = store.load().unwrap();
        assert!(loaded.entries.is_empty());
        assert!(!store.path().exists());
    }
}
