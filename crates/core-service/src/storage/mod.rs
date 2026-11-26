//! Everything that touches the disk: `settings.json`, the user presets and the helpers they share.
//!
//! Nothing here runs on an audio thread. The settings are written outside the service lock (see
//! [`PendingSave`]) and always atomically.

pub(crate) mod atomic_file;
pub mod character_file;
pub mod factory_characters;
pub mod factory_presets;
pub(crate) mod hidden_list;
pub mod preset_file;
pub mod settings_file;
pub(crate) mod timestamp;
pub mod user_characters;
pub mod user_presets;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::error::ServiceError;
use atomic_file::{LimitedReadError, quarantine, read_limited, write_atomic};
use settings_file::{CURRENT_SCHEMA_VERSION, ParseError, SettingsFile};

/// Name of the settings file inside the data directory.
pub const SETTINGS_FILE_NAME: &str = "settings.json";
/// Name of the directory of user presets inside the data directory.
pub const PRESETS_DIR_NAME: &str = "presets";
/// Name of the directory of user characters inside the data directory.
pub const CHARACTERS_DIR_NAME: &str = "characters";
/// Largest settings file that is read; anything bigger is treated as corrupt.
pub const MAX_SETTINGS_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Pauses between the attempts to read a settings file that cannot be read right now (another
/// program, often an antivirus or a sync client, holds it for a moment).
const READ_RETRY_DELAYS: [Duration; 4] = [
    Duration::from_millis(20),
    Duration::from_millis(60),
    Duration::from_millis(150),
    Duration::from_millis(300),
];

/// Something the user should hear about from loading the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StorageNotice {
    /// `settings_recovered` (the file was unusable and was set aside),
    /// `settings_newer_version` (the file was written by a newer version of the application) or
    /// `settings_unreadable` (the file could not be read: it is left alone and nothing is saved).
    pub code: &'static str,
    /// Where the original file was moved, if that worked.
    pub backup_path: Option<String>,
    /// Why the file was set aside, for diagnostics (not localised).
    pub reason: String,
}

const CODE_RECOVERED: &str = "settings_recovered";
const CODE_NEWER_VERSION: &str = "settings_newer_version";
const CODE_UNREADABLE: &str = "settings_unreadable";

/// The result of loading the settings.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedSettings {
    pub file: SettingsFile,
    pub notices: Vec<StorageNotice>,
}

/// Orders the writes of one settings file: a write that was prepared earlier never overwrites
/// one prepared later, even when the two run on different threads.
#[derive(Debug, Default)]
struct WriteOrder {
    issued: AtomicU64,
    written: Mutex<u64>,
}

/// The settings file of the application.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
    order: Arc<WriteOrder>,
    /// Set when the file exists but could not be read: writing would replace the user's
    /// settings with defaults.
    read_only: Arc<AtomicBool>,
}

impl SettingsStore {
    /// A store for `settings.json` inside `data_dir`. Nothing is read or created yet.
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(SETTINGS_FILE_NAME),
            order: Arc::default(),
            read_only: Arc::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the settings. A missing file gives defaults silently; an empty one is the oldest
    /// schema; a file that is too large or not a JSON object is renamed to a timestamped `.bak`
    /// and defaults are used. A file from a newer schema is read as far as it is understood and
    /// kept as a backup. A file that cannot be read, even after a few retries, is left where it
    /// is: defaults are used and this store writes nothing. Never fails and never deletes
    /// anything.
    pub fn load(&self, now: SystemTime) -> LoadedSettings {
        self.load_with(now, &READ_RETRY_DELAYS, || {
            read_limited(&self.path, MAX_SETTINGS_FILE_BYTES)
        })
    }

