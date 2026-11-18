//! The user's impulse responses for the convolution reverb (roadmap task 5.6).
//!
//! The app ships no impulse responses: the user imports their own file into one of
//! [`SLOT_IDS`]. Importing decodes the file with the soundboard decoder (WAV, MP3, OGG, FLAC; 48 kHz
//! stereo), downmixes it to mono, trims the silence at both ends, checks that a convolution
//! kernel can be built from it and keeps a **copy of the original file** in the data directory,
//! so presets and characters can refer to a slot by id (`fx_ir_reverb.ir = slot_2`) and still work
//! after the source file moves. Everything here runs on a control thread.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fs_soundboard::{DecodeError, decode_file};
use fs_voice_fx::effects::ir_reverb::{IrKernel, trim_silence};
use serde::{Deserialize, Serialize};

use crate::error::ServiceError;
use crate::storage::atomic_file::write_atomic;

/// Id of the choice that means "no impulse response" (the effect is a bypass).
pub const NO_SLOT_ID: &str = "none";
/// Slots the user can fill, in display order.
pub const SLOT_IDS: [&str; 4] = ["slot_1", "slot_2", "slot_3", "slot_4"];
/// Options of the `fx_ir_reverb.ir` parameter: [`NO_SLOT_ID`] followed by [`SLOT_IDS`].
pub const IR_CHOICE_IDS: [&str; 5] = [NO_SLOT_ID, "slot_1", "slot_2", "slot_3", "slot_4"];
/// Id of the parameter that selects the slot.
pub const IR_PARAM_ID: &str = "fx_ir_reverb.ir";

/// Folder of the copies, inside the data directory.
pub const IR_DIR_NAME: &str = "impulse-responses";
const INDEX_FILE_NAME: &str = "index.json";
const INDEX_VERSION: u32 = 1;
/// Largest accepted file. Six seconds of 192 kHz / 24-bit stereo is under 7 MiB; this leaves
/// room for long tails that the 6 s cap then truncates.
const MAX_IR_FILE_BYTES: u64 = 48 * 1024 * 1024;
const MAX_NAME_CHARS: usize = 60;
const DEFAULT_EXTENSION: &str = "wav";
const SAMPLE_RATE_HZ: f32 = fs_soundboard::SAMPLE_RATE as f32;

/// Where a slot stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotStatus {
    /// Nothing imported.
    Empty,
    /// Imported and loadable.
    Ready,
    /// The kept copy is gone from the data directory.
    Missing,
    /// The kept copy cannot be decoded any more.
    Unreadable,
}

/// One slot as the UI shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImpulseResponseInfo {
    pub id: String,
    /// The imported file's name without its extension.
    pub name: Option<String>,
    /// Length used by the effect (after trimming and the 6 s cap), in seconds.
    pub duration_s: Option<f32>,
    pub status: SlotStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSlot {
    name: String,
    /// File name of the kept copy inside the impulse response folder.
    file: String,
    duration_s: f32,
}

#[derive(Debug, Serialize, Deserialize)]
struct Index {
    version: u32,
    slots: BTreeMap<String, StoredSlot>,
}

/// The imported impulse responses. Without a data directory (a service made with `new`) the
/// library is always empty and imports are refused.
#[derive(Default)]
pub(crate) struct ImpulseResponses {
    dir: Option<PathBuf>,
    slots: BTreeMap<String, StoredSlot>,
    /// Decoded, mono, trimmed responses, loaded on first use.
    cache: HashMap<String, Arc<Vec<f32>>>,
}

fn check_slot(id: &str) -> Result<(), ServiceError> {
    if SLOT_IDS.contains(&id) {
        Ok(())
    } else {
        Err(ServiceError::IrUnknownSlot(id.to_owned()))
    }
}

