//! Tests of long sounds: classified by length, loaded on demand and released when idle. The idle
//! clock is moved by hand (`advance_clock`), so nothing waits for real minutes.

use std::sync::atomic::AtomicUsize;

use fs_soundboard::{BYTES_PER_FRAME, Player, player};

use super::tests::{BLOCK, SETTLE_FRAMES, library, open, record};
use super::*;
use crate::soundboard::model::OVERVIEW_POINTS;
use crate::soundboard::persistence::{decode, encode};
use crate::soundboard::test_support::{wait_until, write_wav, write_wav_at};
use crate::storage::atomic_file::test_support::TempDir;

/// 61 seconds at the engine rate: just over the short threshold.
const LONG_FRAMES: u32 = 48_000 * 61;
const SHORT_FRAMES: u32 = 48_000 * 10;
const LONG_BYTES: usize = LONG_FRAMES as usize * BYTES_PER_FRAME;
const SHORT_BYTES: usize = SHORT_FRAMES as usize * BYTES_PER_FRAME;
const ONE_SECOND: Duration = Duration::from_secs(1);

struct LongRig {
    board: Soundboard,
    controller: Controller,
    player: Player,
    dir: TempDir,
}

impl LongRig {
    /// A board with the given sounds (name, frames), all settled, in an attached player.
    fn with(files: &[(&str, u32)]) -> Self {
        let dir = TempDir::new();
        let (mut controller, player) = player();
        let records = files
            .iter()
            .enumerate()
            .map(|(index, (name, frames))| {
                let path = write_wav(dir.path(), &format!("{name}.wav"), *frames);
                record(index as u32 + 1, name, path)
            })
            .collect();
        let mut board = open(&dir, records);
        let settled = wait_until(|| {
            board.drain(&mut controller);
            board
                .list()
                .iter()
                .all(|sound| sound.state != SoundState::Loading)
        });
        assert!(settled, "the sounds finish their first pass");
        Self {
            board,
            controller,
            player,
            dir,
        }
    }

    fn id(&self, index: usize) -> String {
        self.board.list()[index].id.clone()
    }

    fn info(&self, index: usize) -> SoundInfo {
        self.board.list().swap_remove(index)
    }

    fn state(&self, index: usize) -> SoundState {
        self.info(index).state
    }

    fn runtime(&self, index: usize) -> u32 {
        parse_id(&self.id(index)).unwrap()
    }

    fn render(&mut self, frames: usize) {
        let mut out = [[0.0f32; 2]; BLOCK];
        for _ in 0..frames.div_ceil(BLOCK) {
            self.player.render(&mut out);
        }
    }

    fn is_playing(&self, index: usize) -> bool {
        self.controller.playback().is_playing(self.runtime(index))
    }

    fn trigger(&mut self, index: usize) -> Result<(), ServiceError> {
        let id = self.id(index);
        self.board.trigger(&mut self.controller, true, &id)
    }

    fn stop(&mut self, index: usize) {
        let id = self.id(index);
        self.board.stop(&mut self.controller, true, &id).unwrap();
        self.render(SETTLE_FRAMES);
    }

    fn drain(&mut self) -> Vec<SoundInfo> {
        self.board.drain(&mut self.controller)
    }

    /// Presses the sound and drains until it is loaded and playing.
    fn play_and_wait(&mut self, index: usize) {
        self.trigger(index).unwrap();
        let loaded = wait_until(|| {
            self.board.drain(&mut self.controller);
            self.board.list()[index].state == SoundState::Ready
        });
        assert!(loaded, "the sound finishes loading");
        self.render(SETTLE_FRAMES);
    }
}

#[test]
fn a_long_file_is_classified_and_its_audio_is_not_kept_after_the_first_pass() {
    let rig = LongRig::with(&[("short", SHORT_FRAMES), ("long", LONG_FRAMES)]);
    let short = rig.info(0);
    assert_eq!((short.state, short.long), (SoundState::Ready, false));
    assert!(rig.controller.is_loaded(rig.runtime(0)));

    let long = rig.info(1);
    assert_eq!((long.state, long.long), (SoundState::OnDemand, true));
    assert_eq!(long.duration_ms, Some(61_000));
    assert_eq!(long.overview.len(), OVERVIEW_POINTS);
    assert!(!rig.controller.is_loaded(rig.runtime(1)));
    assert_eq!(rig.controller.loaded_bytes(), SHORT_BYTES);
    assert!(rig.board.slots[1].record.analysis.is_some());
    assert!(rig.board.slots[0].record.analysis.is_none());
}

