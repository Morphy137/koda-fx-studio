//! User characters: one `.fscharacter` file per saved voice inside `characters\`.
//!
//! The id is `user:<slug>` (the same shape as a user preset id, in its own domain) and the slug is
//! the file stem, so ids never change on rename and can never equal a factory id, which has no
//! colon. Factory characters are not stored here, so a damaged file never affects them.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::atomic_file::{LimitedReadError, read_limited, write_atomic};
use super::character_file::{CHARACTER_EXTENSION, CharacterFile, MAX_CHARACTER_FILE_BYTES};
use super::preset_file::normalize_name;
use super::timestamp::iso8601_utc;
use super::user_presets::{
    USER_PRESET_ID_PREFIX, is_valid_slug, parse_user_preset_id, same_name, slugify,
};
use crate::error::ServiceError;
use crate::registry::ParamMap;

/// Most numbered variants tried when a slug is taken.
const MAX_UNIQUE_ATTEMPTS: u32 = 999;
/// Most user characters listed.
const MAX_LISTED_CHARACTERS: usize = 200;

/// A user character as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserCharacterInfo {
    /// `user:<slug>`.
    pub id: String,
    pub name: String,
}

/// True when `id` has the shape of a user character id (it may or may not exist).
pub fn is_user_character_id(id: &str) -> bool {
    parse_user_preset_id(id).is_some()
}

/// The directory of user characters.
#[derive(Debug, Clone)]
pub struct UserCharacterStore {
    dir: PathBuf,
}