impl ImpulseResponses {
    /// Reads the index in `dir`; a missing or damaged index means an empty library (the copies
    /// are left alone).
    pub(crate) fn open(dir: PathBuf) -> Self {
        let slots = fs::read(dir.join(INDEX_FILE_NAME))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok())
            .filter(|index| index.version == INDEX_VERSION)
            .map(|index| {
                index
                    .slots
                    .into_iter()
                    .filter(|(id, slot)| {
                        SLOT_IDS.contains(&id.as_str()) && is_plain_name(&slot.file)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            dir: Some(dir),
            slots,
            cache: HashMap::new(),
        }
    }

    pub(crate) fn list(&mut self) -> Vec<ImpulseResponseInfo> {
        SLOT_IDS
            .iter()
            .map(|id| {
                let Some(stored) = self.slots.get(*id).cloned() else {
                    return ImpulseResponseInfo {
                        id: (*id).to_owned(),
                        name: None,
                        duration_s: None,
                        status: SlotStatus::Empty,
                    };
                };
                let status = match self.samples(id) {
                    Ok(_) => SlotStatus::Ready,
                    Err(ServiceError::IrFileMissing) => SlotStatus::Missing,
                    Err(_) => SlotStatus::Unreadable,
                };
                ImpulseResponseInfo {
                    id: (*id).to_owned(),
                    name: Some(stored.name),
                    duration_s: (status == SlotStatus::Ready).then_some(stored.duration_s),
                    status,
                }
            })
            .collect()
    }

    /// Imports the file at `source` into `slot`, replacing what was there.
    pub(crate) fn import(
        &mut self,
        slot: &str,
        source: &Path,
    ) -> Result<ImpulseResponseInfo, ServiceError> {
        check_slot(slot)?;
        let dir = self
            .dir
            .clone()
            .ok_or_else(|| ServiceError::storage_unavailable("import the impulse response"))?;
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
        let file = format!("{slot}.{extension}");
        let bytes = fs::read(source).map_err(|_| ServiceError::IrFileUnreadable)?;
        write_atomic(&dir.join(&file), &bytes)
            .map_err(|error| ServiceError::io("keep a copy of the impulse response", &error))?;

        let name = source
            .file_stem()
            .map(|stem| {
                stem.to_string_lossy()
                    .chars()
                    .take(MAX_NAME_CHARS)
                    .collect()
            })
            .unwrap_or_default();
        let previous = self.slots.insert(
            slot.to_owned(),
            StoredSlot {
                name,
                file: file.clone(),
                duration_s: kernel.duration_s(),
            },
        );
        if let Some(previous) = previous.filter(|previous| previous.file != file) {
            let _ = fs::remove_file(dir.join(previous.file));
        }
        self.cache.insert(slot.to_owned(), Arc::new(mono));
        self.save()?;
        Ok(self
            .list()
            .into_iter()
            .find(|info| info.id == slot)
            .expect("the slot id was validated"))
    }

    /// Empties `slot` and deletes its copy.
    pub(crate) fn remove(&mut self, slot: &str) -> Result<(), ServiceError> {
        check_slot(slot)?;
        self.cache.remove(slot);
        if let Some(stored) = self.slots.remove(slot) {
            if let Some(dir) = &self.dir {
                let _ = fs::remove_file(dir.join(stored.file));
            }
            self.save()?;
        }
        Ok(())
    }

    /// Builds the convolution kernel of `slot`. Heavy: call it off the audio thread.
    pub(crate) fn kernel(&mut self, slot: &str) -> Result<IrKernel, ServiceError> {
        let samples = self.samples(slot)?;
        IrKernel::build(&samples, SAMPLE_RATE_HZ).map_err(|_| ServiceError::IrEmpty)
    }

    fn samples(&mut self, slot: &str) -> Result<Arc<Vec<f32>>, ServiceError> {
        check_slot(slot)?;
        if let Some(cached) = self.cache.get(slot) {
            return Ok(Arc::clone(cached));
        }
        let (Some(stored), Some(dir)) = (self.slots.get(slot), &self.dir) else {
            return Err(ServiceError::IrFileMissing);
        };
        let mono = decode_mono(&dir.join(&stored.file))?;
        let mono = Arc::new(mono);
        self.cache.insert(slot.to_owned(), Arc::clone(&mono));
        Ok(mono)
    }

    fn save(&self) -> Result<(), ServiceError> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        let index = Index {
            version: INDEX_VERSION,
            slots: self.slots.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&index)
            .map_err(|_| ServiceError::storage_unavailable("save the impulse response list"))?;
        write_atomic(&dir.join(INDEX_FILE_NAME), &bytes)
            .map_err(|error| ServiceError::io("save the impulse response list", &error))
    }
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
        _root: std::path::PathBuf,
        dir: PathBuf,
        source: PathBuf,
    }

