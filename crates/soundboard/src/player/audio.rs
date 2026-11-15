//! The audio-thread half of the player.
//!
//! Real-time rules for everything reachable from [`Player::render`]: no allocation, no locks, no
//! I/O, no logging, no panics and no freeing: buffers leave through the garbage queue.

use std::sync::Arc;

use rtrb::{Consumer, Producer};

use super::playback::PlaybackShared;
use super::{
    COMMAND_QUEUE_CAPACITY, Command, FADE_FRAMES, MAX_SOUNDS, MAX_VOICES, PlayMode, SoundBuffer,
    SoundId, SoundSettings,
};
use crate::SAMPLE_RATE;

/// Time constant of the volume smoothing, in seconds.
const VOLUME_SMOOTHING_SECONDS: f32 = 0.005;
/// A smoothed volume this close to its target snaps to it, so it reaches true silence and
/// unity without leaving denormals behind.
const VOLUME_SNAP: f32 = 1.0e-5;
const FADE_STEP: f32 = 1.0 / FADE_FRAMES as f32;

struct Sound {
    id: SoundId,
    buffer: SoundBuffer,
    settings: SoundSettings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Playing,
    /// Fading out, then released.
    Stopping,
    /// Fading out, then restarted from the trim start.
    Restarting,
}

#[derive(Clone, Copy)]
struct Window {
    start: usize,
    end: usize,
    looping: bool,
}

struct Voice {
    phase: Phase,
    sound: SoundId,
    buffer: Option<SoundBuffer>,
    position: usize,
    start: usize,
    end: usize,
    looping: bool,
    /// Window and looping a pending restart will adopt (a trim or mode change takes effect then).
    restart: Window,
    /// Smoothed volume.
    volume: f32,
    /// Start, stop and retrigger ramp, `0..=1`.
    fade: f32,
}

impl Voice {
    fn idle() -> Self {
        Self {
            phase: Phase::Idle,
            sound: 0,
            buffer: None,
            position: 0,
            start: 0,
            end: 0,
            looping: false,
            restart: Window {
                start: 0,
                end: 0,
                looping: false,
            },
            volume: 0.0,
            fade: 0.0,
        }
    }
}

/// Plays the loaded sounds. Lives on the audio thread; see the [module docs](super).
pub struct Player {
    commands: Consumer<Command>,
    garbage: Producer<SoundBuffer>,
    sounds: [Option<Sound>; MAX_SOUNDS],
    voices: [Voice; MAX_VOICES],
    shared: Arc<PlaybackShared>,
    volume_coefficient: f32,
}

impl Player {
    pub(super) fn new(
        commands: Consumer<Command>,
        garbage: Producer<SoundBuffer>,
        shared: Arc<PlaybackShared>,
    ) -> Self {
        let smoothing_frames = VOLUME_SMOOTHING_SECONDS * SAMPLE_RATE as f32;
        Self {
            commands,
            garbage,
            sounds: std::array::from_fn(|_| None),
            voices: std::array::from_fn(|_| Voice::idle()),
            shared,
            volume_coefficient: 1.0 - (-1.0 / smoothing_frames).exp(),
        }
    }

    /// Overwrites `out` with the next frames of the mix of every playing sound (silence when
    /// nothing plays). Returns true when at least one sound was playing during this block;
    /// false guarantees `out` is all zeros.
    pub fn render(&mut self, out: &mut [[f32; 2]]) -> bool {
        out.fill([0.0; 2]);
        self.apply_commands();
        let mut active = false;
        for index in 0..MAX_VOICES {
            let Some(voice) = self.voices.get_mut(index) else {
                continue;
            };
            if voice.phase == Phase::Idle {
                continue;
            }
            active = true;
            let volume_target = volume_of(&self.sounds, voice.sound);
            let finished = render_voice(voice, volume_target, self.volume_coefficient, out);
            if finished {
                release(voice, &mut self.garbage);
                self.shared.clear(index);
            } else {
                let length = voice.end.saturating_sub(voice.start);
                let mut played = voice.position.saturating_sub(voice.start).min(length);
                if voice.looping && played == length {
                    // The wrap happens when the next frame is read.
                    played = 0;
                }
                self.shared.publish(index, voice.sound, played, length);
            }
        }
        active
    }

