//! Soundboard for Fifine Studio: offline decoding of sound files and a real-time polyphonic
//! player.
//!
//! * [`decode_file`] turns WAV, MP3, OGG/Vorbis and FLAC files into stereo `f32` frames at the
//!   engine rate. It allocates and does I/O, so it runs on a control or worker thread only.
//! * [`player`] builds a [`Controller`] (control thread) and a [`Player`] (audio thread) linked
//!   by lock-free queues. The player never allocates, locks, logs or frees memory.

mod decode;
mod error;
mod resample;

pub mod player;

pub use decode::{DecodedAudio, decode_file};
pub use error::DecodeError;
pub use player::{
    ControlError, Controller, MAX_SOUNDS, MAX_VOICES, MAX_VOLUME, PlayMode, PlaybackReader,
    PlaybackState, Player, SoundBuffer, SoundId, SoundSettings, controller, player,
};

/// Sample rate of every decoded sound and of the player: the engine rate.
pub const SAMPLE_RATE: u32 = 48_000;
/// Longest accepted sound, in seconds.
pub const MAX_SOUND_SECONDS: u32 = 60;
/// Longest accepted sound, in frames at [`SAMPLE_RATE`].
pub const MAX_SOUND_FRAMES: usize = SAMPLE_RATE as usize * MAX_SOUND_SECONDS as usize;
/// Bytes of one decoded stereo frame.
pub const BYTES_PER_FRAME: usize = std::mem::size_of::<[f32; 2]>();
/// Memory budget for all sounds loaded in a player together (256 MiB, about 23 minutes of
/// stereo audio).
pub const MAX_TOTAL_SOUND_BYTES: usize = 256 * 1024 * 1024;
/// Largest accepted input file, in bytes.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Converts seconds to a frame count at [`SAMPLE_RATE`] (negative and non-finite become 0).
pub fn seconds_to_frames(seconds: f64) -> usize {
    if !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    (seconds * f64::from(SAMPLE_RATE)).round() as usize
}
