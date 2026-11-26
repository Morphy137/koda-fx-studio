//! The user's impulse responses for the convolution reverb.
//!
//! The app ships no impulse responses: the user imports any number of their own files into a
//! dynamic library. Importing decodes the file with the soundboard decoder (WAV, MP3, OGG, FLAC;
//! 48 kHz stereo), downmixes it to mono, trims the silence at both ends, checks that a
//! convolution kernel can be built from it, assigns a unique plain id, and keeps a **copy of the
//! original file** in the data directory so presets and characters can refer to it by id
//! (`fx_ir_reverb.ir = big_hall`) even if the source file moves. Everything here runs on a control
//! thread.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use fs_soundboard::{DecodeError, decode_file};
use fs_voice_fx::effects::ir_reverb::{IrKernel, trim_silence};
use serde::{Deserialize, Serialize};

use crate::error::ServiceError;
use crate::storage::atomic_file::write_atomic;

/// Id of the choice that means "no impulse response" (the effect is a bypass).
pub const NO_IR_ID: &str = "none";
/// Id of the parameter that selects the active impulse response.
pub const IR_PARAM_ID: &str = "fx_ir_reverb.ir";

/// Folder of the copies, inside the data directory.
pub const IR_DIR_NAME: &str = "impulse-responses";
const INDEX_FILE_NAME: &str = "index.json";
const INDEX_VERSION: u32 = 2;
/// Largest accepted file. Six seconds of 192 kHz / 24-bit stereo is under 7 MiB; this leaves
/// room for long tails that the 6 s cap then truncates.
const MAX_IR_FILE_BYTES: u64 = 48 * 1024 * 1024;
const MAX_NAME_CHARS: usize = 60;
const MAX_IR_ID_CHARS: usize = 48;
const MAX_STORED_ID_CHARS: usize = 64;
const DEFAULT_IR_ID_BASE: &str = "ir";
const DEFAULT_EXTENSION: &str = "wav";
const SAMPLE_RATE_HZ: f32 = fs_soundboard::SAMPLE_RATE as f32;
const WINDOWS_DEVICE_NAMES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Availability of an imported impulse response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImpulseResponseStatus {
    /// Imported and loadable.
    Ready,
    /// The kept copy is gone from the data directory.
    Missing,
    /// The kept copy cannot be decoded any more.
    Unreadable,
}

/// One impulse response in the library as the UI shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImpulseResponseInfo {
    pub id: String,
    /// The imported file's name without its extension.
    pub name: String,
    /// Length used by the effect (after trimming and the 6 s cap), in seconds.
    pub duration_s: Option<f32>,
    pub status: ImpulseResponseStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredIr {
    id: String,
    name: String,
    /// File name of the kept copy inside the impulse response folder.
    file: String,
    duration_s: f32,
}

#[derive(Debug, Serialize, Deserialize)]
struct Index {
    version: u32,
    items: Vec<StoredIr>,
}

/// Prefix of a staged copy: a file already written next to the library but not registered yet.
const STAGING_PREFIX: &str = ".import-";

/// A source file already decoded, validated and copied into the library folder, waiting to be
/// registered. Dropping it unregistered deletes the staged copy.
#[derive(Debug)]
pub struct PreparedImpulseResponse {
    stem: String,
    name: String,
    extension: String,
    staged: StagedCopy,
    mono: Vec<f32>,
    duration_s: f32,
}

#[derive(Debug)]
struct StagedCopy(PathBuf);

impl StagedCopy {
    /// Gives the staged file its final name, replacing what is there.
    fn commit(&self, destination: &Path) -> std::io::Result<()> {
        fs::rename(&self.0, destination)
    }
}

impl Drop for StagedCopy {
    fn drop(&mut self) {
        // After `commit` there is nothing left under the staging name.
        let _ = fs::remove_file(&self.0);
    }
}

