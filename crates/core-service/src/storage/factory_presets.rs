//! User changes to the built-in presets: an override of a built-in is a `.fspreset` file named
//! after its factory id inside `presets\factory\`, and the built-ins the user deleted are listed in
//! `hidden.json` next to them. Same layout as the character overrides (see `factory_characters`).
//!
//! The overrides live in their own folder so they can never collide with a user preset, whose
//! files sit one level up (the user preset listing skips folders). A damaged override is ignored
//! (the built-in values apply again) and a damaged hidden list reads as empty, so neither can lose
//! the built-in presets.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::atomic_file::{LimitedReadError, read_limited, write_atomic};
use super::hidden_list::{self, remove_if_present};
use super::preset_file::{MAX_PRESET_FILE_BYTES, PRESET_EXTENSION, PresetFile};
use super::timestamp::iso8601_utc;
use crate::chain_order::ChainOrder;
use crate::error::ServiceError;
use crate::presets::{is_preset, list_presets};
use crate::registry::ParamMap;

/// Name of the folder of overrides inside the presets folder.
const FACTORY_DIR_NAME: &str = "factory";

/// The overrides and the hidden list of the built-in presets.
#[derive(Debug, Clone)]
pub struct FactoryPresetStore {
    dir: PathBuf,
}

impl FactoryPresetStore {
    /// A store inside the application's data directory. Nothing is created until a write.
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir
                .join(super::PRESETS_DIR_NAME)
                .join(FACTORY_DIR_NAME),
        }
    }

    fn path_for(&self, id: &str) -> Result<PathBuf, ServiceError> {
        if !is_preset(id) {
            return Err(ServiceError::UnknownPreset(id.to_owned()));
        }
        Ok(self.dir.join(format!("{id}.{PRESET_EXTENSION}")))
    }

    /// The override of built-in `id`; `None` when there is none or it is unreadable.
    pub fn load(&self, id: &str) -> Option<PresetFile> {
        let path = self.path_for(id).ok()?;
        match read_limited(&path, MAX_PRESET_FILE_BYTES) {
            Ok(bytes) => PresetFile::from_bytes(&bytes).ok(),
            Err(LimitedReadError::TooLarge | LimitedReadError::Io(_)) => None,
        }
    }

    /// Stores `chain` and `order` as the override of `id`. The name is kept from the existing
    /// override unless one is given; an override with no name of its own is stored under the id.
    pub fn save(
        &self,
        id: &str,
        name: Option<&str>,
        chain: &ParamMap,
        order: ChainOrder,
        now: SystemTime,
    ) -> Result<PresetFile, ServiceError> {
        let path = self.path_for(id)?;
        let existing = self.load(id);
        let created_at = existing
            .as_ref()
            .map_or_else(|| iso8601_utc(now), |file| file.created_at.clone());
        let name = name
            .map(str::to_owned)
            .or_else(|| existing.map(|file| file.name))
            .unwrap_or_else(|| id.to_owned());
        let file = PresetFile::new(name, created_at, chain, order);
        write_atomic(&path, &file.to_bytes())
            .map_err(|error| ServiceError::io("save the preset", &error))?;
        Ok(file)
    }

    /// Ids of the built-ins that have an override.
    pub fn overridden(&self) -> BTreeSet<String> {
        list_presets()
            .into_iter()
            .filter(|id| self.load(id).is_some())
            .map(str::to_owned)
            .collect()
    }

    /// Ids of the built-ins the user deleted.
    pub fn hidden(&self) -> BTreeSet<String> {
        hidden_list::read(&self.dir, is_preset)
    }

    /// Deletes built-in `id`: its override goes and it is added to the hidden list.
    pub fn hide(&self, id: &str) -> Result<(), ServiceError> {
        let path = self.path_for(id)?;
        let mut hidden = self.hidden();
        hidden.insert(id.to_owned());
        self.write_hidden(&hidden)?;
        remove_if_present(&path, "delete the preset")
    }

    /// Removes every override and un-hides every built-in.
    pub fn restore_all(&self) -> Result<(), ServiceError> {
        for id in list_presets() {
            remove_if_present(&self.path_for(id)?, "restore the presets")?;
        }
        self.write_hidden(&BTreeSet::new())
    }

    fn write_hidden(&self, hidden: &BTreeSet<String>) -> Result<(), ServiceError> {
        hidden_list::write(&self.dir, hidden, "save the preset")
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::params::ParamValue;
    use crate::registry::registry;
    use crate::storage::atomic_file::test_support::TempDir;
    use crate::storage::user_presets::UserPresetStore;

    fn chain_with_ratio(ratio: f32) -> ParamMap {
        let mut chain = registry().defaults();
        chain.insert("compressor.ratio".to_owned(), ParamValue::Float(ratio));
        chain
    }

    fn save(store: &FactoryPresetStore, id: &str, name: Option<&str>, ratio: f32) -> PresetFile {
        store
            .save(
                id,
                name,
                &chain_with_ratio(ratio),
                ChainOrder::default(),
                SystemTime::now(),
            )
            .unwrap()
    }

    #[test]
    fn an_override_keeps_its_name_date_and_order() {
        let dir = TempDir::new();
        let store = FactoryPresetStore::new(dir.path());
        assert!(store.load("podcast").is_none());
        let now = SystemTime::now();
        let order = ChainOrder::from_ids_lenient(&["limiter", "gate"]);
        let first = store
            .save(
                "podcast",
                Some("Mi podcast"),
                &chain_with_ratio(5.0),
                order.clone(),
                now,
            )
            .unwrap();
        let later = store
            .save("podcast", None, &chain_with_ratio(6.0), order.clone(), now)
            .unwrap();
        assert_eq!(later.name, "Mi podcast");
        assert_eq!(later.created_at, first.created_at);
        let loaded = store.load("podcast").unwrap();
        assert_eq!(loaded.values["compressor.ratio"], ParamValue::Float(6.0));
        assert_eq!(loaded.chain_order, order);
        assert_eq!(
            store.overridden().into_iter().collect::<Vec<_>>(),
            ["podcast"]
        );
    }

    #[test]
    fn an_unnamed_override_is_stored_under_its_id() {
        let dir = TempDir::new();
        let store = FactoryPresetStore::new(dir.path());
        assert_eq!(save(&store, "warm", None, 2.0).name, "warm");
    }

    #[test]
    fn hiding_removes_the_override_and_restoring_brings_everything_back() {
        let dir = TempDir::new();
        let store = FactoryPresetStore::new(dir.path());
        save(&store, "radio", None, 2.0);
        store.hide("radio").unwrap();
        store.hide("gaming").unwrap();
        assert!(store.load("radio").is_none());
        assert_eq!(
            store.hidden().into_iter().collect::<Vec<_>>(),
            ["gaming", "radio"]
        );
        save(&store, "warm", None, 2.0);
        store.restore_all().unwrap();
        assert!(store.hidden().is_empty());
        assert!(store.overridden().is_empty());
    }

    #[test]
    fn unknown_ids_and_damaged_files_are_ignored() {
        let dir = TempDir::new();
        let store = FactoryPresetStore::new(dir.path());
        assert_eq!(
            store.hide("user:mine").unwrap_err().code(),
            "audio.unknown_preset"
        );
        let folder = dir.path().join("presets").join("factory");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("radio.fspreset"), b"{ not json").unwrap();
        fs::write(folder.join("hidden.json"), b"[1, 2").unwrap();
        assert!(store.load("radio").is_none());
        assert!(store.hidden().is_empty());
        fs::write(
            folder.join("hidden.json"),
            br#"{"hidden":["radio","nope",7]}"#,
        )
        .unwrap();
        assert_eq!(store.hidden().into_iter().collect::<Vec<_>>(), ["radio"]);
    }

    #[test]
    fn the_overrides_folder_does_not_show_up_among_the_user_presets() {
        let dir = TempDir::new();
        let store = FactoryPresetStore::new(dir.path());
        save(&store, "radio", Some("Locutor"), 2.0);
        store.hide("warm").unwrap();
        assert!(UserPresetStore::new(dir.path()).list().is_empty());
    }
}
