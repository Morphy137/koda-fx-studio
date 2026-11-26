//! Soundboard for Koda FX: offline decoding of sound files and a real-time polyphonic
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
/// Longest accepted sound, in seconds (15 minutes).
pub const MAX_SOUND_SECONDS: u32 = 15 * 60;
/// Longest accepted sound, in frames at [`SAMPLE_RATE`].
pub const MAX_SOUND_FRAMES: usize = SAMPLE_RATE as usize * MAX_SOUND_SECONDS as usize;
/// Longest sound that is kept in memory all the time. Longer sounds (up to
/// [`MAX_SOUND_SECONDS`]) are loaded when needed and released after a while without use.
pub const SHORT_SOUND_SECONDS: u32 = 60;
/// [`SHORT_SOUND_SECONDS`] in frames at [`SAMPLE_RATE`].
pub const SHORT_SOUND_FRAMES: usize = SAMPLE_RATE as usize * SHORT_SOUND_SECONDS as usize;
/// Bytes of one decoded stereo frame.
pub const BYTES_PER_FRAME: usize = std::mem::size_of::<[f32; 2]>();
/// Memory budget for all sounds loaded in a player together (1 GiB, about 3 sounds of the
/// maximum length or 46 minutes of stereo audio).
pub const MAX_TOTAL_SOUND_BYTES: usize = 1024 * 1024 * 1024;
/// Largest decoded size of one sound, in bytes (about 330 MiB: [`MAX_SOUND_FRAMES`]).
pub const MAX_DECODED_BYTES: usize = MAX_SOUND_FRAMES * BYTES_PER_FRAME;
const _: () = assert!(MAX_DECODED_BYTES <= MAX_TOTAL_SOUND_BYTES);
/// Largest accepted input file, in bytes (512 MiB). It fits [`MAX_SOUND_SECONDS`] of uncompressed
/// 96 kHz / 24-bit stereo WAV (about 494 MiB), the heaviest format worth importing; 48 kHz /
/// 24-bit stereo (about 247 MiB) and any FLAC, MP3 or Ogg of that length fit comfortably.
pub const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

/// Converts seconds to a frame count at [`SAMPLE_RATE`] (negative and non-finite become 0).
pub fn seconds_to_frames(seconds: f64) -> usize {
    if !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    (seconds * f64::from(SAMPLE_RATE)).round() as usize
}