#[test]
fn pressing_an_unloaded_long_sound_prepares_it_and_plays_it_when_ready() {
    let mut rig = LongRig::with(&[("long", LONG_FRAMES)]);
    rig.trigger(0).unwrap();
    assert_eq!(rig.state(0), SoundState::Preparing);
    assert!(!rig.controller.is_loaded(rig.runtime(0)), "it never blocks");
    let events = rig.drain();
    assert!(
        events
            .iter()
            .any(|sound| sound.state == SoundState::Preparing),
        "the press is reported at once"
    );

    assert!(wait_until(|| {
        rig.drain();
        rig.state(0) == SoundState::Ready
    }));
    rig.render(SETTLE_FRAMES);
    assert!(rig.is_playing(0), "it starts by itself");
    assert!(rig.info(0).long);
    assert_eq!(rig.controller.loaded_bytes(), LONG_BYTES);
}

#[test]
fn a_press_while_the_engine_is_stopped_does_not_start_loading() {
    let mut rig = LongRig::with(&[("long", LONG_FRAMES)]);
    let id = rig.id(0);
    let error = rig
        .board
        .trigger(&mut rig.controller, false, &id)
        .unwrap_err();
    assert_eq!(error.code(), "audio.not_running");
    assert_eq!(rig.state(0), SoundState::OnDemand);
}

/// Presses (or stops) a long sound while it prepares and checks that nothing plays or stays loaded.
fn assert_cancelled_by(cancel: impl FnOnce(&mut LongRig)) {
    let mut rig = LongRig::with(&[("long", LONG_FRAMES)]);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    rig.board.set_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    rig.trigger(0).unwrap();
    assert_eq!(rig.state(0), SoundState::Preparing);
    cancel(&mut rig);
    assert_eq!(rig.state(0), SoundState::OnDemand);
    let events = rig.drain();
    assert!(
        events
            .iter()
            .any(|sound| sound.state == SoundState::OnDemand),
        "the cancel is reported"
    );
    assert!(
        wait_until(|| calls.load(Ordering::SeqCst) > 0),
        "the worker still answers the cancelled job"
    );
    rig.drain();
    rig.render(SETTLE_FRAMES);
    assert_eq!(rig.state(0), SoundState::OnDemand);
    assert!(!rig.controller.is_loaded(rig.runtime(0)));
    assert!(!rig.is_playing(0));
}

#[test]
fn a_second_press_cancels_the_pending_start() {
    assert_cancelled_by(|rig| rig.trigger(0).unwrap());
}

#[test]
fn stop_and_stop_all_cancel_the_pending_start() {
    assert_cancelled_by(|rig| {
        let id = rig.id(0);
        rig.board.stop(&mut rig.controller, true, &id).unwrap();
    });
    assert_cancelled_by(|rig| rig.board.stop_all(&mut rig.controller, true).unwrap());
}

#[test]
fn a_long_sound_is_released_after_the_idle_period_and_loads_again_on_demand() {
    let mut rig = LongRig::with(&[("long", LONG_FRAMES)]);
    rig.play_and_wait(0);
    rig.stop(0);
    assert!(!rig.is_playing(0));

    rig.board
        .advance_clock(LONG_SOUND_IDLE_RELEASE - ONE_SECOND);
    rig.drain();
    assert_eq!(rig.state(0), SoundState::Ready, "not idle long enough");

    rig.board.advance_clock(ONE_SECOND * 2);
    let events = rig.drain();
    assert_eq!(rig.state(0), SoundState::OnDemand);
    assert!(
        events
            .iter()
            .any(|sound| sound.state == SoundState::OnDemand),
        "the release is reported"
    );
    assert!(!rig.controller.is_loaded(rig.runtime(0)));
    assert_eq!(rig.controller.loaded_bytes(), 0);
    rig.render(SETTLE_FRAMES);
    rig.drain();

    rig.play_and_wait(0);
    assert!(rig.is_playing(0), "it plays again after being released");
}

#[test]
fn using_a_long_sound_again_restarts_the_idle_period() {
    let mut rig = LongRig::with(&[("long", LONG_FRAMES)]);
    rig.play_and_wait(0);
    rig.stop(0);
    rig.board
        .advance_clock(LONG_SOUND_IDLE_RELEASE - ONE_SECOND);
    rig.trigger(0).unwrap();
    rig.render(SETTLE_FRAMES);
    rig.stop(0);
    rig.board.advance_clock(LONG_SOUND_IDLE_RELEASE / 2);
    rig.drain();
    assert_eq!(rig.state(0), SoundState::Ready, "the timer started over");
    rig.board.advance_clock(LONG_SOUND_IDLE_RELEASE);
    rig.drain();
    assert_eq!(rig.state(0), SoundState::OnDemand);
}

