//! The control-thread half of the player.

use std::fmt;
use std::sync::Arc;

use rtrb::{Consumer, Producer, RingBuffer};

use super::audio::Player;
use super::playback::{PlaybackReader, PlaybackShared};
use super::{
    COMMAND_QUEUE_CAPACITY, Command, GARBAGE_QUEUE_CAPACITY, MAX_SOUNDS, MAX_VOLUME, PlayMode,
    SoundBuffer, SoundId, SoundSettings,
};
use crate::{BYTES_PER_FRAME, MAX_SOUND_FRAMES, MAX_TOTAL_SOUND_BYTES};

/// Why a controller call was rejected. Nothing changed when one is returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlError {
    /// No sound with this id is loaded.
    UnknownSound(SoundId),
    /// The buffer is longer than [`MAX_SOUND_FRAMES`].
    TooLong,
    /// The buffer has no frames.
    Empty,
    /// Loading it would exceed [`MAX_TOTAL_SOUND_BYTES`].
    BudgetExceeded,
    /// [`MAX_SOUNDS`] sounds are already loaded.
    TooManySounds,
    /// A non-finite or out-of-range value, or a trim window with no audio in it.
    InvalidValue,
    /// The audio thread has not consumed earlier commands yet; retry shortly.
    QueueFull,
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSound(id) => write!(f, "sound {id} is not loaded"),
            Self::TooLong => f.write_str("sound is longer than the allowed duration"),
            Self::Empty => f.write_str("sound has no audio"),
            Self::BudgetExceeded => f.write_str("sound memory budget exceeded"),
            Self::TooManySounds => f.write_str("too many sounds loaded"),
            Self::InvalidValue => f.write_str("invalid value"),
            Self::QueueFull => f.write_str("command queue is full"),
        }
    }
}

impl std::error::Error for ControlError {}

/// What the controller remembers of a loaded sound, so a new player can be filled again.
struct CatalogEntry {
    id: SoundId,
    buffer: SoundBuffer,
    settings: SoundSettings,
}

/// Controls a [`Player`] from a non-real-time thread. Every call is non-blocking.
///
/// The controller keeps the loaded buffers and settings, so [`Controller::attach_player`] can
/// give a fresh player the same sounds (the engine consumes the player when it stops). While no
/// player is attached, commands only update that record.
pub struct Controller {
    commands: Producer<Command>,
    garbage: Consumer<SoundBuffer>,
    catalog: Vec<CatalogEntry>,
    loaded_bytes: usize,
    shared: Arc<PlaybackShared>,
}

impl Controller {
    pub(super) fn new(shared: Arc<PlaybackShared>) -> Self {
        // Placeholder queues, replaced by the first `attach_player`.
        let (commands, _) = RingBuffer::new(1);
        let (_, garbage) = RingBuffer::new(1);
        Self {
            commands,
            garbage,
            catalog: Vec::with_capacity(MAX_SOUNDS),
            loaded_bytes: 0,
            shared,
        }
    }

    /// Creates a player wired to this controller and loads every known sound into it. Any
    /// earlier player is disconnected. Voices restart idle.
    pub fn attach_player(&mut self) -> Player {
        let (commands, command_consumer) = RingBuffer::new(COMMAND_QUEUE_CAPACITY);
        let (garbage_producer, garbage) = RingBuffer::new(GARBAGE_QUEUE_CAPACITY);
        self.commands = commands;
        self.garbage = garbage;
        self.shared.clear_all();
        for entry in &self.catalog {
            // The queue holds at least `MAX_SOUNDS` commands, so this cannot fail.
            let _ = self.commands.push(Command::Load {
                id: entry.id,
                buffer: Arc::clone(&entry.buffer),
                settings: entry.settings,
            });
        }
        Player::new(command_consumer, garbage_producer, Arc::clone(&self.shared))
    }

    /// A handle to read what is playing, usable from any thread.
    pub fn playback(&self) -> PlaybackReader {
        PlaybackReader::new(Arc::clone(&self.shared))
    }

    /// Drops buffers the audio thread has released. Called by every other method.
    pub fn collect(&mut self) {
        while self.garbage.pop().is_ok() {}
    }

    /// Loads (or replaces) a sound. A replaced sound that is playing fades out.
    pub fn load(
        &mut self,
        id: SoundId,
        buffer: SoundBuffer,
        settings: SoundSettings,
    ) -> Result<(), ControlError> {
        self.collect();
        let frames = buffer.len();
        if frames == 0 {
            return Err(ControlError::Empty);
        }
        if frames > MAX_SOUND_FRAMES {
            return Err(ControlError::TooLong);
        }
        validate_settings(&settings, frames)?;
        let position = self.position_of(id);
        let replaced_bytes = position.map_or(0, |index| {
            self.catalog[index].buffer.len() * BYTES_PER_FRAME
        });
        let new_bytes = frames * BYTES_PER_FRAME;
        if self.loaded_bytes - replaced_bytes + new_bytes > MAX_TOTAL_SOUND_BYTES {
            return Err(ControlError::BudgetExceeded);
        }
        if position.is_none() && self.catalog.len() >= MAX_SOUNDS {
            return Err(ControlError::TooManySounds);
        }
        self.send(Command::Load {
            id,
            buffer: Arc::clone(&buffer),
            settings,
        })?;
        let entry = CatalogEntry {
            id,
            buffer,
            settings,
        };
        match position {
            Some(index) => self.catalog[index] = entry,
            None => self.catalog.push(entry),
        }
        self.loaded_bytes = self.loaded_bytes - replaced_bytes + new_bytes;
        Ok(())
    }

