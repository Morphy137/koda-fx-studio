//! The data model of the soundboard library: what is stored, and what the UI is shown.

use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use fs_soundboard::{PlayMode, SAMPLE_RATE};
use serde::{Deserialize, Serialize};

/// Most sounds the library holds (the player's limit).
pub const MAX_LIBRARY_SOUNDS: usize = fs_soundboard::MAX_SOUNDS;
/// Longest sound name, in characters.
pub const MAX_SOUND_NAME_CHARS: usize = 64;
/// Peak values in a sound's waveform overview.
pub const OVERVIEW_POINTS: usize = 200;
/// Highest per-sound volume (linear gain, +12 dB).
pub const MAX_SOUND_VOLUME: f32 = fs_soundboard::MAX_VOLUME;
/// Volume of a new sound: unity gain.
pub const DEFAULT_SOUND_VOLUME: f32 = 1.0;
/// How long a long sound stays in memory after it was last used.
pub const LONG_SOUND_IDLE_RELEASE: Duration = Duration::from_secs(10 * 60);
/// Longest sound kept in memory all the time, in milliseconds. Longer ones load on demand.
pub const SHORT_SOUND_MS: u32 = fs_soundboard::SHORT_SOUND_SECONDS * 1_000;
/// Hue ids a sound can be coloured with: the UI's hue ids.
pub const SOUND_COLOURS: [&str; 7] = [
    "accent", "red", "orange", "yellow", "green", "blue", "purple",
];
/// File extensions accepted when adding sounds (the decoder probes the content anyway).
pub const SOUND_EXTENSIONS: [&str; 6] = ["wav", "wave", "mp3", "ogg", "oga", "flac"];

const MS_PER_SECOND: u64 = 1_000;

/// What pressing a sound does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundMode {
    /// Plays once; pressing again restarts it.
    #[default]
    OneShot,
    /// Plays until stopped; pressing again restarts it.
    Loop,
    /// Plays once; pressing again stops it.
    Toggle,
}

impl From<SoundMode> for PlayMode {
    fn from(mode: SoundMode) -> Self {
        match mode {
            SoundMode::OneShot => Self::OneShot,
            SoundMode::Loop => Self::Loop,
            SoundMode::Toggle => Self::Toggle,
        }
    }
}

/// Whether a sound can be played right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundState {
    /// The file is being decoded.
    Loading,
    /// Decoded and loaded into the player.
    Ready,
    /// A long sound that is known but not in memory; pressing it loads it first.
    OnDemand,
    /// A long sound that is being decoded because it was pressed; it starts as soon as it is
    /// loaded, and pressing it (or stopping it) again cancels that.
    Preparing,
    /// The file is missing, unreadable or cannot be decoded; `error` says why.
    Unavailable,
}

/// The size and modification time of an audio file: changes when the file is replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileStamp {
    pub(crate) bytes: u64,
    pub(crate) modified_ms: u64,
}

impl FileStamp {
    /// The stamp of the file at `path`; `None` when it cannot be read.
    pub(crate) fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self {
            bytes: metadata.len(),
            modified_ms: u64::try_from(modified.as_millis()).ok()?,
        })
    }
}

/// What is known of a long sound's file without decoding it again (stored in the library file).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Analysis {
    pub(crate) duration_ms: u32,
    pub(crate) overview: Vec<f32>,
    pub(crate) stamp: FileStamp,
}

/// A sound as the library stores it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SoundRecord {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) volume: f32,
    pub(crate) trim_start_ms: u32,
    pub(crate) trim_end_ms: Option<u32>,
    pub(crate) mode: SoundMode,
    pub(crate) colour: String,
    pub(crate) shortcut: Option<String>,
    /// Present for long sounds once their file was analysed.
    pub(crate) analysis: Option<Analysis>,
}

/// A sound as the UI sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SoundInfo {
    pub id: String,
    pub name: String,
    /// Absolute path of the audio file (the application never copies it).
    pub path: String,
    pub state: SoundState,
    /// Whether the sound is longer than the short threshold: it loads on demand and is released
    /// from memory after [`LONG_SOUND_IDLE_RELEASE`]. `false` until its length is known.
    pub long: bool,
    /// Error code (`audio.sound_*`) when `state` is `unavailable`.
    pub error: Option<&'static str>,
    /// Length of the whole file; `null` until it is decoded.
    pub duration_ms: Option<u32>,
    /// Linear gain in `0..=4` (1 is unity).
    pub volume: f32,
    pub trim_start_ms: u32,
    /// `null` plays to the end of the file.
    pub trim_end_ms: Option<u32>,
    pub mode: SoundMode,
    /// One of the UI hue ids.
    pub colour: String,
    pub shortcut: Option<String>,
    /// Peak amplitude (`0..=1`) of up to [`OVERVIEW_POINTS`] equal slices of the whole file;
    /// empty until it is decoded.
    pub overview: Vec<f32>,
}

/// A path that [`AudioService::soundboard_add`](crate::AudioService::soundboard_add) refused.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RejectedSound {
    pub path: String,
    /// Error code (`audio.*`).
    pub code: &'static str,
    pub message: String,
}

/// The result of adding sounds: the new entries (still loading) and the refused paths.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AddOutcome {
    pub added: Vec<SoundInfo>,
    pub rejected: Vec<RejectedSound>,
}

/// A sound with a global shortcut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SoundShortcut {
    pub id: String,
    pub accelerator: String,
}

/// Where one playing sound is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlaybackInfo {
    pub id: String,
    /// Time played since the trim start.
    pub position_ms: u32,
    /// Time between the trim start and the trim end.
    pub length_ms: u32,
}

pub(crate) fn frames_to_ms(frames: usize) -> u32 {
    let ms = (frames as u64).saturating_mul(MS_PER_SECOND) / u64::from(SAMPLE_RATE);
    u32::try_from(ms).unwrap_or(u32::MAX)
}

pub(crate) fn ms_to_frames(ms: u32) -> usize {
    (u64::from(ms) * u64::from(SAMPLE_RATE) / MS_PER_SECOND) as usize
}

/// Text form of a sound id.
pub(crate) fn id_to_string(id: u32) -> String {
    format!("snd-{id}")
}

/// The numeric id behind an [`id_to_string`] text.
pub(crate) fn parse_id(text: &str) -> Option<u32> {
    text.strip_prefix("snd-")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_reject_foreign_text() {
        assert_eq!(parse_id(&id_to_string(42)), Some(42));
        assert_eq!(parse_id("42"), None);
        assert_eq!(parse_id("snd-x"), None);
    }

    #[test]
    fn time_conversions_use_the_engine_rate() {
        assert_eq!(ms_to_frames(1_000), 48_000);
        assert_eq!(frames_to_ms(48_000), 1_000);
        assert_eq!(frames_to_ms(47), 0);
    }
}
