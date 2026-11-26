//! The soundboard: a persisted library of sound files, decoded in the background and played by
//! the real-time player of `fs-soundboard`.
//!
//! The service owns one [`Soundboard`](library::Soundboard); the UI reaches it through the
//! `soundboard_*` methods of `AudioService`.

mod failure;
mod library;
mod loader;
mod mix;
mod model;
mod overview;
mod persistence;
#[cfg(test)]
pub(crate) mod test_support;

use fs_soundboard::PlaybackReader;
use serde::Serialize;

pub use library::CheckedSoundFile;
pub(crate) use library::Soundboard;
pub use mix::SoundboardMix;
pub use model::{
    AddOutcome, LONG_SOUND_IDLE_RELEASE, MAX_LIBRARY_SOUNDS, MAX_SOUND_NAME_CHARS,
    MAX_SOUND_VOLUME, OVERVIEW_POINTS, PlaybackInfo, RejectedSound, SOUND_COLOURS,
    SOUND_EXTENSIONS, SoundInfo, SoundMode, SoundShortcut, SoundState,
};
pub(crate) use persistence::{LIBRARY_FILE_NAME, load as load_library};

/// Reads which sounds are playing and where. Cheap to clone and lock-free: poll it from any
/// thread without touching the service.
#[derive(Clone)]
pub struct PlaybackMonitor(PlaybackReader);

impl PlaybackMonitor {
    pub(crate) fn new(reader: PlaybackReader) -> Self {
        Self(reader)
    }

    /// The sounds that play right now.
    pub fn read(&self) -> Vec<PlaybackInfo> {
        self.0
            .playing()
            .map(|state| PlaybackInfo {
                id: model::id_to_string(state.sound),
                position_ms: model::frames_to_ms(state.position_frames),
                length_ms: model::frames_to_ms(state.length_frames),
            })
            .collect()
    }
}

/// The payload of the playback event: every sound that plays right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlaybackState {
    pub playing: Vec<PlaybackInfo>,
}