    fn load_with(
        &self,
        now: SystemTime,
        retry_delays: &[Duration],
        mut read: impl FnMut() -> Result<Vec<u8>, LimitedReadError>,
    ) -> LoadedSettings {
        let mut delays = retry_delays.iter();
        let bytes = loop {
            match read() {
                Ok(bytes) => break bytes,
                Err(LimitedReadError::Io(error))
                    if error.kind() == std::io::ErrorKind::NotFound =>
                {
                    return LoadedSettings {
                        file: SettingsFile::default(),
                        notices: Vec::new(),
                    };
                }
                Err(LimitedReadError::TooLarge) => {
                    return self.recover("the file is unreasonably large", now);
                }
                Err(LimitedReadError::Io(error)) => match delays.next() {
                    Some(delay) => std::thread::sleep(*delay),
                    None => return self.leave_alone(&error.to_string()),
                },
            }
        };
        match settings_file::parse(&bytes) {
            Ok(parsed) => {
                let notices = if parsed.written_version > u64::from(CURRENT_SCHEMA_VERSION) {
                    vec![self.set_aside(
                        CODE_NEWER_VERSION,
                        format!("written by schema version {}", parsed.written_version),
                        now,
                    )]
                } else {
                    Vec::new()
                };
                LoadedSettings {
                    file: parsed.file,
                    notices,
                }
            }
            Err(ParseError::Syntax(reason)) => self.recover(&reason, now),
            Err(ParseError::NotAnObject) => self.recover("the document is not a JSON object", now),
        }
    }

    fn leave_alone(&self, reason: &str) -> LoadedSettings {
        self.read_only.store(true, Ordering::SeqCst);
        tracing::error!(reason, "cannot read the settings; they will not be saved");
        LoadedSettings {
            file: SettingsFile::default(),
            notices: vec![StorageNotice {
                code: CODE_UNREADABLE,
                backup_path: None,
                reason: reason.to_owned(),
            }],
        }
    }

    fn recover(&self, reason: &str, now: SystemTime) -> LoadedSettings {
        LoadedSettings {
            file: SettingsFile::default(),
            notices: vec![self.set_aside(CODE_RECOVERED, reason.to_owned(), now)],
        }
    }

    fn set_aside(&self, code: &'static str, reason: String, now: SystemTime) -> StorageNotice {
        let backup_path = quarantine(&self.path, now)
            .ok()
            .map(|path| path.display().to_string());
        StorageNotice {
            code,
            backup_path,
            reason,
        }
    }

    /// Serialises `file` into a write that can run later, on any thread, without the service lock.
    pub fn prepare_write(&self, file: &SettingsFile) -> PendingSave {
        let bytes = serde_json::to_vec_pretty(&file.to_json()).unwrap_or_default();
        PendingSave {
            path: self.path.clone(),
            bytes,
            generation: self.order.issued.fetch_add(1, Ordering::SeqCst) + 1,
            order: Arc::clone(&self.order),
            discard: self.read_only.load(Ordering::SeqCst),
        }
    }
}

/// Orders the writes of a document that is not the settings file (the soundboard library).
#[derive(Debug, Clone, Default)]
pub(crate) struct DocumentWriter {
    order: Arc<WriteOrder>,
}

impl DocumentWriter {
    /// A write of `bytes` to `path` that can run later, on any thread, without the service lock.
    pub(crate) fn prepare(&self, path: &Path, bytes: Vec<u8>) -> PendingSave {
        PendingSave {
            path: path.to_path_buf(),
            bytes,
            generation: self.order.issued.fetch_add(1, Ordering::SeqCst) + 1,
            order: Arc::clone(&self.order),
            discard: false,
        }
    }
}

/// A serialised settings document waiting to be written.
#[derive(Debug)]
pub struct PendingSave {
    path: PathBuf,
    bytes: Vec<u8>,
    generation: u64,
    order: Arc<WriteOrder>,
    /// The target must not be touched; writing succeeds without doing anything.
    discard: bool,
}