    fn apply_commands(&mut self) {
        for _ in 0..COMMAND_QUEUE_CAPACITY {
            let Ok(command) = self.commands.pop() else {
                return;
            };
            self.apply(command);
        }
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Load {
                id,
                buffer,
                settings,
            } => self.load(id, buffer, settings),
            Command::Unload(id) => self.unload(id),
            Command::Play(id) => self.press(id),
            Command::Stop(id) => self.stop(id),
            Command::Toggle(id) => {
                if self.is_sounding(id) {
                    self.stop(id);
                } else {
                    self.start(id);
                }
            }
            Command::StopAll => self.voices.iter_mut().for_each(begin_stop),
            Command::SetVolume(id, volume) => self.edit(id, |s| s.volume = volume),
            Command::SetTrim { id, start, end } => self.edit(id, |s| {
                s.trim_start_frames = start;
                s.trim_end_frames = end;
            }),
            Command::SetMode(id, mode) => self.edit(id, |s| s.mode = mode),
        }
    }

    fn load(&mut self, id: SoundId, buffer: SoundBuffer, settings: SoundSettings) {
        self.stop(id);
        let new = Sound {
            id,
            buffer,
            settings,
        };
        let slot = self
            .sounds
            .iter()
            .position(|sound| sound.as_ref().is_some_and(|sound| sound.id == id))
            .or_else(|| self.sounds.iter().position(Option::is_none));
        let Some(slot) = slot.and_then(|slot| self.sounds.get_mut(slot)) else {
            // Unreachable: the controller refuses loads beyond MAX_SOUNDS.
            retire(&mut self.garbage, new.buffer);
            return;
        };
        if let Some(old) = slot.replace(new) {
            retire(&mut self.garbage, old.buffer);
        }
    }

    fn unload(&mut self, id: SoundId) {
        self.stop(id);
        let slot = self
            .sounds
            .iter_mut()
            .find(|sound| sound.as_ref().is_some_and(|sound| sound.id == id));
        if let Some(old) = slot.and_then(Option::take) {
            retire(&mut self.garbage, old.buffer);
        }
    }

    fn edit(&mut self, id: SoundId, change: impl FnOnce(&mut SoundSettings)) {
        if let Some(sound) = self.sound_mut(id) {
            change(&mut sound.settings);
        }
    }

    fn sound_mut(&mut self, id: SoundId) -> Option<&mut Sound> {
        self.sounds
            .iter_mut()
            .flatten()
            .find(|sound| sound.id == id)
    }

    /// True while the sound has a voice that is not on its way out.
    fn is_sounding(&self, id: SoundId) -> bool {
        self.voices.iter().any(|voice| {
            voice.sound == id && matches!(voice.phase, Phase::Playing | Phase::Restarting)
        })
    }

    fn press(&mut self, id: SoundId) {
        let toggles = self
            .sounds
            .iter()
            .flatten()
            .any(|sound| sound.id == id && sound.settings.mode == PlayMode::Toggle);
        if toggles && self.is_sounding(id) {
            self.stop(id);
        } else {
            self.start(id);
        }
    }

    fn stop(&mut self, id: SoundId) {
        for voice in &mut self.voices {
            if voice.sound == id {
                begin_stop(voice);
            }
        }
    }

    /// Starts the sound, or restarts it when it already has a voice.
    fn start(&mut self, id: SoundId) {
        let Some(sound) = self.sounds.iter().flatten().find(|sound| sound.id == id) else {
            return;
        };
        let Some(window) = window_of(sound) else {
            return;
        };
        if let Some(voice) = self
            .voices
            .iter_mut()
            .find(|voice| voice.phase != Phase::Idle && voice.sound == id)
        {
            voice.restart = window;
            voice.phase = Phase::Restarting;
            return;
        }
        let Some(voice) = self
            .voices
            .iter_mut()
            .find(|voice| voice.phase == Phase::Idle)
        else {
            self.shared.note_rejected_play();
            return;
        };
        *voice = Voice {
            phase: Phase::Playing,
            sound: id,
            buffer: Some(Arc::clone(&sound.buffer)),
            position: window.start,
            start: window.start,
            end: window.end,
            looping: window.looping,
            restart: window,
            volume: sound.settings.volume,
            fade: 0.0,
        };
    }
}

