//! The soundboard library in memory: the entries, their load states and every change to them.
//!
//! The player controller lives in the service (it outlives engine sessions), so the methods that
//! reach it take it as an argument. Decoding happens on the loader's worker thread; results are
//! applied by [`Soundboard::drain`].

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use fs_soundboard::{ControlError, Controller, MAX_FILE_BYTES, PlayMode, SoundId, SoundSettings};

use super::failure::LoadFailure;
use super::loader::{Decoded, Job, Loaded, Loader, Notifier};
use super::mix::SoundboardMix;
use super::model::{
    AddOutcome, DEFAULT_SOUND_VOLUME, MAX_LIBRARY_SOUNDS, RejectedSound, SOUND_COLOURS,
    SOUND_EXTENSIONS, SoundInfo, SoundMode, SoundRecord, SoundShortcut, SoundState, frames_to_ms,
    id_to_string, ms_to_frames, parse_id,
};
use super::persistence::{
    FALLBACK_SOUND_NAME, Library, clamp_volume, clean_name, default_name, encode,
};
use crate::autosave::AutosaveTracker;
use crate::error::ServiceError;
use crate::shortcuts::{ShortcutBindings, canonical_binding_key, normalize_binding};
use crate::storage::{DocumentWriter, PendingSave};

/// How an entry stands with respect to the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotState {
    Loading,
    Ready,
    Unavailable(LoadFailure),
}

struct Slot {
    record: SoundRecord,
    state: SlotState,
    duration_ms: Option<u32>,
    overview: Vec<f32>,
    /// Identifies the decode request whose result this entry is waiting for.
    generation: u64,
}

impl Slot {
    fn is_ready(&self) -> bool {
        self.state == SlotState::Ready
    }

    fn fail(&mut self, failure: LoadFailure) {
        self.state = SlotState::Unavailable(failure);
        self.duration_ms = None;
        self.overview.clear();
    }

    fn info(&self) -> SoundInfo {
        let (state, error) = match self.state {
            SlotState::Loading => (SoundState::Loading, None),
            SlotState::Ready => (SoundState::Ready, None),
            SlotState::Unavailable(failure) => (SoundState::Unavailable, Some(failure.code())),
        };
        let record = &self.record;
        SoundInfo {
            id: id_to_string(record.id),
            name: record.name.clone(),
            path: record.path.to_string_lossy().into_owned(),
            state,
            error,
            duration_ms: self.duration_ms,
            volume: record.volume,
            trim_start_ms: record.trim_start_ms,
            trim_end_ms: record.trim_end_ms,
            mode: record.mode,
            colour: record.colour.clone(),
            shortcut: record.shortcut.clone(),
            overview: self.overview.clone(),
        }
    }
}

/// The library, its background loading and its persistence.
#[derive(Default)]
pub(crate) struct Soundboard {
    slots: Vec<Slot>,
    next_id: u32,
    next_generation: u64,
    loader: Loader,
    /// Decoded sounds the player could not take yet (its command queue was full).
    deferred: Vec<Loaded>,
    dirty: AutosaveTracker,
    writer: DocumentWriter,
    /// `None` keeps everything in memory.
    path: Option<PathBuf>,
}

impl Soundboard {
    /// A library read from `path`, with every sound queued for decoding. A shortcut that is not
    /// valid, or that another sound or an effects action already holds, is dropped.
    pub(crate) fn open(path: PathBuf, library: Library, effects: &ShortcutBindings) -> Self {
        let mut board = Self {
            path: Some(path),
            next_id: library.next_id,
            ..Self::default()
        };
        let mut claimed: HashSet<String> = effects.bound().map(canonical_binding_key).collect();
        for mut record in library.sounds {
            record.shortcut = normalize_binding(record.shortcut.take())
                .ok()
                .flatten()
                .filter(|binding| claimed.insert(canonical_binding_key(binding)));
            board.push_loading(record);
        }
        board
    }

    pub(crate) fn set_notifier(&self, notifier: Notifier) {
        self.loader.set_notifier(notifier);
    }

    pub(crate) fn list(&self) -> Vec<SoundInfo> {
        self.slots.iter().map(Slot::info).collect()
    }

