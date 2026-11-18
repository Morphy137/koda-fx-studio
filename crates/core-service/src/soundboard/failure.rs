//! Why a sound could not be loaded, as stored on its entry and as an error.

use fs_soundboard::MAX_SOUND_SECONDS;

use super::model::MAX_LIBRARY_SOUNDS;
use crate::error::{
    CODE_SOUND_EMPTY, CODE_SOUND_FILE_MISSING, CODE_SOUND_FILE_TOO_LARGE,
    CODE_SOUND_FILE_UNREADABLE, CODE_SOUND_LIMIT_REACHED, CODE_SOUND_LOAD_FAILED,
    CODE_SOUND_MEMORY_BUDGET, CODE_SOUND_TOO_LONG, CODE_SOUND_UNSUPPORTED_FORMAT, ServiceError,
};

/// The reason a sound's file is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoadFailure {
    Missing,
    Unreadable,
    Unsupported,
    TooLong,
    TooLarge,
    Empty,
    MemoryBudget,
    TooManySounds,
    Failed,
}

impl LoadFailure {
    /// The error code the UI shows for this reason.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Missing => CODE_SOUND_FILE_MISSING,
            Self::Unreadable => CODE_SOUND_FILE_UNREADABLE,
            Self::Unsupported => CODE_SOUND_UNSUPPORTED_FORMAT,
            Self::TooLong => CODE_SOUND_TOO_LONG,
            Self::TooLarge => CODE_SOUND_FILE_TOO_LARGE,
            Self::Empty => CODE_SOUND_EMPTY,
            Self::MemoryBudget => CODE_SOUND_MEMORY_BUDGET,
            Self::TooManySounds => CODE_SOUND_LIMIT_REACHED,
            Self::Failed => CODE_SOUND_LOAD_FAILED,
        }
    }

    pub(crate) fn into_error(self) -> ServiceError {
        match self {
            Self::Missing => ServiceError::SoundFileMissing,
            Self::Unreadable => ServiceError::SoundFileUnreadable,
            Self::Unsupported => ServiceError::SoundUnsupportedFormat,
            Self::TooLong => ServiceError::SoundTooLong {
                seconds: MAX_SOUND_SECONDS,
            },
            Self::TooLarge => ServiceError::SoundFileTooLarge,
            Self::Empty => ServiceError::SoundEmpty,
            Self::MemoryBudget => ServiceError::SoundMemoryBudget,
            Self::TooManySounds => ServiceError::SoundLimitReached {
                limit: MAX_LIBRARY_SOUNDS,
            },
            Self::Failed => ServiceError::SoundLoadFailed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_failure_has_the_code_of_its_error() {
        for failure in [
            LoadFailure::Missing,
            LoadFailure::Unreadable,
            LoadFailure::Unsupported,
            LoadFailure::TooLong,
            LoadFailure::TooLarge,
            LoadFailure::Empty,
            LoadFailure::MemoryBudget,
            LoadFailure::TooManySounds,
            LoadFailure::Failed,
        ] {
            assert_eq!(failure.code(), failure.into_error().code());
        }
    }
}
