//! Typed decoding errors.

use std::fmt;

/// Why a sound file could not be turned into audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// Not a WAV, MP3, OGG/Vorbis or FLAC file, or a layout this app does not play
    /// (more than two channels, a format change in the middle of the stream).
    Unsupported,
    /// The file could not be read or is damaged or truncated.
    Unreadable(String),
    /// The sound is longer than [`MAX_SOUND_SECONDS`](crate::MAX_SOUND_SECONDS).
    TooLong,
    /// The file is larger than [`MAX_FILE_BYTES`](crate::MAX_FILE_BYTES).
    TooLarge,
    /// The file decodes to no audio.
    Empty,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("unsupported audio format"),
            Self::Unreadable(reason) => write!(f, "unreadable audio file: {reason}"),
            Self::TooLong => f.write_str("sound is longer than the allowed duration"),
            Self::TooLarge => f.write_str("file is larger than the allowed size"),
            Self::Empty => f.write_str("file contains no audio"),
        }
    }
}

impl std::error::Error for DecodeError {}