    /// Adds the sounds at `paths` as loading entries and queues them for decoding. Paths that
    /// are not usable audio files, or that do not fit in the library, are reported as rejected.
    pub(crate) fn add(&mut self, paths: Vec<PathBuf>) -> AddOutcome {
        let mut added = Vec::new();
        let mut rejected = Vec::new();
        for path in paths {
            let path = std::path::absolute(&path).unwrap_or(path);
            if let Err(error) = self.admit(&path) {
                rejected.push(RejectedSound {
                    path: path.to_string_lossy().into_owned(),
                    code: error.code(),
                    message: error.to_string(),
                });
                continue;
            }
            let record = SoundRecord {
                id: self.allocate_id(),
                name: default_name(&path).unwrap_or_else(|| FALLBACK_SOUND_NAME.to_owned()),
                path,
                volume: DEFAULT_SOUND_VOLUME,
                trim_start_ms: 0,
                trim_end_ms: None,
                mode: SoundMode::default(),
                colour: SOUND_COLOURS[self.slots.len() % SOUND_COLOURS.len()].to_owned(),
                shortcut: None,
            };
            let index = self.push_loading(record);
            added.push(self.slots[index].info());
        }
        if !added.is_empty() {
            self.changed();
        }
        AddOutcome { added, rejected }
    }

    pub(crate) fn remove(
        &mut self,
        controller: &mut Controller,
        id: &str,
    ) -> Result<(), ServiceError> {
        let index = self.index_of(id)?;
        let runtime = self.slots[index].record.id;
        if controller.is_loaded(runtime) {
            controller
                .unload(runtime)
                .map_err(|error| control_error(id, error))?;
        }
        self.slots.remove(index);
        self.changed();
        Ok(())
    }

    pub(crate) fn rename(&mut self, id: &str, name: &str) -> Result<SoundInfo, ServiceError> {
        let index = self.index_of(id)?;
        let name = clean_name(name).ok_or(ServiceError::InvalidSoundSettings(
            "the name must not be empty",
        ))?;
        self.slots[index].record.name = name;
        self.changed();
        Ok(self.slots[index].info())
    }

    /// Puts the sounds in the order of `ids`, which must list every sound exactly once.
    pub(crate) fn reorder(&mut self, ids: &[String]) -> Result<(), ServiceError> {
        if ids.len() != self.slots.len() {
            return Err(ServiceError::InvalidSoundOrder);
        }
        let mut order = Vec::with_capacity(ids.len());
        let mut seen = HashSet::new();
        for id in ids {
            let index = self
                .index_of(id)
                .map_err(|_| ServiceError::InvalidSoundOrder)?;
            if !seen.insert(index) {
                return Err(ServiceError::InvalidSoundOrder);
            }
            order.push(index);
        }
        let mut old: Vec<Option<Slot>> = std::mem::take(&mut self.slots)
            .into_iter()
            .map(Some)
            .collect();
        self.slots = order
            .into_iter()
            .filter_map(|index| old[index].take())
            .collect();
        self.changed();
        Ok(())
    }

    /// Sets the volume (clamped to `0..=4`).
    pub(crate) fn set_volume(
        &mut self,
        controller: &mut Controller,
        id: &str,
        volume: f32,
    ) -> Result<SoundInfo, ServiceError> {
        if !volume.is_finite() {
            return Err(ServiceError::InvalidSoundSettings(
                "the volume must be a finite number",
            ));
        }
        let index = self.index_of(id)?;
        let volume = clamp_volume(volume);
        let slot = &mut self.slots[index];
        if slot.is_ready() {
            controller
                .set_volume(slot.record.id, volume)
                .map_err(|error| control_error(id, error))?;
        }
        slot.record.volume = volume;
        self.changed();
        Ok(self.slots[index].info())
    }

