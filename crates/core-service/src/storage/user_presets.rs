//! User presets: one `.fspreset` file per preset inside `presets\`.
//!
//! A preset's id is `user:<slug>` where the slug is also the file stem, so ids never change when a
//! preset is renamed. Slugs are restricted to `a-z`, `0-9` and `-` (and Windows device names are
//! refused), which makes an id safe to turn into a path.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::atomic_file::{LimitedReadError, read_limited, write_atomic};
use super::preset_file::{
    MAX_PRESET_FILE_BYTES, MAX_PRESET_NAME_CHARS, PRESET_EXTENSION, PresetFile, normalize_name,
};
use super::timestamp::iso8601_utc;
use crate::chain_order::ChainOrder;
use crate::error::ServiceError;
use crate::registry::ParamMap;

/// Prefix that tells a user preset id from a factory one.
pub const USER_PRESET_ID_PREFIX: &str = "user:";

/// Longest slug generated from a name, in characters.
const MAX_SLUG_CHARS: usize = 48;
/// Longest slug accepted in an id (room for the `-N` uniqueness suffix).
const MAX_ID_SLUG_CHARS: usize = 64;
/// Slug used when a name has no usable character.
const FALLBACK_SLUG: &str = "preset";
/// Appended to a slug that would be a Windows device name (`con.fspreset` opens the console).
const RESERVED_SUFFIX: &str = "-preset";
/// Most numbered variants tried when a slug or a name is taken.
const MAX_UNIQUE_ATTEMPTS: u32 = 999;
/// Most user presets listed.
const MAX_LISTED_PRESETS: usize = 500;
const WINDOWS_DEVICE_NAMES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// A user preset as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserPresetInfo {
    /// `user:<slug>`.
    pub id: String,
    pub name: String,
}

/// The slug of a user preset id, if `id` is a well-formed one.
pub(crate) fn parse_user_preset_id(id: &str) -> Option<&str> {
    id.strip_prefix(USER_PRESET_ID_PREFIX)
        .filter(|slug| is_valid_slug(slug))
}

/// True when `id` has the shape of a user preset id (it may or may not exist).
pub fn is_user_preset_id(id: &str) -> bool {
    parse_user_preset_id(id).is_some()
}

pub(crate) fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= MAX_ID_SLUG_CHARS
        && slug.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
        && !is_windows_device_name(slug)
}

fn is_windows_device_name(slug: &str) -> bool {
    let numbered = |prefix: &str| {
        slug.strip_prefix(prefix)
            .is_some_and(|number| matches!(number.as_bytes(), [b'1'..=b'9']))
    };
    WINDOWS_DEVICE_NAMES.contains(&slug) || numbered("com") || numbered("lpt")
}

/// Folds the accented letters of Spanish and the common Latin ones to plain ASCII.
fn fold_to_ascii(character: char) -> Option<char> {
    match character {
        'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' => Some('a'),
        'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => Some('e'),
        'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => Some('i'),
        'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ò' | 'Ö' | 'Ô' => Some('o'),
        'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => Some('u'),
        'ñ' | 'Ñ' => Some('n'),
        'ç' | 'Ç' => Some('c'),
        _ => None,
    }
}