/// The slow half of an import: reads, decodes and copies the file. It borrows nothing from the
/// service, so it runs without the service lock.
#[derive(Debug, Clone)]
pub struct ImpulseResponseImporter {
    dir: Option<PathBuf>,
}

impl ImpulseResponseImporter {
    pub fn prepare(&self, source: &Path) -> Result<PreparedImpulseResponse, ServiceError> {
        let dir = self
            .dir
            .as_deref()
            .ok_or_else(|| ServiceError::storage_unavailable("add the impulse response"))?;
        prepare_import(dir, source)
    }
}

/// The imported impulse responses. Without a data directory (a service made with `new`) the
/// library is always empty and imports are refused.
#[derive(Default)]
pub(crate) struct ImpulseResponses {
    dir: Option<PathBuf>,
    items: Vec<StoredIr>,
    /// Decoded, mono, trimmed responses, loaded on first use.
    cache: HashMap<String, Arc<Vec<f32>>>,
}

impl ImpulseResponses {
    /// Reads the version 2 index in `dir`; a missing, v1, or damaged index means an empty library
    /// (any files on disk are left alone).
    pub(crate) fn open(dir: PathBuf) -> Self {
        let mut seen = HashSet::new();
        let items = fs::read(dir.join(INDEX_FILE_NAME))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok())
            .filter(|index| index.version == INDEX_VERSION)
            .map(|index| {
                index
                    .items
                    .into_iter()
                    .filter(|item| {
                        is_valid_stored_id(&item.id)
                            && is_plain_name(&item.file)
                            && item.duration_s.is_finite()
                            && item.duration_s >= 0.0
                            && seen.insert(item.id.clone())
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            dir: Some(dir),
            items,
            cache: HashMap::new(),
        }
    }

    pub(crate) fn list(&mut self) -> Vec<ImpulseResponseInfo> {
        let entries: Vec<(String, String, f32)> = self
            .items
            .iter()
            .map(|item| (item.id.clone(), item.name.clone(), item.duration_s))
            .collect();
        entries
            .into_iter()
            .map(|(id, name, duration_s)| {
                let status = match self.samples(&id) {
                    Ok(_) => ImpulseResponseStatus::Ready,
                    Err(ServiceError::IrFileMissing) => ImpulseResponseStatus::Missing,
                    Err(_) => ImpulseResponseStatus::Unreadable,
                };
                ImpulseResponseInfo {
                    id,
                    name,
                    duration_s: (status == ImpulseResponseStatus::Ready).then_some(duration_s),
                    status,
                }
            })
            .collect()
    }

    pub(crate) fn importer(&self) -> ImpulseResponseImporter {
        ImpulseResponseImporter {
            dir: self.dir.clone(),
        }
    }

    /// [`ImpulseResponseImporter::prepare`] and [`register`](Self::register) in one step.
    #[cfg(test)]
    pub(crate) fn add(&mut self, source: &Path) -> Result<ImpulseResponseInfo, ServiceError> {
        let prepared = self.importer().prepare(source)?;
        self.register(prepared)
    }

    /// [`ImpulseResponseImporter::prepare`] and
    /// [`register_replacement`](Self::register_replacement) in one step.
    #[cfg(test)]
    pub(crate) fn replace(
        &mut self,
        id: &str,
        source: &Path,
    ) -> Result<ImpulseResponseInfo, ServiceError> {
        let prepared = self.importer().prepare(source)?;
        self.register_replacement(id, prepared)
    }

    /// Appends a prepared import to the library with a generated unique id.
    pub(crate) fn register(
        &mut self,
        prepared: PreparedImpulseResponse,
    ) -> Result<ImpulseResponseInfo, ServiceError> {
        let dir = self
            .dir
            .clone()
            .ok_or_else(|| ServiceError::storage_unavailable("add the impulse response"))?;
        let id = self.unique_id(&prepared.stem);
        let file = format!("{id}.{}", prepared.extension);
        let name = if prepared.name.is_empty() {
            id.clone()
        } else {
            prepared.name
        };

        let copy_path = dir.join(&file);
        prepared
            .staged
            .commit(&copy_path)
            .map_err(|error| ServiceError::io("keep a copy of the impulse response", &error))?;

        let stored = StoredIr {
            id: id.clone(),
            name: name.clone(),
            file,
            duration_s: prepared.duration_s,
        };
        self.items.push(stored);
        if let Err(error) = self.save() {
            self.items.pop();
            let _ = fs::remove_file(&copy_path);
            return Err(error);
        }
        self.cache.insert(id.clone(), Arc::new(prepared.mono));
        Ok(ImpulseResponseInfo {
            id,
            name,
            duration_s: Some(prepared.duration_s),
            status: ImpulseResponseStatus::Ready,
        })
    }

    /// Replaces `id` in place with a prepared import, keeping its id and list position.
    pub(crate) fn register_replacement(
        &mut self,
        id: &str,
        prepared: PreparedImpulseResponse,
    ) -> Result<ImpulseResponseInfo, ServiceError> {
        let index = self
            .items
            .iter()
            .position(|item| item.id == id)
            .ok_or_else(|| ServiceError::IrNotFound(id.to_owned()))?;
        let dir = self
            .dir
            .clone()
            .ok_or_else(|| ServiceError::storage_unavailable("replace the impulse response"))?;
        let file = format!("{id}.{}", prepared.extension);
        let name = if prepared.name.is_empty() {
            id.to_owned()
        } else {
            prepared.name
        };

        let copy_path = dir.join(&file);
        prepared
            .staged
            .commit(&copy_path)
            .map_err(|error| ServiceError::io("keep a copy of the impulse response", &error))?;

        let updated = StoredIr {
            id: id.to_owned(),
            name: name.clone(),
            file: file.clone(),
            duration_s: prepared.duration_s,
        };
        let previous = std::mem::replace(&mut self.items[index], updated);
        if let Err(error) = self.save() {
            let changed_extension = previous.file != file;
            self.items[index] = previous;
            if changed_extension {
                let _ = fs::remove_file(&copy_path);
            }
            return Err(error);
        }
        if previous.file != file {
            let _ = fs::remove_file(dir.join(previous.file));
        }
        self.cache.insert(id.to_owned(), Arc::new(prepared.mono));
        Ok(ImpulseResponseInfo {
            id: id.to_owned(),
            name,
            duration_s: Some(prepared.duration_s),
            status: ImpulseResponseStatus::Ready,
        })
    }

    /// Removes `id` from the library and deletes its kept copy.
    pub(crate) fn remove(&mut self, id: &str) -> Result<(), ServiceError> {
        let index = self
            .items
            .iter()
            .position(|item| item.id == id)
            .ok_or_else(|| ServiceError::IrNotFound(id.to_owned()))?;
        let removed = self.items.remove(index);
        if let Err(error) = self.save() {
            self.items.insert(index, removed);
            return Err(error);
        }
        self.cache.remove(id);
        if let Some(dir) = &self.dir {
            let _ = fs::remove_file(dir.join(removed.file));
        }
        Ok(())
    }

    /// Builds the convolution kernel of `id`. Heavy: call it off the audio thread.
    pub(crate) fn kernel(&mut self, id: &str) -> Result<IrKernel, ServiceError> {
        let samples = self.samples(id)?;
        IrKernel::build(&samples, SAMPLE_RATE_HZ).map_err(|_| ServiceError::IrEmpty)
    }

    fn samples(&mut self, id: &str) -> Result<Arc<Vec<f32>>, ServiceError> {
        let Some(stored) = self.items.iter().find(|item| item.id == id) else {
            return Err(ServiceError::IrNotFound(id.to_owned()));
        };
        if let Some(cached) = self.cache.get(id) {
            return Ok(Arc::clone(cached));
        }
        let Some(dir) = &self.dir else {
            return Err(ServiceError::IrFileMissing);
        };
        let mono = decode_mono(&dir.join(&stored.file))?;
        let mono = Arc::new(mono);
        self.cache.insert(id.to_owned(), Arc::clone(&mono));
        Ok(mono)
    }

    fn unique_id(&self, stem: &str) -> String {
        let base = slugify_stem(stem);
        let is_taken = |candidate: &str| {
            candidate == NO_IR_ID
                || is_windows_device_name(candidate)
                || self.items.iter().any(|item| item.id == candidate)
        };
        let first = truncate_id_prefix(&base, MAX_IR_ID_CHARS);
        if !first.is_empty() && !is_taken(first) {
            return first.to_owned();
        }
        for n in 2_u32.. {
            let suffix = format!("_{n}");
            let max_prefix = MAX_IR_ID_CHARS.saturating_sub(suffix.len());
            let prefix = truncate_id_prefix(&base, max_prefix);
            let prefix = if prefix.is_empty() {
                DEFAULT_IR_ID_BASE
            } else {
                prefix
            };
            let candidate = format!("{prefix}{suffix}");
            if !is_taken(&candidate) {
                return candidate;
            }
        }
        unreachable!("u32 suffix space cannot be exhausted")
    }

    fn save(&self) -> Result<(), ServiceError> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        let index = Index {
            version: INDEX_VERSION,
            items: self.items.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&index)
            .map_err(|_| ServiceError::storage_unavailable("save the impulse response list"))?;
        write_atomic(&dir.join(INDEX_FILE_NAME), &bytes)
            .map_err(|error| ServiceError::io("save the impulse response list", &error))
    }
}

fn prepare_import(dir: &Path, source: &Path) -> Result<PreparedImpulseResponse, ServiceError> {
    let metadata = fs::metadata(source).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => ServiceError::IrFileMissing,
        _ => ServiceError::IrFileUnreadable,
    })?;
    if !metadata.is_file() {
        return Err(ServiceError::IrFileUnreadable);
    }
    if metadata.len() > MAX_IR_FILE_BYTES {
        return Err(ServiceError::IrFileTooLarge);
    }
    let mono = decode_mono(source)?;
    let kernel = IrKernel::build(&mono, SAMPLE_RATE_HZ).map_err(|_| ServiceError::IrEmpty)?;

    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 5
                && extension.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .unwrap_or_else(|| DEFAULT_EXTENSION.to_owned());
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name: String = stem.chars().take(MAX_NAME_CHARS).collect();
    let bytes = fs::read(source).map_err(|_| ServiceError::IrFileUnreadable)?;
    static STAGED: AtomicU64 = AtomicU64::new(0);
    let staged = StagedCopy(dir.join(format!(
        "{STAGING_PREFIX}{}-{}",
        std::process::id(),
        STAGED.fetch_add(1, Ordering::Relaxed)
    )));
    write_atomic(&staged.0, &bytes)
        .map_err(|error| ServiceError::io("keep a copy of the impulse response", &error))?;

    Ok(PreparedImpulseResponse {
        stem,
        name,
        extension,
        staged,
        mono,
        duration_s: kernel.duration_s(),
    })
}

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