    /// Sets the trim window. An end past the end of the file means "to the end".
    pub(crate) fn set_trim(
        &mut self,
        controller: &mut Controller,
        id: &str,
        start_ms: u32,
        end_ms: Option<u32>,
    ) -> Result<SoundInfo, ServiceError> {
        let index = self.index_of(id)?;
        if end_ms.is_some_and(|end| end <= start_ms) {
            return Err(ServiceError::InvalidSoundSettings(
                "the trim end must come after the trim start",
            ));
        }
        let slot = &mut self.slots[index];
        let end_ms = match slot.duration_ms {
            Some(duration) if start_ms >= duration => {
                return Err(ServiceError::InvalidSoundSettings(
                    "the trim start is past the end of the sound",
                ));
            }
            Some(duration) => end_ms.filter(|end| *end < duration),
            None => end_ms,
        };
        if slot.is_ready() {
            controller
                .set_trim(
                    slot.record.id,
                    ms_to_frames(start_ms),
                    end_ms.map(ms_to_frames),
                )
                .map_err(|error| control_error(id, error))?;
        }
        slot.record.trim_start_ms = start_ms;
        slot.record.trim_end_ms = end_ms;
        self.changed();
        Ok(self.slots[index].info())
    }

    pub(crate) fn set_mode(
        &mut self,
        controller: &mut Controller,
        id: &str,
        mode: SoundMode,
    ) -> Result<SoundInfo, ServiceError> {
        let index = self.index_of(id)?;
        let slot = &mut self.slots[index];
        if slot.is_ready() {
            controller
                .set_mode(slot.record.id, PlayMode::from(mode))
                .map_err(|error| control_error(id, error))?;
        }
        slot.record.mode = mode;
        self.changed();
        Ok(self.slots[index].info())
    }

    pub(crate) fn set_colour(&mut self, id: &str, colour: &str) -> Result<SoundInfo, ServiceError> {
        let index = self.index_of(id)?;
        if !SOUND_COLOURS.contains(&colour) {
            return Err(ServiceError::InvalidSoundSettings("unknown colour"));
        }
        self.slots[index].record.colour = colour.to_owned();
        self.changed();
        Ok(self.slots[index].info())
    }

    /// Binds (or, with `None`, unbinds) the sound's global shortcut. Refuses a binding that an
    /// effects action or another sound already holds.
    pub(crate) fn set_shortcut(
        &mut self,
        id: &str,
        shortcut: Option<String>,
        effects: &ShortcutBindings,
    ) -> Result<SoundInfo, ServiceError> {
        let index = self.index_of(id)?;
        let shortcut = normalize_binding(shortcut)?;
        if let Some(binding) = &shortcut {
            let key = canonical_binding_key(binding);
            if effects
                .bound()
                .any(|bound| canonical_binding_key(bound) == key)
            {
                return Err(ServiceError::ShortcutConflict {
                    shortcut: binding.clone(),
                    owner: "an effects action".to_owned(),
                });
            }
            if let Some(owner) = self.shortcut_owner(&key, Some(index)) {
                return Err(ServiceError::ShortcutConflict {
                    shortcut: binding.clone(),
                    owner: owner.to_owned(),
                });
            }
        }
        self.slots[index].record.shortcut = shortcut;
        self.changed();
        Ok(self.slots[index].info())
    }

