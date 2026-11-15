//! User changes to the built-in characters: an override of a built-in is a `.fscharacter` file
//! named after its factory id inside `characters\factory\`, and the built-ins the user deleted are
//! listed in `hidden.json` next to them.
//!
//! The overrides live in their own folder so they can never collide with a user character, whose
//! files sit one level up. A damaged override is ignored (the built-in values apply again) and a
//! damaged hidden list reads as empty, so neither can lose the built-in voices.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Value, json};

use super::atomic_file::{LimitedReadError, read_limited, write_atomic};
use super::character_file::{CHARACTER_EXTENSION, CharacterFile, MAX_CHARACTER_FILE_BYTES};
use super::timestamp::iso8601_utc;
use crate::characters::{CHARACTER_IDS, is_character};
use crate::error::ServiceError;
use crate::registry::ParamMap;

/// Name of the folder of overrides inside the characters folder.
const FACTORY_DIR_NAME: &str = "factory";
/// Name of the file that lists the deleted built-ins.
const HIDDEN_FILE_NAME: &str = "hidden.json";
/// Largest hidden list that is read, in bytes.
const MAX_HIDDEN_FILE_BYTES: u64 = 64 * 1024;

/// The overrides and the hidden list of the built-in characters.
#[derive(Debug, Clone)]
pub struct FactoryCharacterStore {
    dir: PathBuf,
}

impl FactoryCharacterStore {
    /// A store inside the application's data directory. Nothing is created until a write.
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir
                .join(super::CHARACTERS_DIR_NAME)
                .join(FACTORY_DIR_NAME),
        }
    }

    fn path_for(&self, id: &str) -> Result<PathBuf, ServiceError> {
        if !is_character(id) {
            return Err(ServiceError::UnknownCharacter(id.to_owned()));
        }
        Ok(self.dir.join(format!("{id}.{CHARACTER_EXTENSION}")))
    }

    /// The override of built-in `id`; `None` when there is none or it is unreadable.
    pub fn load(&self, id: &str) -> Option<CharacterFile> {
        let path = self.path_for(id).ok()?;
        match read_limited(&path, MAX_CHARACTER_FILE_BYTES) {
            Ok(bytes) => CharacterFile::from_bytes(&bytes).ok(),
            Err(LimitedReadError::TooLarge | LimitedReadError::Io(_)) => None,
        }
    }

    /// Stores `chain`'s `fx_*` values as the override of `id`. The name is kept from the existing
    /// override unless one is given; an override with no name of its own is stored under the id.
    pub fn save(
        &self,
        id: &str,
        name: Option<&str>,
        chain: &ParamMap,
        now: SystemTime,
    ) -> Result<CharacterFile, ServiceError> {
        let path = self.path_for(id)?;
        let existing = self.load(id);
        let created_at = existing
            .as_ref()
            .map_or_else(|| iso8601_utc(now), |file| file.created_at.clone());
        let name = name
            .map(str::to_owned)
            .or_else(|| existing.map(|file| file.name))
            .unwrap_or_else(|| id.to_owned());
        let file = CharacterFile::new(name, created_at, chain);
        write_atomic(&path, &file.to_bytes())
            .map_err(|error| ServiceError::io("save the character", &error))?;
        Ok(file)
    }

    /// Ids of the built-ins that have an override.
    pub fn overridden(&self) -> BTreeSet<String> {
        CHARACTER_IDS
            .iter()
            .filter(|id| self.load(id).is_some())
            .map(|id| (*id).to_owned())
            .collect()
    }

    /// Ids of the built-ins the user deleted.
    pub fn hidden(&self) -> BTreeSet<String> {
        let Ok(bytes) = read_limited(&self.dir.join(HIDDEN_FILE_NAME), MAX_HIDDEN_FILE_BYTES)
        else {
            return BTreeSet::new();
        };
        let Ok(Value::Object(document)) = serde_json::from_slice::<Value>(&bytes) else {
            return BTreeSet::new();
        };
        document
            .get("hidden")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|id| is_character(id))
            .map(str::to_owned)
            .collect()
    }

    /// Deletes built-in `id`: its override goes and it is added to the hidden list.
    pub fn hide(&self, id: &str) -> Result<(), ServiceError> {
        let path = self.path_for(id)?;
        let mut hidden = self.hidden();
        hidden.insert(id.to_owned());
        self.write_hidden(&hidden)?;
        remove_if_present(&path, "delete the character")
    }

    /// Removes every override and un-hides every built-in.
    pub fn restore_all(&self) -> Result<(), ServiceError> {
        for id in CHARACTER_IDS {
            let path = self.path_for(id)?;
            remove_if_present(&path, "restore the characters")?;
        }
        self.write_hidden(&BTreeSet::new())
    }

    fn write_hidden(&self, hidden: &BTreeSet<String>) -> Result<(), ServiceError> {
        let document = json!({ "hidden": hidden });
        let bytes = serde_json::to_vec_pretty(&document).unwrap_or_default();
        write_atomic(&self.dir.join(HIDDEN_FILE_NAME), &bytes)
            .map_err(|error| ServiceError::io("save the character", &error))
    }
}