#[test]
fn a_playing_long_sound_is_never_released() {
    let mut rig = LongRig::with(&[("long", LONG_FRAMES)]);
    let id = rig.id(0);
    rig.board
        .set_mode(&mut rig.controller, &id, SoundMode::Loop)
        .unwrap();
    rig.play_and_wait(0);
    for _ in 0..3 {
        rig.board.advance_clock(LONG_SOUND_IDLE_RELEASE * 2);
        rig.drain();
        assert_eq!(rig.state(0), SoundState::Ready);
        assert!(rig.is_playing(0));
    }
    rig.stop(0);
    rig.board
        .advance_clock(LONG_SOUND_IDLE_RELEASE - ONE_SECOND);
    rig.drain();
    assert_eq!(
        rig.state(0),
        SoundState::Ready,
        "the period counts from the end of playback"
    );
    rig.board.advance_clock(ONE_SECOND * 2);
    rig.drain();
    assert_eq!(rig.state(0), SoundState::OnDemand);
}

#[test]
fn a_preparing_sound_is_not_released_and_short_sounds_never_are() {
    let mut rig = LongRig::with(&[("short", SHORT_FRAMES), ("long", LONG_FRAMES)]);
    rig.trigger(1).unwrap();
    rig.board.advance_clock(LONG_SOUND_IDLE_RELEASE * 3);
    rig.drain();
    assert!(
        matches!(rig.state(1), SoundState::Preparing | SoundState::Ready),
        "never released on the way to playing"
    );
    assert_eq!(rig.state(0), SoundState::Ready);
    assert!(rig.controller.is_loaded(rig.runtime(0)));
}

#[test]
fn the_least_recently_used_idle_long_sound_is_evicted_under_budget_pressure() {
    let mut rig = LongRig::with(&[
        ("short", SHORT_FRAMES),
        ("a", LONG_FRAMES),
        ("b", LONG_FRAMES),
        ("c", LONG_FRAMES),
    ]);
    rig.board
        .set_budget_bytes(SHORT_BYTES + 2 * LONG_BYTES + LONG_BYTES / 4);
    rig.play_and_wait(1);
    rig.stop(1);
    rig.board.advance_clock(ONE_SECOND);
    rig.play_and_wait(2);
    rig.stop(2);
    rig.board.advance_clock(ONE_SECOND);
    rig.play_and_wait(1);
    rig.stop(1);
    rig.board.advance_clock(ONE_SECOND);

    rig.play_and_wait(3);
    assert_eq!(rig.state(2), SoundState::OnDemand, "b was the oldest");
    assert!(!rig.controller.is_loaded(rig.runtime(2)));
    assert_eq!(rig.state(1), SoundState::Ready);
    assert_eq!(rig.state(3), SoundState::Ready);
    assert_eq!(rig.state(0), SoundState::Ready, "short sounds stay");
    assert!(rig.is_playing(3));
}

#[test]
fn a_press_fails_with_the_budget_error_when_nothing_can_be_evicted() {
    let mut rig = LongRig::with(&[
        ("short", SHORT_FRAMES),
        ("a", LONG_FRAMES),
        ("b", LONG_FRAMES),
    ]);
    rig.board.set_budget_bytes(SHORT_BYTES + LONG_BYTES + 1_000);
    let id = rig.id(1);
    rig.board
        .set_mode(&mut rig.controller, &id, SoundMode::Loop)
        .unwrap();
    rig.play_and_wait(1);
    let error = rig.trigger(2).unwrap_err();
    assert_eq!(error.code(), "audio.sound_memory_budget");
    assert_eq!(rig.state(2), SoundState::OnDemand);
    assert_eq!((rig.state(1), rig.is_playing(1)), (SoundState::Ready, true));
    assert_eq!(
        rig.state(0),
        SoundState::Ready,
        "short sounds are not evicted"
    );

    rig.board.set_budget_bytes(SHORT_BYTES + 1_000);
    rig.stop(1);
    let error = rig.trigger(2).unwrap_err();
    assert_eq!(
        error.code(),
        "audio.sound_memory_budget",
        "an idle long sound is evicted first, but still not enough"
    );
    assert_eq!(rig.state(1), SoundState::OnDemand);
}

