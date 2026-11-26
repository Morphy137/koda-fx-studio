//! The soundboard side of [`AudioService`]: the library, playback and the mix settings.
//!
//! Sounds load whether or not the engine runs, but they play only while it runs: `soundboard_trigger`
//! and `soundboard_toggle` return `audio.not_running` when it is stopped (nothing is queued), and
//! `soundboard_stop` / `soundboard_stop_all` are then no-ops that succeed.

use std::sync::Arc;
use std::time::Instant;

use super::AudioService;
use crate::error::ServiceError;
use crate::shortcuts::{ShortcutBindings, canonical_binding_key};
use crate::soundboard::{
    AddOutcome, CheckedSoundFile, PlaybackMonitor, SoundInfo, SoundMode, SoundShortcut,
    SoundboardMix,
};
use crate::storage::PendingSave;

impl AudioService {
    /// Every sound, in library order.
    pub fn soundboard_list(&self) -> Vec<SoundInfo> {
        self.soundboard.list()
    }

    /// [`CheckedSoundFile::check`] and [`soundboard_add_checked`](Self::soundboard_add_checked)
    /// in one step.
    #[cfg(test)]
    pub(crate) fn soundboard_add(&mut self, paths: Vec<std::path::PathBuf>) -> AddOutcome {
        self.soundboard_add_checked(paths.into_iter().map(CheckedSoundFile::check).collect())
    }

    /// Adds the checked sound files and returns at once: the new entries are `loading` and are
    /// decoded on a worker thread (see [`soundboard_drain`](Self::soundboard_drain)). Files that
    /// are missing, too large, of an unsupported type or beyond the library limit are rejected
    /// with a code; the others are still added. Check them with [`CheckedSoundFile::check`]
    /// before taking the service lock.
    pub fn soundboard_add_checked(&mut self, files: Vec<CheckedSoundFile>) -> AddOutcome {
        self.soundboard.add_checked(files)
    }

    /// Removes a sound from the library and from the player (it fades out if it plays).
    pub fn soundboard_remove(&mut self, id: &str) -> Result<(), ServiceError> {
        self.soundboard
            .remove(&mut self.soundboard_audio.controller, id)
    }

    pub fn soundboard_rename(&mut self, id: &str, name: &str) -> Result<SoundInfo, ServiceError> {
        self.soundboard.rename(id, name)
    }

    /// Puts the sounds in the order of `ids`, which must name every sound exactly once.
    pub fn soundboard_reorder(&mut self, ids: &[String]) -> Result<Vec<SoundInfo>, ServiceError> {
        self.soundboard.reorder(ids)?;
        Ok(self.soundboard.list())
    }

    /// Sets a sound's volume as a linear gain, clamped to `0..=4`.
    pub fn soundboard_set_volume(
        &mut self,
        id: &str,
        volume: f32,
    ) -> Result<SoundInfo, ServiceError> {
        self.soundboard
            .set_volume(&mut self.soundboard_audio.controller, id, volume)
    }

    /// Sets a sound's trim window in milliseconds; `end_ms: None` plays to the end.
    pub fn soundboard_set_trim(
        &mut self,
        id: &str,
        start_ms: u32,
        end_ms: Option<u32>,
    ) -> Result<SoundInfo, ServiceError> {
        self.soundboard
            .set_trim(&mut self.soundboard_audio.controller, id, start_ms, end_ms)
    }

    pub fn soundboard_set_mode(
        &mut self,
        id: &str,
        mode: SoundMode,
    ) -> Result<SoundInfo, ServiceError> {
        self.soundboard
            .set_mode(&mut self.soundboard_audio.controller, id, mode)
    }

    pub fn soundboard_set_colour(
        &mut self,
        id: &str,
        colour: &str,
    ) -> Result<SoundInfo, ServiceError> {
        self.soundboard.set_colour(id, colour)
    }

    /// Binds a global shortcut to the sound, or unbinds it with `None`. A binding held by an
    /// effects action or by another sound is refused with `audio.shortcut_conflict`. Registering
    /// it with the operating system is up to the desktop shell.
    pub fn soundboard_set_shortcut(
        &mut self,
        id: &str,
        shortcut: Option<String>,
    ) -> Result<SoundInfo, ServiceError> {
        self.soundboard.set_shortcut(id, shortcut, &self.shortcuts)
    }

    /// The sounds that have a shortcut.
    pub fn soundboard_shortcuts(&self) -> Vec<SoundShortcut> {
        self.soundboard.shortcuts()
    }

    /// Decodes a sound's file again, for a file that was missing and has been restored.
    pub fn soundboard_reload(&mut self, id: &str) -> Result<SoundInfo, ServiceError> {
        self.soundboard.reload(id)
    }