    /// The name of the sound holding the shortcut whose canonical form is `key`, ignoring the
    /// sound at index `except`.
    pub(crate) fn shortcut_owner(&self, key: &str, except: Option<usize>) -> Option<&str> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != except)
            .find(|(_, slot)| {
                slot.record
                    .shortcut
                    .as_deref()
                    .is_some_and(|bound| canonical_binding_key(bound) == key)
            })
            .map(|(_, slot)| slot.record.name.as_str())
    }

    pub(crate) fn shortcuts(&self) -> Vec<SoundShortcut> {
        self.slots
            .iter()
            .filter_map(|slot| {
                Some(SoundShortcut {
                    id: id_to_string(slot.record.id),
                    accelerator: slot.record.shortcut.clone()?,
                })
            })
            .collect()
    }

    /// Decodes the file of the sound again (after it was replaced or restored).
    pub(crate) fn reload(&mut self, id: &str) -> Result<SoundInfo, ServiceError> {
        let index = self.index_of(id)?;
        self.queue_decode(index);
        Ok(self.slots[index].info())
    }

    /// What pressing the sound does, honouring its mode.
    pub(crate) fn trigger(
        &self,
        controller: &mut Controller,
        running: bool,
        id: &str,
    ) -> Result<(), ServiceError> {
        self.act(controller, running, id, Controller::play)
    }

    /// Stops the sound if it plays and starts it otherwise, whatever its mode.
    pub(crate) fn toggle(
        &self,
        controller: &mut Controller,
        running: bool,
        id: &str,
    ) -> Result<(), ServiceError> {
        self.act(controller, running, id, Controller::toggle)
    }

    /// Stops the sound. Nothing to do (and no error) when the engine is stopped or the sound is
    /// not loaded.
    pub(crate) fn stop(
        &self,
        controller: &mut Controller,
        running: bool,
        id: &str,
    ) -> Result<(), ServiceError> {
        let slot = &self.slots[self.index_of(id)?];
        if !running || !slot.is_ready() {
            return Ok(());
        }
        controller
            .stop(slot.record.id)
            .map_err(|error| control_error(id, error))
    }

    pub(crate) fn stop_all(
        &self,
        controller: &mut Controller,
        running: bool,
    ) -> Result<(), ServiceError> {
        if !running {
            return Ok(());
        }
        controller
            .stop_all()
            .map_err(|error| control_error("", error))
    }

    /// Hands finished decodes to the player and returns the entries whose state changed.
    pub(crate) fn drain(&mut self, controller: &mut Controller) -> Vec<SoundInfo> {
        let mut pending = std::mem::take(&mut self.deferred);
        pending.extend(self.loader.collect());
        let mut changed = Vec::new();
        for loaded in pending {
            let Some(index) = self.slots.iter().position(|slot| {
                slot.record.id == loaded.id && slot.generation == loaded.generation
            }) else {
                continue;
            };
            match self.apply(controller, index, loaded.outcome) {
                Some(outcome) => self.deferred.push(Loaded {
                    id: loaded.id,
                    generation: loaded.generation,
                    outcome,
                }),
                None => changed.push(self.slots[index].info()),
            }
        }
        changed
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.changed();
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty.is_dirty()
    }

    /// The write that is due at `now`, already serialised, or `None`.
    pub(crate) fn take_pending_save(
        &mut self,
        mix: SoundboardMix,
        now: Instant,
    ) -> Option<PendingSave> {
        if !self.dirty.is_due(now) {
            return None;
        }
        self.dirty.clear();
        self.prepare_save(mix)
    }

    /// The write of the current state, whether or not it is due; clears the dirty mark.
    pub(crate) fn take_save_now(&mut self, mix: SoundboardMix) -> Option<PendingSave> {
        self.dirty.clear();
        self.prepare_save(mix)
    }

    fn prepare_save(&self, mix: SoundboardMix) -> Option<PendingSave> {
        let path = self.path.as_ref()?;
        let library = Library {
            sounds: self.slots.iter().map(|slot| slot.record.clone()).collect(),
            next_id: self.next_id,
            mix,
        };
        Some(self.writer.prepare(path, encode(&library)))
    }

    fn changed(&mut self) {
        if self.path.is_some() {
            self.dirty.mark(Instant::now());
        }
    }

    fn index_of(&self, id: &str) -> Result<usize, ServiceError> {
        parse_id(id)
            .and_then(|runtime| self.slots.iter().position(|slot| slot.record.id == runtime))
            .ok_or_else(|| ServiceError::SoundNotFound(id.to_owned()))
    }

    fn allocate_id(&mut self) -> u32 {
        let id = self.next_id.max(1);
        self.next_id = id.saturating_add(1);
        id
    }

    fn admit(&self, path: &Path) -> Result<(), ServiceError> {
        if self.slots.len() >= MAX_LIBRARY_SOUNDS {
            return Err(ServiceError::SoundLimitReached {
                limit: MAX_LIBRARY_SOUNDS,
            });
        }
        let metadata = std::fs::metadata(path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ServiceError::SoundFileMissing
            } else {
                ServiceError::SoundFileUnreadable
            }
        })?;
        if !metadata.is_file() {
            return Err(ServiceError::SoundFileMissing);
        }
        if metadata.len() > MAX_FILE_BYTES {
            return Err(ServiceError::SoundFileTooLarge);
        }
        let supported = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                SOUND_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
            });
        if !supported {
            return Err(ServiceError::SoundUnsupportedFormat);
        }
        Ok(())
    }

    fn push_loading(&mut self, record: SoundRecord) -> usize {
        self.slots.push(Slot {
            record,
            state: SlotState::Loading,
            duration_ms: None,
            overview: Vec::new(),
            generation: 0,
        });
        let index = self.slots.len() - 1;
        self.queue_decode(index);
        index
    }

    fn queue_decode(&mut self, index: usize) {
        self.next_generation += 1;
        let slot = &mut self.slots[index];
        slot.generation = self.next_generation;
        slot.state = SlotState::Loading;
        self.loader.submit(Job {
            id: slot.record.id,
            generation: slot.generation,
            path: slot.record.path.clone(),
        });
    }

    fn act(
        &self,
        controller: &mut Controller,
        running: bool,
        id: &str,
        action: fn(&mut Controller, SoundId) -> Result<(), ControlError>,
    ) -> Result<(), ServiceError> {
        let slot = &self.slots[self.index_of(id)?];
        if !running {
            return Err(ServiceError::NotRunning);
        }
        if !slot.is_ready() {
            return Err(ServiceError::SoundNotReady);
        }
        action(controller, slot.record.id).map_err(|error| control_error(id, error))
    }

    /// Loads a decoded sound into the player. Gives the result back when the player's command
    /// queue is full, so that it is tried again on the next drain.
    fn apply(
        &mut self,
        controller: &mut Controller,
        index: usize,
        outcome: Result<Decoded, LoadFailure>,
    ) -> Option<Result<Decoded, LoadFailure>> {
        let slot = &mut self.slots[index];
        let decoded = match outcome {
            Ok(decoded) => decoded,
            Err(failure) => {
                unload_quietly(controller, slot.record.id);
                slot.fail(failure);
                return None;
            }
        };
        let frames = decoded.buffer.len();
        let settings = settings_for(&slot.record, frames);
        match controller.load(slot.record.id, Arc::clone(&decoded.buffer), settings) {
            Ok(()) => {
                slot.state = SlotState::Ready;
                slot.duration_ms = Some(frames_to_ms(frames));
                slot.overview = decoded.overview;
                None
            }
            Err(ControlError::QueueFull) => Some(Ok(decoded)),
            Err(error) => {
                unload_quietly(controller, slot.record.id);
                slot.fail(failure_of(error));
                None
            }
        }
    }
}