/// The frames of the sound that play: `None` when the trim leaves no audio.
fn window_of(sound: &Sound) -> Option<Window> {
    let frames = sound.buffer.len();
    let end = sound.settings.trim_end_frames.unwrap_or(frames).min(frames);
    let start = sound.settings.trim_start_frames;
    (start < end).then_some(Window {
        start,
        end,
        looping: sound.settings.mode == PlayMode::Loop,
    })
}

fn volume_of(sounds: &[Option<Sound>; MAX_SOUNDS], id: SoundId) -> f32 {
    sounds
        .iter()
        .flatten()
        .find(|sound| sound.id == id)
        .map_or(0.0, |sound| sound.settings.volume)
}

fn begin_stop(voice: &mut Voice) {
    if voice.phase != Phase::Idle {
        voice.phase = Phase::Stopping;
    }
}

/// Hands the voice's buffer back for deallocation and frees the voice.
fn release(voice: &mut Voice, garbage: &mut Producer<SoundBuffer>) {
    if let Some(buffer) = voice.buffer.take() {
        retire(garbage, buffer);
    }
    voice.phase = Phase::Idle;
}

/// Sends a buffer to the controller for deallocation.
fn retire(garbage: &mut Producer<SoundBuffer>, buffer: SoundBuffer) {
    if let Err(rtrb::PushError::Full(buffer)) = garbage.push(buffer) {
        // Unreachable by the queue sizing; leaking beats freeing on the audio thread.
        std::mem::forget(buffer);
    }
}

/// Adds one voice to `out`; true when the voice is finished and must be released.
fn render_voice(
    voice: &mut Voice,
    volume_target: f32,
    volume_coefficient: f32,
    out: &mut [[f32; 2]],
) -> bool {
    let Some(buffer) = voice.buffer.as_deref() else {
        return true;
    };
    for slot in out.iter_mut() {
        if voice.position >= voice.end {
            if voice.looping && voice.phase != Phase::Stopping && voice.end > voice.start {
                voice.position = voice.start;
            } else {
                return true;
            }
        }
        match voice.phase {
            Phase::Playing => voice.fade = (voice.fade + FADE_STEP).min(1.0),
            Phase::Stopping => {
                voice.fade -= FADE_STEP;
                if voice.fade <= 0.0 {
                    return true;
                }
            }
            Phase::Restarting => {
                voice.fade -= FADE_STEP;
                if voice.fade <= 0.0 {
                    voice.fade = 0.0;
                    voice.start = voice.restart.start;
                    voice.end = voice.restart.end;
                    voice.looping = voice.restart.looping;
                    voice.position = voice.start;
                    voice.phase = Phase::Playing;
                    continue;
                }
            }
            Phase::Idle => return true,
        }
        voice.volume += (volume_target - voice.volume) * volume_coefficient;
        if (volume_target - voice.volume).abs() < VOLUME_SNAP {
            voice.volume = volume_target;
        }
        let tail = if voice.looping {
            1.0
        } else {
            ((voice.end - voice.position) as f32 * FADE_STEP).min(1.0)
        };
        let gain = voice.volume * voice.fade * tail;
        let Some(frame) = buffer.get(voice.position) else {
            return true;
        };
        slot[0] += finite(frame[0] * gain);
        slot[1] += finite(frame[1] * gain);
        voice.position += 1;
    }
    false
}

fn finite(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}
