//! Lock-free playback state: written by the audio thread, read from anywhere.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::{MAX_VOICES, SoundId};

const SOUND_SHIFT: u32 = 32;
const POSITION_MASK: u64 = u32::MAX as u64;
/// Marks a voice slot that is not playing. No real voice produces it: that would need a
/// position of `u32::MAX` frames.
const IDLE: u64 = u64::MAX;

/// Where one sound is, as published after each audio block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackState {
    pub sound: SoundId,
    /// Frames played since the trim start.
    pub position_frames: usize,
    /// Frames between the trim start and the trim end.
    pub length_frames: usize,
}

struct VoiceCell {
    /// Sound id in the high half, position in the low half, in one atomic so they are coherent.
    head: AtomicU64,
    length: AtomicU32,
}

pub(crate) struct PlaybackShared {
    voices: [VoiceCell; MAX_VOICES],
    rejected_plays: AtomicU32,
}

impl PlaybackShared {
    pub(crate) fn new() -> Self {
        Self {
            voices: std::array::from_fn(|_| VoiceCell {
                head: AtomicU64::new(IDLE),
                length: AtomicU32::new(0),
            }),
            rejected_plays: AtomicU32::new(0),
        }
    }

    pub(crate) fn publish(&self, voice: usize, sound: SoundId, position: usize, length: usize) {
        let Some(cell) = self.voices.get(voice) else {
            return;
        };
        let position = u64::try_from(position)
            .unwrap_or(POSITION_MASK)
            .min(POSITION_MASK - 1);
        cell.length
            .store(u32::try_from(length).unwrap_or(u32::MAX), Ordering::Relaxed);
        cell.head.store(
            (u64::from(sound) << SOUND_SHIFT) | position,
            Ordering::Release,
        );
    }

    pub(crate) fn clear(&self, voice: usize) {
        if let Some(cell) = self.voices.get(voice) {
            cell.head.store(IDLE, Ordering::Release);
        }
    }

    pub(crate) fn clear_all(&self) {
        (0..MAX_VOICES).for_each(|voice| self.clear(voice));
    }

    pub(crate) fn note_rejected_play(&self) {
        self.rejected_plays.fetch_add(1, Ordering::Relaxed);
    }
}

/// Reads what is playing. Cheap to clone; safe to poll from a UI or any other thread.
#[derive(Clone)]
pub struct PlaybackReader {
    shared: Arc<PlaybackShared>,
}

impl PlaybackReader {
    pub(crate) fn new(shared: Arc<PlaybackShared>) -> Self {
        Self { shared }
    }

    /// The state of every voice, `None` for idle ones. A sound that is fading out is still
    /// reported until its voice is released.
    pub fn snapshot(&self) -> [Option<PlaybackState>; MAX_VOICES] {
        std::array::from_fn(|voice| {
            let cell = self.shared.voices.get(voice)?;
            let head = cell.head.load(Ordering::Acquire);
            if head == IDLE {
                return None;
            }
            Some(PlaybackState {
                sound: (head >> SOUND_SHIFT) as SoundId,
                position_frames: (head & POSITION_MASK) as usize,
                length_frames: cell.length.load(Ordering::Relaxed) as usize,
            })
        })
    }

    /// The playing voices.
    pub fn playing(&self) -> impl Iterator<Item = PlaybackState> {
        self.snapshot().into_iter().flatten()
    }

    /// Where `sound` is, if it is playing.
    pub fn state_of(&self, sound: SoundId) -> Option<PlaybackState> {
        self.playing().find(|state| state.sound == sound)
    }

    pub fn is_playing(&self, sound: SoundId) -> bool {
        self.state_of(sound).is_some()
    }

    pub fn any_playing(&self) -> bool {
        self.playing().next().is_some()
    }

    /// Plays ignored because every voice was busy, since the player was created.
    pub fn rejected_plays(&self) -> u32 {
        self.shared.rejected_plays.load(Ordering::Relaxed)
    }
}
