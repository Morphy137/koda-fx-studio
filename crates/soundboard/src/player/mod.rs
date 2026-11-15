//! The real-time polyphonic player.
//!
//! [`player`] returns a [`Controller`] for the control thread and a [`Player`] for the audio
//! thread. Commands travel over a lock-free SPSC queue; everything the audio thread must let go
//! of (sample buffers) travels back over a second queue and is dropped by the controller, so the
//! audio thread never allocates or frees. What is playing, and where, is published through
//! atomics that a [`PlaybackReader`] reads from any thread.
//!
//! Semantics, per sound:
//! * [`PlayMode::OneShot`]: `play` starts the sound; `play` again restarts it.
//! * [`PlayMode::Loop`]: like one-shot but wraps at the trim end until stopped.
//! * [`PlayMode::Toggle`]: `play` starts the sound; `play` again stops it.
//! * `toggle` stops a playing sound and starts a stopped one, whatever its mode.
//!
//! A sound has at most one voice, so a retrigger never layers copies of itself. Starts, stops and
//! retriggers ramp the voice gain over [`FADE_FRAMES`]; a retrigger fades the old position out,
//! then restarts from the trim start.

mod audio;
mod control;
mod playback;

use std::sync::Arc;

pub use audio::Player;
pub use control::{ControlError, Controller};
pub use playback::{PlaybackReader, PlaybackState};

use playback::PlaybackShared;

/// Caller-chosen identifier of a loaded sound.
pub type SoundId = u32;
/// Decoded stereo frames at the engine rate, shared between control and audio side.
pub type SoundBuffer = Arc<[[f32; 2]]>;

/// Simultaneous voices (distinct sounds playing at once).
pub const MAX_VOICES: usize = 16;
/// Sounds that can be loaded at once.
pub const MAX_SOUNDS: usize = 128;
/// Highest per-sound volume (linear, +12 dB).
pub const MAX_VOLUME: f32 = 4.0;
/// Length of the start, stop and retrigger ramps: 5 ms at 48 kHz.
pub const FADE_FRAMES: usize = 240;
/// Capacity of the control-to-audio command queue.
pub const COMMAND_QUEUE_CAPACITY: usize = 256;
/// Capacity of the audio-to-control garbage queue. It exceeds the commands in flight plus the
/// voices and sounds that can retire a buffer, so it cannot overflow while the controller
/// collects on every call.
pub const GARBAGE_QUEUE_CAPACITY: usize = 512;

const _: () = assert!(GARBAGE_QUEUE_CAPACITY > COMMAND_QUEUE_CAPACITY + MAX_VOICES + MAX_SOUNDS);
const _: () = assert!(MAX_VOICES >= 8);
const _: () = assert!(MAX_SOUNDS <= COMMAND_QUEUE_CAPACITY);

/// What pressing a sound does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayMode {
    /// Plays once; pressing again restarts it.
    #[default]
    OneShot,
    /// Plays until stopped, wrapping at the trim end; pressing again restarts it.
    Loop,
    /// Plays once; pressing again stops it.
    Toggle,
}

/// Per-sound playback settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundSettings {
    /// Linear gain in `0..=MAX_VOLUME`.
    pub volume: f32,
    /// First frame played.
    pub trim_start_frames: usize,
    /// Frame after the last one played; `None` plays to the end of the buffer.
    pub trim_end_frames: Option<usize>,
    pub mode: PlayMode,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            volume: 1.0,
            trim_start_frames: 0,
            trim_end_frames: None,
            mode: PlayMode::OneShot,
        }
    }
}

/// A control-to-audio message. Only `Load` owns heap data and it moves into the player.
pub(crate) enum Command {
    Load {
        id: SoundId,
        buffer: SoundBuffer,
        settings: SoundSettings,
    },
    Unload(SoundId),
    Play(SoundId),
    Stop(SoundId),
    Toggle(SoundId),
    StopAll,
    SetVolume(SoundId, f32),
    SetTrim {
        id: SoundId,
        start: usize,
        end: Option<usize>,
    },
    SetMode(SoundId, PlayMode),
}

/// A controller with no player yet: it records loads and settings, and
/// [`Controller::attach_player`] later creates a player that starts with all of them.
pub fn controller() -> Controller {
    Controller::new(Arc::new(PlaybackShared::new()))
}

/// Creates the two halves of a player. Construct outside the audio callback.
pub fn player() -> (Controller, Player) {
    let mut controller = controller();
    let player = controller.attach_player();
    (controller, player)
}