    /// Unloads a sound; if it is playing it fades out first.
    pub fn unload(&mut self, id: SoundId) -> Result<(), ControlError> {
        self.collect();
        let index = self.require(id)?;
        self.send(Command::Unload(id))?;
        let removed = self.catalog.remove(index);
        self.loaded_bytes -= removed.buffer.len() * BYTES_PER_FRAME;
        Ok(())
    }

    /// Presses the sound: starts it, or retriggers it, or stops it (toggle mode).
    pub fn play(&mut self, id: SoundId) -> Result<(), ControlError> {
        self.simple(id, Command::Play(id))
    }

    /// Stops the sound with a short fade.
    pub fn stop(&mut self, id: SoundId) -> Result<(), ControlError> {
        self.simple(id, Command::Stop(id))
    }

    /// Stops the sound if it plays, starts it otherwise, whatever its mode.
    pub fn toggle(&mut self, id: SoundId) -> Result<(), ControlError> {
        self.simple(id, Command::Toggle(id))
    }

    /// Stops every sound with a short fade.
    pub fn stop_all(&mut self) -> Result<(), ControlError> {
        self.collect();
        self.send(Command::StopAll)
    }

    /// Sets the volume, clamped to `0..=MAX_VOLUME`; a non-finite value is rejected. Applies to
    /// a playing sound too, smoothed.
    pub fn set_volume(&mut self, id: SoundId, volume: f32) -> Result<(), ControlError> {
        self.collect();
        let index = self.require(id)?;
        if !volume.is_finite() {
            return Err(ControlError::InvalidValue);
        }
        let volume = volume.clamp(0.0, MAX_VOLUME);
        self.send(Command::SetVolume(id, volume))?;
        self.catalog[index].settings.volume = volume;
        Ok(())
    }

    /// Sets the trim window in frames. It applies the next time the sound starts (including a
    /// retrigger). The window must contain audio.
    pub fn set_trim(
        &mut self,
        id: SoundId,
        start_frames: usize,
        end_frames: Option<usize>,
    ) -> Result<(), ControlError> {
        self.collect();
        let index = self.require(id)?;
        let mut settings = self.catalog[index].settings;
        settings.trim_start_frames = start_frames;
        settings.trim_end_frames = end_frames;
        validate_settings(&settings, self.catalog[index].buffer.len())?;
        self.send(Command::SetTrim {
            id,
            start: start_frames,
            end: end_frames,
        })?;
        self.catalog[index].settings = settings;
        Ok(())
    }

    /// Sets the mode; it applies the next time the sound is pressed.
    pub fn set_mode(&mut self, id: SoundId, mode: PlayMode) -> Result<(), ControlError> {
        self.collect();
        let index = self.require(id)?;
        self.send(Command::SetMode(id, mode))?;
        self.catalog[index].settings.mode = mode;
        Ok(())
    }

    pub fn is_loaded(&self, id: SoundId) -> bool {
        self.position_of(id).is_some()
    }

    pub fn settings(&self, id: SoundId) -> Option<SoundSettings> {
        self.position_of(id)
            .map(|index| self.catalog[index].settings)
    }

    /// Frames of the buffer loaded under `id`.
    pub fn loaded_frames(&self, id: SoundId) -> Option<usize> {
        self.position_of(id)
            .map(|index| self.catalog[index].buffer.len())
    }

    pub fn loaded_count(&self) -> usize {
        self.catalog.len()
    }

    /// Bytes of sample data held by the loaded sounds.
    pub fn loaded_bytes(&self) -> usize {
        self.loaded_bytes
    }

    fn simple(&mut self, id: SoundId, command: Command) -> Result<(), ControlError> {
        self.collect();
        self.require(id)?;
        self.send(command)
    }

    fn position_of(&self, id: SoundId) -> Option<usize> {
        self.catalog.iter().position(|entry| entry.id == id)
    }

    fn require(&self, id: SoundId) -> Result<usize, ControlError> {
        self.position_of(id).ok_or(ControlError::UnknownSound(id))
    }

    fn send(&mut self, command: Command) -> Result<(), ControlError> {
        if self.commands.is_abandoned() {
            // No player is listening (not attached yet, or the engine that owned it stopped).
            // The catalog still records the change; `attach_player` replays it.
            return Ok(());
        }
        self.commands
            .push(command)
            .map_err(|_| ControlError::QueueFull)
    }
}

fn validate_settings(settings: &SoundSettings, frames: usize) -> Result<(), ControlError> {
    if !settings.volume.is_finite() || !(0.0..=MAX_VOLUME).contains(&settings.volume) {
        return Err(ControlError::InvalidValue);
    }
    let end = settings.trim_end_frames.unwrap_or(frames).min(frames);
    if settings.trim_start_frames >= end {
        return Err(ControlError::InvalidValue);
    }
    Ok(())
}