fn unload_quietly(controller: &mut Controller, id: SoundId) {
    if controller.is_loaded(id) {
        let _ = controller.unload(id);
    }
}

/// The player settings of a sound once its length is known. A trim window that no longer fits
/// the file (it was replaced by a shorter one) falls back to the whole file.
fn settings_for(record: &SoundRecord, frames: usize) -> SoundSettings {
    let start = ms_to_frames(record.trim_start_ms);
    let end = record.trim_end_ms.map(ms_to_frames);
    let (start, end) = if start >= frames {
        (0, None)
    } else {
        (start, end.filter(|end| *end > start))
    };
    SoundSettings {
        volume: record.volume,
        trim_start_frames: start,
        trim_end_frames: end,
        mode: record.mode.into(),
    }
}

fn failure_of(error: ControlError) -> LoadFailure {
    match error {
        ControlError::BudgetExceeded => LoadFailure::MemoryBudget,
        ControlError::TooManySounds => LoadFailure::TooManySounds,
        ControlError::TooLong => LoadFailure::TooLong,
        ControlError::Empty => LoadFailure::Empty,
        _ => LoadFailure::Failed,
    }
}

fn control_error(id: &str, error: ControlError) -> ServiceError {
    match error {
        ControlError::UnknownSound(_) => ServiceError::SoundNotFound(id.to_owned()),
        ControlError::QueueFull => ServiceError::SoundBusy,
        ControlError::InvalidValue => {
            ServiceError::InvalidSoundSettings("the player rejected the value")
        }
        other => failure_of(other).into_error(),
    }
}

#[cfg(test)]
#[path = "library_tests.rs"]
mod tests;