fn slugify_stem(stem: &str) -> String {
    let mut slug = String::new();
    for ch in stem.chars() {
        let ch = fold_to_ascii(ch).unwrap_or(ch);
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let trimmed = slug.trim_end_matches('_');
    if trimmed.is_empty() {
        DEFAULT_IR_ID_BASE.to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn truncate_id_prefix(base: &str, max_len: usize) -> &str {
    // `base` is pure ASCII, so `max_len` is always a valid UTF-8 char boundary.
    let end = base.len().min(max_len);
    base[..end].trim_end_matches('_')
}

fn is_windows_device_name(id: &str) -> bool {
    let numbered = |prefix: &str| {
        id.strip_prefix(prefix)
            .is_some_and(|number| matches!(number.as_bytes(), [b'1'..=b'9']))
    };
    WINDOWS_DEVICE_NAMES.contains(&id) || numbered("com") || numbered("lpt")
}

fn is_valid_stored_id(id: &str) -> bool {
    id != NO_IR_ID
        && (1..=MAX_STORED_ID_CHARS).contains(&id.len())
        && id
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// A file name without any path component (the index is plain JSON on disk, so never trust it).
fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != ".."
}

/// Decodes `path` to mono at 48 kHz with the silence trimmed off both ends.
fn decode_mono(path: &Path) -> Result<Vec<f32>, ServiceError> {
    let decoded = decode_file(path).map_err(|error| match error {
        DecodeError::Unsupported => ServiceError::IrUnsupportedFormat,
        DecodeError::TooLong | DecodeError::TooLarge => ServiceError::IrFileTooLarge,
        DecodeError::Empty => ServiceError::IrEmpty,
        DecodeError::Unreadable(_) => match path.try_exists() {
            Ok(false) => ServiceError::IrFileMissing,
            _ => ServiceError::IrFileUnreadable,
        },
    })?;
    let mono: Vec<f32> = decoded
        .frames()
        .iter()
        .map(|[left, right]| 0.5 * (left + right))
        .collect();
    let trimmed = trim_silence(&mono);
    if trimmed.is_empty() {
        return Err(ServiceError::IrEmpty);
    }
    Ok(trimmed.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 16-bit mono PCM WAV bytes at 48 kHz.
    fn wav_bytes(samples: &[f32]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16_u32.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&48_000_u32.to_le_bytes());
        bytes.extend_from_slice(&96_000_u32.to_le_bytes());
        bytes.extend_from_slice(&2_u16.to_le_bytes());
        bytes.extend_from_slice(&16_u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for sample in samples {
            bytes.extend_from_slice(&((sample * 32_000.0) as i16).to_le_bytes());
        }
        bytes
    }

    fn decaying(len: usize) -> Vec<f32> {
        let mut state = 1_u32;
        (0..len)
            .map(|i| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (state >> 8) as f32 / (1_u32 << 23) as f32 - 1.0;
                noise * (-5.0 * i as f32 / len as f32).exp()
            })
            .collect()
    }

    struct Setup {
        root: PathBuf,
        dir: PathBuf,
        source: PathBuf,
    }

    impl Setup {
        fn write_wav(&self, file_name: &str, samples: &[f32]) -> PathBuf {
            let path = self.root.join(file_name);
            fs::write(&path, wav_bytes(samples)).unwrap();
            path
        }
    }

    fn setup(name: &str, samples: &[f32]) -> Setup {
        let root = std::env::temp_dir().join(format!("koda-ir-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let source = root.join("Big Hall.wav");
        fs::write(&source, wav_bytes(samples)).unwrap();
        Setup {
            dir: root.join(IR_DIR_NAME),
            root,
            source,
        }
    }

    #[test]
    fn adding_many_items_preserves_insertion_order_and_survives_restart() {
        let setup = setup("many", &decaying(24_000));
        let mut library = ImpulseResponses::open(setup.dir.clone());
        assert!(library.list().is_empty());

        let first = library.add(&setup.source).unwrap();
        assert_eq!(first.id, "big_hall");
        assert_eq!(first.name, "Big Hall");
        assert_eq!(first.status, ImpulseResponseStatus::Ready);
        assert!(first.duration_s.unwrap() > 0.3);
        assert!(setup.dir.join("big_hall.wav").is_file());

        let extra_names = [
            "Small Room.wav",
            "Plate 01.wav",
            "Spring Tank.wav",
            "Cathedral.wav",
            "Studio Booth.wav",
        ];
        let mut expected_ids = vec![first.id.clone()];
        for name in extra_names {
            let path = setup.write_wav(name, &decaying(12_000));
            let added = library.add(&path).unwrap();
            expected_ids.push(added.id);
        }
        assert_eq!(library.list().len(), 6);

        // Survives restart even after source files are deleted.
        fs::remove_file(&setup.source).unwrap();
        let mut reopened = ImpulseResponses::open(setup.dir.clone());
        let listed = reopened.list();
        let listed_ids: Vec<String> = listed.iter().map(|item| item.id.clone()).collect();
        assert_eq!(listed_ids, expected_ids);
        assert!(
            listed
                .iter()
                .all(|item| item.status == ImpulseResponseStatus::Ready)
        );
        reopened.kernel("big_hall").unwrap();
        reopened.kernel("studio_booth").unwrap();
    }

    #[test]
    fn id_generation_handles_collisions_fallbacks_length_and_reserved_none() {
        let setup = setup("ids", &decaying(12_000));
        let mut library = ImpulseResponses::open(setup.dir.clone());

        let a1 = library.add(&setup.source).unwrap();
        let a2 = library.add(&setup.source).unwrap();
        let a3 = library.add(&setup.source).unwrap();
        assert_eq!(a1.id, "big_hall");
        assert_eq!(a2.id, "big_hall_2");
        assert_eq!(a3.id, "big_hall_3");

        let symbols1 = setup.write_wav("!!!.wav", &decaying(12_000));
        let symbols2 = setup.write_wav("---.wav", &decaying(12_000));
        assert_eq!(library.add(&symbols1).unwrap().id, "ir");
        assert_eq!(library.add(&symbols2).unwrap().id, "ir_2");

        let none_named = setup.write_wav("NONE.wav", &decaying(12_000));
        let none_added = library.add(&none_named).unwrap();
        assert_ne!(none_added.id, NO_IR_ID);
        assert_eq!(none_added.id, "none_2");

        let long_stem = "a".repeat(70);
        let long_path = setup.write_wav(&format!("{long_stem}.wav"), &decaying(12_000));
        let long1 = library.add(&long_path).unwrap();
        let long2 = library.add(&long_path).unwrap();
        assert!(long1.id.len() <= MAX_IR_ID_CHARS);
        assert!(long2.id.len() <= MAX_IR_ID_CHARS);
        assert_ne!(long1.id, long2.id);
        assert!(long2.id.ends_with("_2"));
        assert_eq!(long1.name.chars().count(), MAX_NAME_CHARS);
    }

    #[test]
    fn replace_keeps_position_and_id_and_deletes_old_extension_file() {
        let setup = setup("replace", &decaying(12_000));
        let mut library = ImpulseResponses::open(setup.dir.clone());

        let first = library.add(&setup.source).unwrap();
        let second_path = setup.write_wav("Middle Room.wav", &decaying(12_000));
        let second = library.add(&second_path).unwrap();
        let third_path = setup.write_wav("Cave.wav", &decaying(12_000));
        let third = library.add(&third_path).unwrap();

        let replacement_path = setup.write_wav("Longer Hall.wave", &decaying(36_000));
        let replaced = library.replace(&second.id, &replacement_path).unwrap();
        assert_eq!(replaced.id, second.id);
        assert_eq!(replaced.name, "Longer Hall");
        assert_eq!(replaced.status, ImpulseResponseStatus::Ready);
        assert!(replaced.duration_s.unwrap() > 0.5);
        assert!(!setup.dir.join("middle_room.wav").exists());
        assert!(setup.dir.join("middle_room.wave").is_file());

        let ids: Vec<String> = library.list().into_iter().map(|item| item.id).collect();
        assert_eq!(ids, vec![first.id, second.id.clone(), third.id]);

        // Reloads the updated file across restarts.
        let mut reopened = ImpulseResponses::open(setup.dir.clone());
        let found = reopened
            .list()
            .into_iter()
            .find(|item| item.id == second.id)
            .unwrap();
        assert_eq!(found.name, "Longer Hall");
        assert!(reopened.kernel(&second.id).is_ok());

        assert!(matches!(
            reopened.replace("does_not_exist", &replacement_path),
            Err(ServiceError::IrNotFound(_))
        ));

        // Replacing a missing item restores it to Ready in place.
        fs::remove_file(setup.dir.join("middle_room.wave")).unwrap();
        let mut with_missing = ImpulseResponses::open(setup.dir.clone());
        assert_eq!(
            with_missing.list()[1].status,
            ImpulseResponseStatus::Missing
        );
        let recovered = with_missing.replace(&second.id, &setup.source).unwrap();
        assert_eq!(recovered.status, ImpulseResponseStatus::Ready);
        assert_eq!(recovered.id, second.id);
    }

    #[test]
    fn missing_and_unreadable_copies_are_reported_and_cannot_load() {
        let setup = setup("status", &decaying(24_000));
        let mut library = ImpulseResponses::open(setup.dir.clone());
        let first = library.add(&setup.source).unwrap();
        let second_path = setup.write_wav("Corrupt Target.wav", &decaying(24_000));
        let second = library.add(&second_path).unwrap();

        fs::remove_file(setup.dir.join(format!("{}.wav", first.id))).unwrap();
        fs::write(
            setup.dir.join(format!("{}.wav", second.id)),
            b"not valid audio",
        )
        .unwrap();

        let mut reopened = ImpulseResponses::open(setup.dir.clone());
        let listed = reopened.list();
        assert_eq!(listed[0].status, ImpulseResponseStatus::Missing);
        assert_eq!(listed[0].name, "Big Hall");
        assert_eq!(listed[0].duration_s, None);
        assert_eq!(listed[1].status, ImpulseResponseStatus::Unreadable);
        assert_eq!(listed[1].name, "Corrupt Target");
        assert_eq!(listed[1].duration_s, None);

        assert!(matches!(
            reopened.kernel(&first.id),
            Err(ServiceError::IrFileMissing)
        ));
        assert!(matches!(
            reopened.kernel(&second.id),
            Err(ServiceError::IrUnsupportedFormat | ServiceError::IrFileUnreadable)
        ));
    }

    #[test]
    fn bad_input_is_rejected_with_a_specific_error() {
        let setup = setup("bad", &[0.0; 500]);
        let mut library = ImpulseResponses::open(setup.dir.clone());
        assert!(matches!(
            library.add(&setup.source),
            Err(ServiceError::IrEmpty)
        ));
        assert!(matches!(
            library.add(&setup.dir.join("nope.wav")),
            Err(ServiceError::IrFileMissing)
        ));
        let junk = setup.root.join("junk.wav");
        fs::write(&junk, b"definitely not audio").unwrap();
        assert!(library.add(&junk).is_err());
        assert!(matches!(
            library.remove("missing"),
            Err(ServiceError::IrNotFound(_))
        ));
    }

    #[test]
    fn remove_deletes_the_copy_and_persists() {
        let setup = setup("remove", &decaying(24_000));
        let mut library = ImpulseResponses::open(setup.dir.clone());
        let added = library.add(&setup.source).unwrap();
        library.remove(&added.id).unwrap();
        assert!(!setup.dir.join(format!("{}.wav", added.id)).exists());
        assert!(library.list().is_empty());
        assert!(ImpulseResponses::open(setup.dir).items.is_empty());
    }

    #[test]
    fn legacy_v1_index_is_ignored_cleanly() {
        let setup = setup("v1", &decaying(12_000));
        fs::create_dir_all(&setup.dir).unwrap();
        fs::write(
            setup.dir.join(INDEX_FILE_NAME),
            serde_json::json!({
                "version": 1,
                "slots": {
                    "slot_1": { "name": "Old", "file": "slot_1.wav", "duration_s": 1.0 }
                }
            })
            .to_string(),
        )
        .unwrap();
        let mut library = ImpulseResponses::open(setup.dir.clone());
        assert!(library.list().is_empty());
    }

    #[test]
    fn a_library_without_a_data_directory_refuses_imports() {
        let setup = setup("memory", &decaying(24_000));
        let mut library = ImpulseResponses::default();
        assert!(library.add(&setup.source).is_err());
        assert!(library.list().is_empty());
    }
}