#[test]
fn settings_of_an_unloaded_long_sound_are_edited_and_applied_when_it_loads() {
    let mut rig = LongRig::with(&[("long", LONG_FRAMES)]);
    let id = rig.id(0);
    let controller = &mut rig.controller;
    let info = rig.board.set_volume(controller, &id, 0.5).unwrap();
    assert_eq!(info.volume, 0.5);
    let info = rig
        .board
        .set_trim(controller, &id, 1_000, Some(30_000))
        .unwrap();
    assert_eq!(
        (info.trim_start_ms, info.trim_end_ms),
        (1_000, Some(30_000))
    );
    let info = rig
        .board
        .set_mode(controller, &id, SoundMode::Toggle)
        .unwrap();
    assert_eq!(info.mode, SoundMode::Toggle);
    let error = rig
        .board
        .set_trim(controller, &id, 70_000, None)
        .unwrap_err();
    assert_eq!(error.code(), "audio.invalid_sound_settings");
    assert_eq!(rig.controller.loaded_count(), 0, "nothing was loaded");
    assert_eq!(rig.state(0), SoundState::OnDemand);

    rig.play_and_wait(0);
    let settings = rig.controller.settings(rig.runtime(0)).unwrap();
    assert_eq!(settings.volume, 0.5);
    assert_eq!(settings.trim_start_frames, 48_000);
    assert_eq!(settings.trim_end_frames, Some(48_000 * 30));
    assert_eq!(settings.mode, PlayMode::Toggle);
}

#[test]
fn the_stored_analysis_avoids_decoding_at_startup_and_a_changed_file_invalidates_it() {
    let rig = LongRig::with(&[("long", LONG_FRAMES), ("short", SHORT_FRAMES)]);
    let stored = library(
        rig.board
            .slots
            .iter()
            .map(|slot| slot.record.clone())
            .collect(),
    );
    let saved = decode(&encode(&stored)).unwrap();
    assert!(saved.sounds[0].analysis.is_some());
    assert!(saved.sounds[1].analysis.is_none());

    let mut controller = fs_soundboard::controller();
    let reopened = open(&rig.dir, saved.sounds.clone());
    let sounds = reopened.list();
    assert_eq!(
        sounds[0].state,
        SoundState::OnDemand,
        "known without decoding"
    );
    assert!(sounds[0].long);
    assert_eq!(sounds[0].duration_ms, Some(61_000));
    assert_eq!(sounds[0].overview, rig.info(0).overview);
    assert_eq!(
        sounds[1].state,
        SoundState::Loading,
        "short sounds are decoded"
    );
    drop(reopened);

    // Same size, newer modification time.
    let path = saved.sounds[0].path.clone();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(std::time::SystemTime::now() + Duration::from_secs(3_600))
        .unwrap();
    drop(file);
    let touched = open(&rig.dir, saved.sounds.clone());
    assert_eq!(touched.list()[0].state, SoundState::Loading);
    drop(touched);

    // A different length: the new one is found by decoding.
    write_wav(rig.dir.path(), "long.wav", 48_000 * 62);
    let mut replaced = open(&rig.dir, saved.sounds);
    assert_eq!(replaced.list()[0].state, SoundState::Loading);
    assert!(wait_until(|| {
        replaced.drain(&mut controller);
        replaced.list()[0].state == SoundState::OnDemand
    }));
    assert_eq!(replaced.list()[0].duration_ms, Some(62_000));
    assert!(replaced.is_dirty(), "the new analysis is saved");
}

#[test]
fn a_library_written_before_long_sounds_still_loads() {
    let dir = TempDir::new();
    let path = write_wav(dir.path(), "old.wav", SHORT_FRAMES);
    let text = format!(
        r#"{{"schema_version":1,"next_id":2,"sounds":[{{"id":"snd-1","name":"old","path":{path:?},"volume":1.0}}]}}"#
    );
    let library = decode(text.as_bytes()).unwrap();
    let mut controller = fs_soundboard::controller();
    let mut board = open(&dir, library.sounds);
    assert!(wait_until(|| {
        board.drain(&mut controller);
        board.list()[0].state == SoundState::Ready
    }));
    assert!(!board.list()[0].long);
}

#[test]
fn a_sound_over_fifteen_minutes_is_refused_with_the_too_long_error() {
    let dir = TempDir::new();
    let rate = 8_000;
    let seconds = fs_soundboard::MAX_SOUND_SECONDS + 1;
    let path = write_wav_at(dir.path(), "huge.wav", rate, rate * seconds);
    let mut controller = fs_soundboard::controller();
    let mut board = open(&dir, vec![record(1, "huge", path)]);
    assert!(wait_until(|| {
        board.drain(&mut controller);
        board.list()[0].state != SoundState::Loading
    }));
    let sound = &board.list()[0];
    assert_eq!(sound.state, SoundState::Unavailable);
    assert_eq!(sound.error, Some("audio.sound_too_long"));
}