impl UserCharacterStore {
    /// A store inside the application's data directory. Nothing is created until a save.
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join(super::CHARACTERS_DIR_NAME),
        }
    }

    fn path_for_slug(&self, slug: &str) -> PathBuf {
        self.dir.join(format!("{slug}.{CHARACTER_EXTENSION}"))
    }

    fn path_for_id(&self, id: &str) -> Result<PathBuf, ServiceError> {
        parse_user_preset_id(id)
            .map(|slug| self.path_for_slug(slug))
            .ok_or_else(|| ServiceError::UnknownCharacter(id.to_owned()))
    }

    /// True when a character file with this id exists.
    pub fn exists(&self, id: &str) -> bool {
        self.path_for_id(id).is_ok_and(|path| path.is_file())
    }

    /// Every valid character, sorted by name. Unreadable or invalid files are skipped.
    pub fn list(&self) -> Vec<UserCharacterInfo> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut characters: Vec<UserCharacterInfo> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| self.info_of(&entry.path()))
            .take(MAX_LISTED_CHARACTERS)
            .collect();
        characters
            .sort_by_cached_key(|character| (character.name.to_lowercase(), character.id.clone()));
        characters
    }

    fn info_of(&self, path: &Path) -> Option<UserCharacterInfo> {
        let is_character_file =
            path.extension().and_then(|extension| extension.to_str()) == Some(CHARACTER_EXTENSION);
        let slug = path.file_stem().and_then(|stem| stem.to_str())?;
        if !is_character_file || !is_valid_slug(slug) || !path.is_file() {
            return None;
        }
        let bytes = read_limited(path, MAX_CHARACTER_FILE_BYTES).ok()?;
        let character = CharacterFile::from_bytes(&bytes).ok()?;
        Some(UserCharacterInfo {
            id: format!("{USER_PRESET_ID_PREFIX}{slug}"),
            name: character.name,
        })
    }

    /// Reads and validates the character `id`.
    pub fn load(&self, id: &str) -> Result<CharacterFile, ServiceError> {
        let path = self.path_for_id(id)?;
        match read_limited(&path, MAX_CHARACTER_FILE_BYTES) {
            Ok(bytes) => CharacterFile::from_bytes(&bytes),
            Err(LimitedReadError::TooLarge) => Err(ServiceError::PresetFileTooLarge {
                limit: MAX_CHARACTER_FILE_BYTES,
            }),
            Err(LimitedReadError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(ServiceError::UnknownCharacter(id.to_owned()))
            }
            Err(LimitedReadError::Io(error)) => Err(ServiceError::io("read the character", &error)),
        }
    }

    /// Saves the `fx_*` values of `chain` as a new character called `name`. The name must be new
    /// (case-insensitively); the id gets a numeric suffix if its slug is taken.
    pub fn create(
        &self,
        name: &str,
        chain: &ParamMap,
        now: SystemTime,
    ) -> Result<UserCharacterInfo, ServiceError> {
        let name = normalize_name(name).ok_or(ServiceError::InvalidPresetName)?;
        self.ensure_name_is_free(&name, None)?;
        let file = CharacterFile::new(name, iso8601_utc(now), chain);
        let slug = self.unique_slug(&slugify(&file.name))?;
        self.write(&format!("{USER_PRESET_ID_PREFIX}{slug}"), &file)
    }

    /// Changes the display name of character `id`; its id stays.
    pub fn rename(&self, id: &str, name: &str) -> Result<UserCharacterInfo, ServiceError> {
        let name = normalize_name(name).ok_or(ServiceError::InvalidPresetName)?;
        let mut file = self.load(id)?;
        self.ensure_name_is_free(&name, Some(id))?;
        file.name = name;
        self.write(id, &file)
    }

    /// Replaces the values of character `id` with the `fx_*` values of `chain`; name, id and
    /// creation time stay.
    pub fn overwrite(&self, id: &str, chain: &ParamMap) -> Result<UserCharacterInfo, ServiceError> {
        let existing = self.load(id)?;
        let file = CharacterFile::new(existing.name, existing.created_at, chain);
        self.write(id, &file)
    }

    /// Deletes character `id`.
    pub fn delete(&self, id: &str) -> Result<(), ServiceError> {
        let path = self.path_for_id(id)?;
        fs::remove_file(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ServiceError::UnknownCharacter(id.to_owned())
            } else {
                ServiceError::io("delete the character", &error)
            }
        })
    }

    fn write(&self, id: &str, file: &CharacterFile) -> Result<UserCharacterInfo, ServiceError> {
        let path = self.path_for_id(id)?;
        write_atomic(&path, &file.to_bytes())
            .map_err(|error| ServiceError::io("save the character", &error))?;
        Ok(UserCharacterInfo {
            id: id.to_owned(),
            name: file.name.clone(),
        })
    }

    fn unique_slug(&self, base: &str) -> Result<String, ServiceError> {
        if !self.path_for_slug(base).exists() {
            return Ok(base.to_owned());
        }
        (2..=MAX_UNIQUE_ATTEMPTS)
            .map(|number| format!("{base}-{number}"))
            .find(|candidate| !self.path_for_slug(candidate).exists())
            .ok_or_else(|| ServiceError::PresetNameConflict(base.to_owned()))
    }

    pub(crate) fn ensure_name_is_free(
        &self,
        name: &str,
        except_id: Option<&str>,
    ) -> Result<(), ServiceError> {
        let taken = self.list().iter().any(|character| {
            Some(character.id.as_str()) != except_id && same_name(&character.name, name)
        });
        if taken {
            Err(ServiceError::PresetNameConflict(name.to_owned()))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::ParamValue;
    use crate::registry::registry;
    use crate::storage::CHARACTERS_DIR_NAME;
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
    fn characters_are_created_listed_loaded_renamed_and_deleted() {
        let dir = TempDir::new();
        let store = UserCharacterStore::new(dir.path());
        let now = SystemTime::now();
        let created = store
            .create("Deep Voice", &chain_with_pitch(-4.0), now)
            .unwrap();
        assert_eq!(created.id, "user:deep-voice");
        assert!(store.exists(&created.id));
        assert_eq!(store.list(), vec![created.clone()]);
        let loaded = store.load(&created.id).unwrap();
        assert_eq!(
            loaded.values["fx_pitch.pitch_semitones"],
            ParamValue::Float(-4.0)
        );

        let renamed = store.rename(&created.id, "Basement").unwrap();
        assert_eq!(renamed.id, created.id);
        assert_eq!(store.list()[0].name, "Basement");

        store.delete(&created.id).unwrap();
        assert!(store.list().is_empty());
        assert_eq!(
            store.delete(&created.id).unwrap_err().code(),
            "audio.unknown_character"
        );
    }

    #[test]
    fn names_are_validated_and_must_be_unique() {
        let dir = TempDir::new();
        let store = UserCharacterStore::new(dir.path());
        let chain = chain_with_pitch(1.0);
        let now = SystemTime::now();
        assert_eq!(
            store.create("  ", &chain, now).unwrap_err().code(),
            "audio.invalid_preset_name"
        );
        let first = store.create("Echo", &chain, now).unwrap();
        assert_eq!(
            store.create("echo", &chain, now).unwrap_err().code(),
            "audio.preset_name_conflict"
        );
        let second = store.create("Echo!", &chain, now).unwrap();
        assert_eq!(second.id, "user:echo-2");
        assert_eq!(
            store.rename(&second.id, "ECHO").unwrap_err().code(),
            "audio.preset_name_conflict"
        );
        // Renaming a character to its own name in another case is allowed.
        assert!(store.rename(&first.id, "ECHO").is_ok());
    }

    #[test]
    fn factory_ids_and_unsafe_ids_never_resolve_to_a_file() {
        let dir = TempDir::new();
        let store = UserCharacterStore::new(dir.path());
        for id in ["none", "robot", "user:../x", "user:", "user:con", "../x"] {
            assert!(!store.exists(id), "{id}");
            assert_eq!(
                store.load(id).unwrap_err().code(),
                "audio.unknown_character",
                "{id}"
            );
        }
        // A character called like a factory one gets a prefixed id, so it cannot shadow it.
        let created = store
            .create("Robot", &chain_with_pitch(1.0), SystemTime::now())
            .unwrap();
        assert_eq!(created.id, "user:robot");
        assert!(!crate::characters::is_character(&created.id));
    }

    #[test]
    fn corrupt_files_are_skipped_without_hiding_the_good_ones() {
        let dir = TempDir::new();
        let store = UserCharacterStore::new(dir.path());
        let good = store
            .create("Good", &chain_with_pitch(1.0), SystemTime::now())
            .unwrap();
        let folder = dir.path().join(CHARACTERS_DIR_NAME);
        fs::write(folder.join("broken.fscharacter"), b"{ not json").unwrap();
        fs::write(
            folder.join("wrong.fscharacter"),
            br#"{"format":"fspreset"}"#,
        )
        .unwrap();
        fs::write(folder.join("notes.txt"), b"hello").unwrap();
        assert_eq!(store.list(), vec![good]);
        assert!(store.exists("user:broken"));
        assert!(store.load("user:broken").is_err());
    }
}