    /// What a pad or a global shortcut does: starts the sound, or retriggers it (one-shot, loop),
    /// or stops it (toggle mode). `audio.not_running` while the engine is stopped,
    /// `audio.sound_not_ready` while the sound is being analysed or unavailable.
    ///
    /// A long sound that is not in memory (`on_demand`) becomes `preparing` and plays as soon as
    /// it is decoded; pressing it again, or stopping it, while it prepares cancels the start.
    /// `audio.sound_memory_budget` when it cannot fit even after evicting idle long sounds.
    pub fn soundboard_trigger(&mut self, id: &str) -> Result<(), ServiceError> {
        let running = self.is_running();
        self.soundboard
            .trigger(&mut self.soundboard_audio.controller, running, id)
    }

    /// Stops the sound if it plays and starts it otherwise, whatever its mode. Same errors as
    /// [`soundboard_trigger`](Self::soundboard_trigger).
    pub fn soundboard_toggle(&mut self, id: &str) -> Result<(), ServiceError> {
        let running = self.is_running();
        self.soundboard
            .toggle(&mut self.soundboard_audio.controller, running, id)
    }

    /// Stops one sound with a short fade.
    pub fn soundboard_stop(&mut self, id: &str) -> Result<(), ServiceError> {
        let running = self.is_running();
        self.soundboard
            .stop(&mut self.soundboard_audio.controller, running, id)
    }

    /// Stops every sound with a short fade.
    pub fn soundboard_stop_all(&mut self) -> Result<(), ServiceError> {
        let running = self.is_running();
        self.soundboard
            .stop_all(&mut self.soundboard_audio.controller, running)
    }

    /// Hands the decodes that finished since the last call to the player, starts the long sounds
    /// that were waiting for one, releases long sounds idle for `LONG_SOUND_IDLE_RELEASE`, and
    /// returns the entries whose state changed (a press, a cancel, a load or a release included).
    /// Call it when the notifier fires and regularly (about every 100 ms): it also runs the idle
    /// clock.
    pub fn soundboard_drain(&mut self) -> Vec<SoundInfo> {
        self.soundboard.drain(&mut self.soundboard_audio.controller)
    }

    /// Sets the function the decoder thread calls whenever a decode finished. It runs on that
    /// thread, outside any lock, and must not block: use it to wake the code that calls
    /// [`soundboard_drain`](Self::soundboard_drain).
    pub fn soundboard_set_notifier(&self, notifier: impl Fn() + Send + Sync + 'static) {
        self.soundboard.set_notifier(Arc::new(notifier));
    }

    /// A lock-free handle to read what is playing, usable from any thread.
    pub fn soundboard_monitor(&self) -> PlaybackMonitor {
        PlaybackMonitor::new(self.soundboard_audio.controller.playback())
    }

    /// The soundboard mix in force.
    pub fn soundboard_mix_settings(&self) -> SoundboardMix {
        SoundboardMix::from_config(self.soundboard_audio.mix)
    }

    /// Sets the soundboard mix, clamped to its ranges, live and persisted. Returns what applies.
    pub fn set_soundboard_mix_settings(&mut self, mix: SoundboardMix) -> SoundboardMix {
        SoundboardMix::from_config(self.set_soundboard_mix(mix.to_config()))
    }

    /// The library write that is due now, already serialised. Run [`PendingSave::write`] outside
    /// the service lock and call [`mark_soundboard_dirty`](Self::mark_soundboard_dirty) if it
    /// fails.
    pub fn take_pending_soundboard_save(&mut self) -> Option<PendingSave> {
        let mix = self.soundboard_mix_settings();
        self.soundboard.take_pending_save(mix, Instant::now())
    }

    /// Flags the library as changed (to retry after a failed write).
    pub fn mark_soundboard_dirty(&mut self) {
        self.soundboard.mark_dirty();
    }

    pub(super) fn flush_soundboard(&mut self) -> Result<(), ServiceError> {
        if !self.soundboard.is_dirty() {
            return Ok(());
        }
        let mix = self.soundboard_mix_settings();
        let Some(save) = self.soundboard.take_save_now(mix) else {
            return Ok(());
        };
        let result = save.write();
        if result.is_err() {
            self.soundboard.mark_dirty();
        }
        result
    }

    /// Refuses effects bindings that a sound already holds.
    pub(super) fn ensure_no_sound_uses(
        &self,
        bindings: &ShortcutBindings,
    ) -> Result<(), ServiceError> {
        for binding in bindings.bound() {
            if let Some(owner) = self
                .soundboard
                .shortcut_owner(&canonical_binding_key(binding), None)
            {
                return Err(ServiceError::ShortcutConflict {
                    shortcut: binding.to_owned(),
                    owner: owner.to_owned(),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "soundboard_api_tests.rs"]
mod tests;