fn remove_if_present(path: &Path, action: &'static str) -> Result<(), ServiceError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(ServiceError::io(action, &error))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::ParamValue;
    use crate::registry::registry;
    use crate::storage::atomic_file::test_support::TempDir;

    fn chain_with_pitch(semitones: f32) -> ParamMap {
        let mut chain = registry().defaults();
        chain.insert("fx_pitch.enabled".to_owned(), ParamValue::Bool(true));
        chain.insert(
            "fx_pitch.pitch_semitones".to_owned(),
            ParamValue::Float(semitones),
        );
        chain
    }

    #[test]
    fn an_override_is_saved_loaded_and_keeps_its_name_and_date() {
        let dir = TempDir::new();
        let store = FactoryCharacterStore::new(dir.path());
        assert!(store.load("robot").is_none());
        let now = SystemTime::now();
        store
            .save("robot", Some("Tin man"), &chain_with_pitch(1.0), now)
            .unwrap();
        let later = store
            .save("robot", None, &chain_with_pitch(2.0), now)
            .unwrap();
        assert_eq!(later.name, "Tin man");
        let loaded = store.load("robot").unwrap();
        assert_eq!(
            loaded.values["fx_pitch.pitch_semitones"],
            ParamValue::Float(2.0)
        );
        assert_eq!(
            store.overridden().into_iter().collect::<Vec<_>>(),
            ["robot"]
        );
    }

    #[test]
    fn hiding_removes_the_override_and_restoring_brings_everything_back() {
        let dir = TempDir::new();
        let store = FactoryCharacterStore::new(dir.path());
        let now = SystemTime::now();
        store
            .save("giant", None, &chain_with_pitch(1.0), now)
            .unwrap();
        store.hide("giant").unwrap();
        store.hide("ghost").unwrap();
        assert!(store.load("giant").is_none());
        assert_eq!(
            store.hidden().into_iter().collect::<Vec<_>>(),
            ["ghost", "giant"]
        );
        store.restore_all().unwrap();
        assert!(store.hidden().is_empty());
        assert!(store.overridden().is_empty());
    }

    #[test]
    fn unknown_ids_and_damaged_files_are_ignored() {
        let dir = TempDir::new();
        let store = FactoryCharacterStore::new(dir.path());
        assert_eq!(
            store.hide("wizard").unwrap_err().code(),
            "audio.unknown_character"
        );
        let folder = dir.path().join("characters").join("factory");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("robot.fscharacter"), b"{ not json").unwrap();
        fs::write(folder.join("hidden.json"), b"[1, 2").unwrap();
        assert!(store.load("robot").is_none());
        assert!(store.hidden().is_empty());
        fs::write(
            folder.join("hidden.json"),
            br#"{"hidden":["robot","wizard",7]}"#,
        )
        .unwrap();
        assert_eq!(store.hidden().into_iter().collect::<Vec<_>>(), ["robot"]);
    }
}