/// The file-safe slug of a display name: lower-case ASCII letters and digits separated by single
/// hyphens.
pub(crate) fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for character in name.chars() {
        let folded = fold_to_ascii(character).unwrap_or(character);
        if folded.is_ascii_alphanumeric() {
            slug.push(folded.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(MAX_SLUG_CHARS);
    let mut slug = slug.trim_end_matches('-').to_owned();
    if slug.is_empty() {
        slug = FALLBACK_SLUG.to_owned();
    }
    if is_windows_device_name(&slug) {
        slug.push_str(RESERVED_SUFFIX);
    }
    slug
}

/// Writes a preset to a file chosen by the user (atomically).
pub fn export_preset_file(preset: &PresetFile, destination: &Path) -> Result<(), ServiceError> {
    write_atomic(destination, &preset.to_bytes())
        .map_err(|error| ServiceError::io("export the preset", &error))
}

pub(crate) fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The directory of user presets.
#[derive(Debug, Clone)]
pub struct UserPresetStore {
    dir: PathBuf,
}

impl UserPresetStore {
    /// A store inside the application's data directory. Nothing is created until a save.
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join(super::PRESETS_DIR_NAME),
        }
    }

    fn path_for_slug(&self, slug: &str) -> PathBuf {
        self.dir.join(format!("{slug}.{PRESET_EXTENSION}"))
    }

    fn path_for_id(&self, id: &str) -> Result<PathBuf, ServiceError> {
        parse_user_preset_id(id)
            .map(|slug| self.path_for_slug(slug))
            .ok_or_else(|| ServiceError::UnknownPreset(id.to_owned()))
    }

    /// True when a preset file with this id exists.
    pub fn exists(&self, id: &str) -> bool {
        self.path_for_id(id).is_ok_and(|path| path.is_file())
    }

    /// Every valid preset, sorted by name. Unreadable or invalid files are skipped.
    pub fn list(&self) -> Vec<UserPresetInfo> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut presets: Vec<UserPresetInfo> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| self.info_of(&entry.path()))
            .take(MAX_LISTED_PRESETS)
            .collect();
        presets.sort_by_cached_key(|preset| (preset.name.to_lowercase(), preset.id.clone()));
        presets
    }

    fn info_of(&self, path: &Path) -> Option<UserPresetInfo> {
        let is_preset_file =
            path.extension().and_then(|extension| extension.to_str()) == Some(PRESET_EXTENSION);
        let slug = path.file_stem().and_then(|stem| stem.to_str())?;
        if !is_preset_file || !is_valid_slug(slug) || !path.is_file() {
            return None;
        }
        let bytes = read_limited(path, MAX_PRESET_FILE_BYTES).ok()?;
        let preset = PresetFile::from_bytes(&bytes).ok()?;
        Some(UserPresetInfo {
            id: format!("{USER_PRESET_ID_PREFIX}{slug}"),
            name: preset.name,
        })
    }

    /// Reads and validates the preset `id`.
    pub fn load(&self, id: &str) -> Result<PresetFile, ServiceError> {
        let path = self.path_for_id(id)?;
        match read_limited(&path, MAX_PRESET_FILE_BYTES) {
            Ok(bytes) => PresetFile::from_bytes(&bytes),
            Err(LimitedReadError::TooLarge) => Err(ServiceError::PresetFileTooLarge {
                limit: MAX_PRESET_FILE_BYTES,
            }),
            Err(LimitedReadError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(ServiceError::UnknownPreset(id.to_owned()))
            }
            Err(LimitedReadError::Io(error)) => Err(ServiceError::io("read the preset", &error)),
        }
    }

    /// Saves `chain` and `order` as a new preset called `name`. The name must be new
    /// (case-insensitively); the id gets a numeric suffix if its slug is taken.
    pub fn create(
        &self,
        name: &str,
        chain: &ParamMap,
        order: ChainOrder,
        now: SystemTime,
    ) -> Result<UserPresetInfo, ServiceError> {
        let name = normalize_name(name).ok_or(ServiceError::InvalidPresetName)?;
        self.ensure_name_is_free(&name, None)?;
        let preset = PresetFile::new(name, iso8601_utc(now), chain, order);
        self.write_new(&preset)
    }

    /// Replaces the values and the order of preset `id`, keeping its name and creation time.
    pub fn overwrite(
        &self,
        id: &str,
        chain: &ParamMap,
        order: ChainOrder,
    ) -> Result<UserPresetInfo, ServiceError> {
        let existing = self.load(id)?;
        let preset = PresetFile::new(existing.name, existing.created_at, chain, order);
        self.write_existing(id, &preset)
    }

    /// Changes the display name of preset `id`; its id stays.
    pub fn rename(&self, id: &str, name: &str) -> Result<UserPresetInfo, ServiceError> {
        let name = normalize_name(name).ok_or(ServiceError::InvalidPresetName)?;
        let mut preset = self.load(id)?;
        self.ensure_name_is_free(&name, Some(id))?;
        preset.name = name;
        self.write_existing(id, &preset)
    }

    /// Deletes preset `id`.
    pub fn delete(&self, id: &str) -> Result<(), ServiceError> {
        let path = self.path_for_id(id)?;
        fs::remove_file(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ServiceError::UnknownPreset(id.to_owned())
            } else {
                ServiceError::io("delete the preset", &error)
            }
        })
    }

    /// Reads, validates and sanitises a preset file chosen by the user and stores it as a new
    /// preset. A name that is already taken gets a number (`Name (2)`).
    pub fn import_from(
        &self,
        source: &Path,
        now: SystemTime,
    ) -> Result<UserPresetInfo, ServiceError> {
        let bytes = match read_limited(source, MAX_PRESET_FILE_BYTES) {
            Ok(bytes) => bytes,
            Err(LimitedReadError::TooLarge) => {
                return Err(ServiceError::PresetFileTooLarge {
                    limit: MAX_PRESET_FILE_BYTES,
                });
            }
            Err(LimitedReadError::Io(error)) => {
                return Err(ServiceError::io("read the preset file", &error));
            }
        };
        let mut preset = PresetFile::from_bytes(&bytes)?;
        preset.name = self.free_name(&preset.name);
        if preset.created_at.is_empty() {
            preset.created_at = iso8601_utc(now);
        }
        self.write_new(&preset)
    }

    fn write_new(&self, preset: &PresetFile) -> Result<UserPresetInfo, ServiceError> {
        let slug = self.unique_slug(&slugify(&preset.name))?;
        let id = format!("{USER_PRESET_ID_PREFIX}{slug}");
        self.write_existing(&id, preset)
    }

    fn write_existing(
        &self,
        id: &str,
        preset: &PresetFile,
    ) -> Result<UserPresetInfo, ServiceError> {
        let path = self.path_for_id(id)?;
        write_atomic(&path, &preset.to_bytes())
            .map_err(|error| ServiceError::io("save the preset", &error))?;
        Ok(UserPresetInfo {
            id: id.to_owned(),
            name: preset.name.clone(),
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
        let taken = self
            .list()
            .iter()
            .any(|preset| Some(preset.id.as_str()) != except_id && same_name(&preset.name, name));
        if taken {
            Err(ServiceError::PresetNameConflict(name.to_owned()))
        } else {
            Ok(())
        }
    }

    /// `name`, or `name (2)`, `name (3)`... when a preset already has it.
    fn free_name(&self, name: &str) -> String {
        let taken: Vec<String> = self.list().into_iter().map(|preset| preset.name).collect();
        if !taken.iter().any(|existing| same_name(existing, name)) {
            return name.to_owned();
        }
        for number in 2..=MAX_UNIQUE_ATTEMPTS {
            let suffix = format!(" ({number})");
            let room = MAX_PRESET_NAME_CHARS.saturating_sub(suffix.chars().count());
            let base: String = name.chars().take(room).collect();
            let candidate = format!("{}{suffix}", base.trim_end());
            if !taken.iter().any(|existing| same_name(existing, &candidate)) {
                return candidate;
            }
        }
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::params::ParamValue;
    use crate::registry::registry;
    use crate::storage::atomic_file::test_support::TempDir;

    fn store(dir: &TempDir) -> UserPresetStore {
        UserPresetStore::new(&dir.path().join("KodaFX"))
    }

    fn chain_with(ratio: f32) -> ParamMap {
        let mut chain = registry().defaults();
        chain.insert("compressor.ratio".to_owned(), ParamValue::Float(ratio));
        chain
    }

    fn create(store: &UserPresetStore, name: &str, ratio: f32) -> UserPresetInfo {
        store
            .create(
                name,
                &chain_with(ratio),
                ChainOrder::default(),
                SystemTime::UNIX_EPOCH,
            )
            .unwrap()
    }

    #[test]
    fn slugs_are_file_safe() {
        assert_eq!(slugify("My Voice"), "my-voice");
        assert_eq!(slugify("  Voz de Ñandú!! "), "voz-de-nandu");
        assert_eq!(slugify("a/b\\c:d*e"), "a-b-c-d-e");
        assert_eq!(slugify("../../etc/passwd"), "etc-passwd");
        assert_eq!(slugify("✓✓✓"), FALLBACK_SLUG);
        assert_eq!(slugify(""), FALLBACK_SLUG);
        assert!(slugify(&"x".repeat(200)).len() <= MAX_SLUG_CHARS);
        for name in ["con", "CON", "Nul", "aux", "prn", "com1", "LPT9"] {
            let slug = slugify(name);
            assert!(slug.ends_with(RESERVED_SUFFIX), "{name} -> {slug}");
            assert!(is_valid_slug(&slug));
        }
        assert_eq!(slugify("com10"), "com10");
        assert_eq!(slugify("console"), "console");
    }

    #[test]
    fn only_well_formed_ids_reach_the_file_system() {
        assert_eq!(parse_user_preset_id("user:my-voice"), Some("my-voice"));
        for bad in [
            "natural",
            "user:",
            "user:../secret",
            "user:a/b",
            "user:a\\b",
            "user:UPPER",
            "user:con",
            "user:lpt1",
            "user:with space",
            "user:é",
            "USER:x",
        ] {
            assert_eq!(parse_user_preset_id(bad), None, "{bad}");
        }
        assert!(parse_user_preset_id(&format!("user:{}", "a".repeat(65))).is_none());
        assert!(is_user_preset_id("user:ok"));
        assert!(!is_user_preset_id("podcast"));
    }

    #[test]
    fn create_then_list_load_and_delete() {
        let dir = TempDir::new();
        let store = store(&dir);
        assert!(store.list().is_empty());
        let info = create(&store, "My Voice", 6.0);
        assert_eq!(info.id, "user:my-voice");
        assert_eq!(info.name, "My Voice");
        assert!(store.exists(&info.id));
        assert_eq!(store.list(), vec![info.clone()]);
        let loaded = store.load(&info.id).unwrap();
        assert_eq!(loaded.values["compressor.ratio"], ParamValue::Float(6.0));
        assert_eq!(loaded.created_at, "1970-01-01T00:00:00Z");
        store.delete(&info.id).unwrap();
        assert!(store.list().is_empty());
        assert_eq!(
            store.delete(&info.id).unwrap_err().code(),
            "audio.unknown_preset"
        );
        assert_eq!(
            store.load(&info.id).unwrap_err().code(),
            "audio.unknown_preset"
        );
    }

    #[test]
    fn the_list_is_sorted_by_name_ignoring_case() {
        let dir = TempDir::new();
        let store = store(&dir);
        for name in ["zebra", "Apple", "mango"] {
            create(&store, name, 2.0);
        }
        let names: Vec<String> = store.list().into_iter().map(|preset| preset.name).collect();
        assert_eq!(names, ["Apple", "mango", "zebra"]);
    }

    #[test]
    fn slugs_stay_unique_when_different_names_collide() {
        let dir = TempDir::new();
        let store = store(&dir);
        let first = create(&store, "My Voice", 2.0);
        let second = create(&store, "my voice!", 3.0);
        let third = create(&store, "MY-VOICE", 4.0);
        assert_eq!(first.id, "user:my-voice");
        assert_eq!(second.id, "user:my-voice-2");
        assert_eq!(third.id, "user:my-voice-3");
        assert_eq!(store.list().len(), 3);
    }

    #[test]
    fn a_name_already_in_use_is_a_conflict() {
        let dir = TempDir::new();
        let store = store(&dir);
        create(&store, "Studio", 2.0);
        let error = store
            .create(
                " studio ",
                &chain_with(3.0),
                ChainOrder::default(),
                SystemTime::now(),
            )
            .unwrap_err();
        assert_eq!(error.code(), "audio.preset_name_conflict");
        let blank = store
            .create(
                "   ",
                &chain_with(3.0),
                ChainOrder::default(),
                SystemTime::now(),
            )
            .unwrap_err();
        assert_eq!(blank.code(), "audio.invalid_preset_name");
        assert_eq!(store.list().len(), 1);
    }

    #[test]
    fn overwrite_replaces_values_and_order_but_keeps_name_and_id() {
        let dir = TempDir::new();
        let store = store(&dir);
        let info = create(&store, "Voice", 2.0);
        let order = ChainOrder::from_ids_lenient(&["limiter", "gate"]);
        let again = store
            .overwrite(&info.id, &chain_with(8.0), order.clone())
            .unwrap();
        assert_eq!(again, info);
        let loaded = store.load(&info.id).unwrap();
        assert_eq!(loaded.values["compressor.ratio"], ParamValue::Float(8.0));
        assert_eq!(loaded.chain_order, order, "a preset can carry an order");
        assert_eq!(loaded.created_at, "1970-01-01T00:00:00Z");
        assert_eq!(
            store
                .overwrite("user:missing", &chain_with(1.5), ChainOrder::default())
                .unwrap_err()
                .code(),
            "audio.unknown_preset"
        );
    }

    #[test]
    fn rename_changes_the_name_not_the_id_and_checks_conflicts() {
        let dir = TempDir::new();
        let store = store(&dir);
        let first = create(&store, "First", 2.0);
        create(&store, "Second", 3.0);
        let renamed = store.rename(&first.id, "Primero").unwrap();
        assert_eq!(renamed.id, first.id);
        assert_eq!(renamed.name, "Primero");
        assert_eq!(store.load(&first.id).unwrap().name, "Primero");
        assert_eq!(
            store.rename(&first.id, "SECOND").unwrap_err().code(),
            "audio.preset_name_conflict"
        );
        assert_eq!(
            store.rename(&first.id, " ").unwrap_err().code(),
            "audio.invalid_preset_name"
        );
        // Renaming to its own name (different case) is not a conflict.
        assert_eq!(store.rename(&first.id, "PRIMERO").unwrap().name, "PRIMERO");
        assert_eq!(
            store.rename("user:ghost", "x").unwrap_err().code(),
            "audio.unknown_preset"
        );
    }

    #[test]
    fn export_then_import_round_trips_through_a_file() {
        let dir = TempDir::new();
        let store = store(&dir);
        let order = ChainOrder::from_ids_lenient(&["saturation", "eq"]);
        let info = store
            .create(
                "Portable",
                &chain_with(7.0),
                order.clone(),
                SystemTime::UNIX_EPOCH,
            )
            .unwrap();
        let original = store.load(&info.id).unwrap();
        let exported = dir.path().join("somewhere").join("portable.fspreset");
        export_preset_file(&original, &exported).unwrap();
        // Importing next to the original renames it, never overwrites it.
        let imported = store.import_from(&exported, SystemTime::now()).unwrap();
        assert_eq!(imported.name, "Portable (2)");
        assert_eq!(imported.id, "user:portable-2");
        let copy = store.load(&imported.id).unwrap();
        assert_eq!(copy.values, original.values);
        assert_eq!(copy.chain_order, order);
        assert_eq!(copy.created_at, original.created_at);
        // Into an empty store the name stays.
        let other_dir = TempDir::new();
        let other = UserPresetStore::new(&other_dir.path().join("KodaFX"));
        assert_eq!(
            other
                .import_from(&exported, SystemTime::now())
                .unwrap()
                .name,
            "Portable"
        );
    }

    #[test]
    fn imports_are_validated() {
        let dir = TempDir::new();
        let store = store(&dir);
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            fs::write(&path, bytes).unwrap();
            path
        };
        let bad = [
            (
                "garbage.fspreset",
                b"{ nope".to_vec(),
                "audio.invalid_preset_file",
            ),
            (
                "wrong-format.fspreset",
                json!({ "format": "other", "version": 1, "name": "x" })
                    .to_string()
                    .into_bytes(),
                "audio.invalid_preset_file",
            ),
            (
                "future.fspreset",
                json!({ "format": "fspreset", "version": 9, "name": "x" })
                    .to_string()
                    .into_bytes(),
                "audio.unsupported_preset_version",
            ),
            (
                "huge.fspreset",
                vec![b' '; MAX_PRESET_FILE_BYTES as usize + 1],
                "audio.preset_file_too_large",
            ),
        ];
        for (file, bytes, code) in bad {
            let path = write(file, &bytes);
            assert_eq!(
                store
                    .import_from(&path, SystemTime::now())
                    .unwrap_err()
                    .code(),
                code,
                "{file}"
            );
        }
        let missing = store
            .import_from(&dir.path().join("missing.fspreset"), SystemTime::now())
            .unwrap_err();
        assert_eq!(missing.code(), "audio.settings_io");
        assert!(store.list().is_empty(), "a failed import stores nothing");
    }

    #[test]
    fn an_import_is_sanitised() {
        let dir = TempDir::new();
        let store = store(&dir);
        let path = dir.path().join("wild.fspreset");
        fs::write(
            &path,
            json!({
                "format": "fspreset", "version": 1, "name": "Wild",
                "values": { "compressor.ratio": 9.9e9, "bogus.id": 1.0 },
                "chain_order": ["limiter", "limiter", "nope"],
            })
            .to_string(),
        )
        .unwrap();
        let info = store.import_from(&path, SystemTime::now()).unwrap();
        let loaded = store.load(&info.id).unwrap();
        let ratio = &registry().descriptors()[registry().position("compressor.ratio").unwrap()];
        assert_eq!(
            loaded.values["compressor.ratio"],
            ParamValue::Float(ratio.max)
        );
        assert!(!loaded.values.contains_key("bogus.id"));
        assert_eq!(loaded.chain_order.ids()[0], "limiter");
        assert_eq!(loaded.chain_order.ids().len(), 7);
        assert!(!loaded.created_at.is_empty(), "the import stamps a time");
    }

    #[test]
    fn invalid_files_in_the_directory_are_not_listed() {
        let dir = TempDir::new();
        let store = store(&dir);
        create(&store, "Good", 2.0);
        let presets_dir = dir.path().join("KodaFX").join("presets");
        fs::write(presets_dir.join("broken.fspreset"), b"{").unwrap();
        fs::write(presets_dir.join("notes.txt"), b"hello").unwrap();
        fs::write(presets_dir.join("Bad Name.fspreset"), b"{}").unwrap();
        fs::create_dir(presets_dir.join("folder.fspreset")).unwrap();
        let names: Vec<String> = store.list().into_iter().map(|preset| preset.name).collect();
        assert_eq!(names, ["Good"]);
    }
}