    fn setup(name: &str, samples: &[f32]) -> Setup {
        let root = std::env::temp_dir().join(format!("koda-ir-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let source = root.join("Big Hall.wav");
        fs::write(&source, wav_bytes(samples)).unwrap();
        Setup {
            dir: root.join(IR_DIR_NAME),
            _root: root,
            source,
        }
    }

    #[test]
    fn import_keeps_a_copy_and_lists_the_slot() {
        let setup = setup("import", &decaying(24_000));
        let mut library = ImpulseResponses::open(setup.dir.clone());
        assert!(library.list().iter().all(|s| s.status == SlotStatus::Empty));

        let info = library.import("slot_2", &setup.source).unwrap();
        assert_eq!(info.status, SlotStatus::Ready);
        assert_eq!(info.name.as_deref(), Some("Big Hall"));
        assert!(info.duration_s.unwrap() > 0.3);
        assert!(setup.dir.join("slot_2.wav").is_file());
        library.kernel("slot_2").unwrap();

        // Survives a restart, and no longer needs the source file.
        fs::remove_file(&setup.source).unwrap();
        let mut reopened = ImpulseResponses::open(setup.dir.clone());
        assert_eq!(reopened.list()[1].status, SlotStatus::Ready);
        reopened.kernel("slot_2").unwrap();
    }

    #[test]
    fn a_missing_copy_is_reported_and_cannot_load() {
        let setup = setup("missing", &decaying(24_000));
        let mut library = ImpulseResponses::open(setup.dir.clone());
        library.import("slot_1", &setup.source).unwrap();
        fs::remove_file(setup.dir.join("slot_1.wav")).unwrap();
        let mut reopened = ImpulseResponses::open(setup.dir.clone());
        assert_eq!(reopened.list()[0].status, SlotStatus::Missing);
        assert!(matches!(
            reopened.kernel("slot_1"),
            Err(ServiceError::IrFileMissing)
        ));
    }

    #[test]
    fn bad_input_is_rejected_with_a_specific_error() {
        let setup = setup("bad", &[0.0; 500]);
        let mut library = ImpulseResponses::open(setup.dir.clone());
        assert!(matches!(
            library.import("slot_1", &setup.source),
            Err(ServiceError::IrEmpty)
        ));
        assert!(matches!(
            library.import("slot_1", &setup.dir.join("nope.wav")),
            Err(ServiceError::IrFileMissing)
        ));
        assert!(matches!(
            library.import("slot_9", &setup.source),
            Err(ServiceError::IrUnknownSlot(_))
        ));
        let junk = setup.dir.with_file_name("junk.wav");
        fs::write(&junk, b"definitely not audio").unwrap();
        assert!(library.import("slot_1", &junk).is_err());
    }

    #[test]
    fn remove_deletes_the_copy() {
        let setup = setup("remove", &decaying(24_000));
        let mut library = ImpulseResponses::open(setup.dir.clone());
        library.import("slot_3", &setup.source).unwrap();
        library.remove("slot_3").unwrap();
        assert!(!setup.dir.join("slot_3.wav").exists());
        assert_eq!(library.list()[2].status, SlotStatus::Empty);
        assert!(ImpulseResponses::open(setup.dir).slots.is_empty());
    }

    #[test]
    fn a_library_without_a_data_directory_refuses_imports() {
        let setup = setup("memory", &decaying(24_000));
        let mut library = ImpulseResponses::default();
        assert!(library.import("slot_1", &setup.source).is_err());
        assert!(library.list().iter().all(|s| s.status == SlotStatus::Empty));
    }
}