impl PendingSave {
    /// Writes the file atomically. A write that a newer one has already overtaken is skipped.
    pub fn write(&self) -> Result<(), ServiceError> {
        let mut written = self
            .order
            .written
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.discard || self.generation <= *written {
            return Ok(());
        }
        if self.bytes.is_empty() {
            return Err(ServiceError::SettingsIo {
                action: "serialise the settings",
                reason: "the settings could not be encoded".to_owned(),
            });
        }
        write_atomic(&self.path, &self.bytes)
            .map_err(|error| ServiceError::io("save the settings", &error))?;
        *written = self.generation;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::atomic_file::test_support::TempDir;
    use super::*;
    use crate::params::ParamValue;

    fn store_in(dir: &TempDir) -> SettingsStore {
        SettingsStore::new(&dir.path().join("KodaFX"))
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    fn customised() -> SettingsFile {
        let mut file = SettingsFile::default();
        file.audio.capture_device_id = Some("mic".to_owned());
        file.audio
            .chain
            .insert("compressor.ratio".to_owned(), ParamValue::Float(5.0));
        file.audio.preset = None;
        file.behavior.start_minimized = true;
        file.ui
            .insert("theme".to_owned(), serde_json::json!("light"));
        file
    }

    #[test]
    fn a_missing_file_gives_defaults_without_notices_or_files() {
        let dir = TempDir::new();
        let store = store_in(&dir);
        let loaded = store.load(SystemTime::now());
        assert_eq!(loaded.file, SettingsFile::default());
        assert!(loaded.notices.is_empty());
        assert!(!store.path().exists());
    }

    #[test]
    fn saved_settings_load_back_unchanged() {
        let dir = TempDir::new();
        let store = store_in(&dir);
        let file = customised();
        store.prepare_write(&file).write().unwrap();
        let loaded = store.load(SystemTime::now());
        assert!(loaded.notices.is_empty());
        let mut expected = file;
        expected.audio = expected.audio.sanitized();
        assert_eq!(loaded.file, expected);
        assert_eq!(names(store.path().parent().unwrap()), [SETTINGS_FILE_NAME]);
    }

    #[test]
    fn an_empty_file_is_the_oldest_schema_not_corruption() {
        let dir = TempDir::new();
        let store = store_in(&dir);
        fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        fs::write(store.path(), b"").unwrap();
        let loaded = store.load(SystemTime::now());
        assert_eq!(loaded.file, SettingsFile::default());
        assert!(loaded.notices.is_empty());
        assert!(store.path().exists());
    }

    #[test]
    fn a_corrupt_file_is_set_aside_and_defaults_are_used() {
        for garbage in [&b"{ this is not json"[..], b"[1,2,3]", &[0xff, 0xfe, 0x00]] {
            let dir = TempDir::new();
            let store = store_in(&dir);
            fs::create_dir_all(store.path().parent().unwrap()).unwrap();
            fs::write(store.path(), garbage).unwrap();
            let loaded = store.load(SystemTime::UNIX_EPOCH);
            assert_eq!(loaded.file, SettingsFile::default());
            assert_eq!(loaded.notices.len(), 1);
            assert_eq!(loaded.notices[0].code, "settings_recovered");
            let backup = PathBuf::from(loaded.notices[0].backup_path.clone().unwrap());
            assert_eq!(
                fs::read(&backup).unwrap(),
                garbage,
                "the user's file is kept"
            );
            assert!(backup.display().to_string().ends_with(".bak"));
            assert!(!store.path().exists(), "nothing was overwritten");
            // A later save does not touch the backup.
            store
                .prepare_write(&SettingsFile::default())
                .write()
                .unwrap();
            assert_eq!(fs::read(&backup).unwrap(), garbage);
        }
    }

    fn locked() -> LimitedReadError {
        LimitedReadError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "sharing violation",
        ))
    }

    #[test]
    fn a_transient_read_error_is_retried_and_nothing_is_set_aside() {
        let dir = TempDir::new();
        let store = store_in(&dir);
        store.prepare_write(&customised()).write().unwrap();
        let mut failures = 2;
        let loaded = store.load_with(SystemTime::now(), &[Duration::ZERO; 4], || {
            if failures > 0 {
                failures -= 1;
                return Err(locked());
            }
            read_limited(store.path(), MAX_SETTINGS_FILE_BYTES)
        });
        assert!(loaded.notices.is_empty());
        assert!(loaded.file.behavior.start_minimized);
        assert_eq!(names(store.path().parent().unwrap()), [SETTINGS_FILE_NAME]);
        store
            .prepare_write(&SettingsFile::default())
            .write()
            .unwrap();
        let saved = store.load(SystemTime::now());
        assert_eq!(saved.file, SettingsFile::default(), "saving still works");
    }

    #[test]
    fn a_persistent_read_error_uses_defaults_and_never_overwrites_the_file() {
        let dir = TempDir::new();
        let store = store_in(&dir);
        store.prepare_write(&customised()).write().unwrap();
        let before = fs::read(store.path()).unwrap();
        let mut attempts = 0;
        let loaded = store.load_with(SystemTime::now(), &[Duration::ZERO; 4], || {
            attempts += 1;
            Err(locked())
        });
        assert_eq!(attempts, 5);
        assert_eq!(loaded.file, SettingsFile::default());
        assert_eq!(loaded.notices[0].code, "settings_unreadable");
        assert_eq!(loaded.notices[0].backup_path, None);
        store
            .prepare_write(&SettingsFile::default())
            .write()
            .unwrap();
        assert_eq!(fs::read(store.path()).unwrap(), before);
        assert_eq!(names(store.path().parent().unwrap()), [SETTINGS_FILE_NAME]);
    }

    #[test]
    fn an_oversized_file_counts_as_corrupt() {
        let dir = TempDir::new();
        let store = store_in(&dir);
        fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        fs::write(
            store.path(),
            vec![b' '; MAX_SETTINGS_FILE_BYTES as usize + 1],
        )
        .unwrap();
        let loaded = store.load(SystemTime::now());
        assert_eq!(loaded.notices[0].code, "settings_recovered");
        assert_eq!(loaded.file, SettingsFile::default());
    }

    #[test]
    fn a_file_from_a_newer_version_is_read_and_kept_as_a_backup() {
        let dir = TempDir::new();
        let store = store_in(&dir);
        fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        fs::write(
            store.path(),
            br#"{ "schema_version": 42, "behavior": { "start_minimized": true } }"#,
        )
        .unwrap();
        let loaded = store.load(SystemTime::now());
        assert!(loaded.file.behavior.start_minimized);
        assert_eq!(loaded.notices[0].code, "settings_newer_version");
        let backup = PathBuf::from(loaded.notices[0].backup_path.clone().unwrap());
        assert!(fs::read_to_string(backup).unwrap().contains("42"));
    }

    #[test]
    fn writes_leave_no_temporary_files_and_a_stale_write_is_skipped() {
        let dir = TempDir::new();
        let store = store_in(&dir);
        let older = store.prepare_write(&SettingsFile::default());
        let mut changed = SettingsFile::default();
        changed.behavior.close_to_tray = false;
        let newer = store.prepare_write(&changed);
        newer.write().unwrap();
        older.write().unwrap();
        let loaded = store.load(SystemTime::now());
        assert!(!loaded.file.behavior.close_to_tray, "the newer write won");
        assert_eq!(names(store.path().parent().unwrap()), [SETTINGS_FILE_NAME]);
    }

    #[test]
    fn a_failed_write_reports_a_stable_code_and_keeps_the_old_file() {
        let dir = TempDir::new();
        let store = store_in(&dir);
        store.prepare_write(&customised()).write().unwrap();
        let before = fs::read(store.path()).unwrap();
        // Occupy the directory with a file so that creating the temp file fails.
        let blocked = SettingsStore::new(&store.path().join("sub"));
        let error = blocked
            .prepare_write(&SettingsFile::default())
            .write()
            .unwrap_err();
        assert_eq!(error.code(), "audio.settings_io");
        assert_eq!(fs::read(store.path()).unwrap(), before);
    }
}
