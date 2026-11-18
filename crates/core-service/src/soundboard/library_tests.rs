//! Tests of the library against a real controller and player (no audio device involved).

use fs_soundboard::{Player, player};

use super::*;
use crate::soundboard::model::{MAX_SOUND_NAME_CHARS, OVERVIEW_POINTS};
use crate::soundboard::test_support::{wait_until, write_wav};
use crate::storage::atomic_file::test_support::TempDir;

pub(super) const BLOCK: usize = 256;
pub(super) const SETTLE_FRAMES: usize = 4_096;

pub(super) fn record(id: u32, name: &str, path: PathBuf) -> SoundRecord {
    SoundRecord {
        id,
        name: name.to_owned(),
        path,
        volume: 1.0,
        trim_start_ms: 0,
        trim_end_ms: None,
        mode: SoundMode::OneShot,
        colour: "accent".to_owned(),
        shortcut: None,
        analysis: None,
    }
}

pub(super) fn library(sounds: Vec<SoundRecord>) -> Library {
    Library {
        sounds,
        next_id: 0,
        mix: SoundboardMix::default(),
    }
}

pub(super) fn open(dir: &TempDir, sounds: Vec<SoundRecord>) -> Soundboard {
    Soundboard::open(
        dir.path().join("soundboard.json"),
        library(sounds),
        &ShortcutBindings::default(),
    )
}

/// Drains until the first sound has left the loading state.
pub(super) fn settle_first(board: &mut Soundboard, controller: &mut Controller) -> bool {
    wait_until(|| {
        board.drain(controller);
        board.list()[0].state != SoundState::Loading
    })
}

pub(super) struct Rig {
    board: Soundboard,
    controller: Controller,
    player: Player,
    _dir: TempDir,
}

impl Rig {
    /// A board whose sounds are all loaded into an attached player.
    fn with(sounds: &[(&str, u32)]) -> Self {
        let dir = TempDir::new();
        let (mut controller, player) = player();
        let records = sounds
            .iter()
            .enumerate()
            .map(|(index, (name, frames))| {
                let path = write_wav(dir.path(), &format!("{name}.wav"), *frames);
                record(index as u32 + 1, name, path)
            })
            .collect();
        let mut board = open(&dir, records);
        let loaded = wait_until(|| {
            board.drain(&mut controller);
            board
                .list()
                .iter()
                .all(|sound| sound.state == SoundState::Ready)
        });
        assert!(loaded, "the sounds finish loading");
        Self {
            board,
            controller,
            player,
            _dir: dir,
        }
    }

    fn id(&self, index: usize) -> String {
        self.board.list()[index].id.clone()
    }

    fn render(&mut self, frames: usize) {
        let mut out = [[0.0f32; 2]; BLOCK];
        for _ in 0..frames.div_ceil(BLOCK) {
            self.player.render(&mut out);
        }
    }

    fn is_playing(&self, index: usize) -> bool {
        let runtime = parse_id(&self.id(index)).unwrap();
        self.controller.playback().is_playing(runtime)
    }
}

#[test]
fn one_shot_plays_restarts_and_ends_by_itself() {
    let mut rig = Rig::with(&[("shot", 24_000)]);
    let id = rig.id(0);
    rig.board.trigger(&mut rig.controller, true, &id).unwrap();
    rig.render(BLOCK);
    assert!(rig.is_playing(0));
    rig.board.trigger(&mut rig.controller, true, &id).unwrap();
    rig.render(SETTLE_FRAMES);
    assert!(rig.is_playing(0), "a second press restarts it");
    rig.render(48_000);
    assert!(!rig.is_playing(0), "it ends at its end");
}

#[test]
fn toggle_mode_stops_on_the_second_press() {
    let mut rig = Rig::with(&[("held", 48_000)]);
    let id = rig.id(0);
    rig.board
        .set_mode(&mut rig.controller, &id, SoundMode::Toggle)
        .unwrap();
    rig.board.trigger(&mut rig.controller, true, &id).unwrap();
    rig.render(SETTLE_FRAMES);
    assert!(rig.is_playing(0));
    rig.board.trigger(&mut rig.controller, true, &id).unwrap();
    rig.render(SETTLE_FRAMES);
    assert!(!rig.is_playing(0));
}

#[test]
fn loop_mode_keeps_playing_past_the_end_until_stopped() {
    let mut rig = Rig::with(&[("loop", 4_800)]);
    let id = rig.id(0);
    rig.board
        .set_mode(&mut rig.controller, &id, SoundMode::Loop)
        .unwrap();
    rig.board.trigger(&mut rig.controller, true, &id).unwrap();
    rig.render(20 * 4_800);
    assert!(rig.is_playing(0));
    rig.board.stop(&mut rig.controller, true, &id).unwrap();
    rig.render(SETTLE_FRAMES);
    assert!(!rig.is_playing(0));
}

#[test]
fn the_toggle_action_stops_a_playing_one_shot_and_stop_all_stops_everything() {
    let mut rig = Rig::with(&[("a", 48_000), ("b", 48_000)]);
    let (a, b) = (rig.id(0), rig.id(1));
    rig.board.toggle(&mut rig.controller, true, &a).unwrap();
    rig.board.trigger(&mut rig.controller, true, &b).unwrap();
    rig.render(SETTLE_FRAMES);
    assert!(rig.is_playing(0) && rig.is_playing(1));
    rig.board.toggle(&mut rig.controller, true, &a).unwrap();
    rig.render(SETTLE_FRAMES);
    assert!(!rig.is_playing(0) && rig.is_playing(1));
    rig.board.stop_all(&mut rig.controller, true).unwrap();
    rig.render(SETTLE_FRAMES);
    assert!(!rig.is_playing(1));
}

#[test]
fn nothing_plays_and_nothing_is_queued_while_the_engine_is_stopped() {
    let mut rig = Rig::with(&[("quiet", 24_000)]);
    let id = rig.id(0);
    let error = rig
        .board
        .trigger(&mut rig.controller, false, &id)
        .unwrap_err();
    assert_eq!(error.code(), "audio.not_running");
    let error = rig
        .board
        .toggle(&mut rig.controller, false, &id)
        .unwrap_err();
    assert_eq!(error.code(), "audio.not_running");
    rig.board.stop(&mut rig.controller, false, &id).unwrap();
    rig.board.stop_all(&mut rig.controller, false).unwrap();
    rig.render(SETTLE_FRAMES);
    assert!(!rig.is_playing(0));
}

#[test]
fn unknown_and_unavailable_sounds_cannot_be_triggered() {
    let mut rig = Rig::with(&[("ok", 4_800)]);
    let unknown = rig
        .board
        .trigger(&mut rig.controller, true, "snd-99")
        .unwrap_err();
    assert_eq!(unknown.code(), "audio.sound_not_found");
    rig.board.slots[0].fail(LoadFailure::Missing);
    let id = rig.id(0);
    let error = rig
        .board
        .trigger(&mut rig.controller, true, &id)
        .unwrap_err();
    assert_eq!(error.code(), "audio.sound_not_ready");
}

#[test]
fn settings_are_clamped_validated_and_applied_to_the_player() {
    let mut rig = Rig::with(&[("tone", 48_000)]);
    let id = rig.id(0);
    let runtime = parse_id(&id).unwrap();
    let info = rig.board.set_volume(&mut rig.controller, &id, 9.0).unwrap();
    assert_eq!(info.volume, 4.0);
    assert_eq!(rig.controller.settings(runtime).unwrap().volume, 4.0);
    let error = rig
        .board
        .set_volume(&mut rig.controller, &id, f32::NAN)
        .unwrap_err();
    assert_eq!(error.code(), "audio.invalid_sound_settings");
    let info = rig
        .board
        .set_volume(&mut rig.controller, &id, -1.0)
        .unwrap();
    assert_eq!(info.volume, 0.0);

    let info = rig
        .board
        .set_trim(&mut rig.controller, &id, 100, Some(600))
        .unwrap();
    assert_eq!((info.trim_start_ms, info.trim_end_ms), (100, Some(600)));
    let settings = rig.controller.settings(runtime).unwrap();
    assert_eq!(settings.trim_start_frames, 4_800);
    assert_eq!(settings.trim_end_frames, Some(28_800));
    for (start, end) in [
        (500, Some(500)),
        (500, Some(100)),
        (1_000, None),
        (5_000, None),
    ] {
        let error = rig
            .board
            .set_trim(&mut rig.controller, &id, start, end)
            .unwrap_err();
        assert_eq!(
            error.code(),
            "audio.invalid_sound_settings",
            "{start} {end:?}"
        );
    }
    let info = rig
        .board
        .set_trim(&mut rig.controller, &id, 0, Some(9_000))
        .unwrap();
    assert_eq!(info.trim_end_ms, None, "an end past the file means the end");

    rig.board
        .set_mode(&mut rig.controller, &id, SoundMode::Loop)
        .unwrap();
    assert_eq!(
        rig.controller.settings(runtime).unwrap().mode,
        PlayMode::Loop
    );
    let error = rig.board.set_colour(&id, "magenta").unwrap_err();
    assert_eq!(error.code(), "audio.invalid_sound_settings");
    assert_eq!(rig.board.set_colour(&id, "green").unwrap().colour, "green");
}

#[test]
fn rename_reorder_and_remove() {
    let mut rig = Rig::with(&[("a", 4_800), ("b", 4_800), ("c", 4_800)]);
    let ids: Vec<String> = (0..3).map(|index| rig.id(index)).collect();
    assert_eq!(
        rig.board.rename(&ids[0], "  Air horn  ").unwrap().name,
        "Air horn"
    );
    assert!(rig.board.rename(&ids[0], "   ").is_err());
    let long = "x".repeat(200);
    let renamed = rig.board.rename(&ids[0], &long).unwrap();
    assert_eq!(renamed.name.chars().count(), MAX_SOUND_NAME_CHARS);
    let error = rig.board.rename("snd-77", "x").unwrap_err();
    assert_eq!(error.code(), "audio.sound_not_found");

    let order = vec![ids[2].clone(), ids[0].clone(), ids[1].clone()];
    rig.board.reorder(&order).unwrap();
    let listed: Vec<String> = rig.board.list().into_iter().map(|sound| sound.id).collect();
    assert_eq!(listed, order);
    for bad in [
        vec![ids[0].clone()],
        vec![ids[0].clone(), ids[0].clone(), ids[1].clone()],
        vec![ids[0].clone(), ids[1].clone(), "snd-99".to_owned()],
    ] {
        let error = rig.board.reorder(&bad).unwrap_err();
        assert_eq!(error.code(), "audio.invalid_sound_order");
    }
    assert_eq!(rig.board.list().len(), 3);

    let runtime = parse_id(&ids[1]).unwrap();
    assert!(rig.controller.is_loaded(runtime));
    rig.board.remove(&mut rig.controller, &ids[1]).unwrap();
    assert!(!rig.controller.is_loaded(runtime));
    assert_eq!(rig.board.list().len(), 2);
    let error = rig.board.remove(&mut rig.controller, &ids[1]).unwrap_err();
    assert_eq!(error.code(), "audio.sound_not_found");
}

#[test]
fn shortcuts_refuse_collisions_and_are_freed_by_removal() {
    let mut rig = Rig::with(&[("a", 4_800), ("b", 4_800)]);
    let (a, b) = (rig.id(0), rig.id(1));
    let effects = ShortcutBindings::default();
    let info = rig
        .board
        .set_shortcut(&a, Some(" Ctrl+Alt+1 ".to_owned()), &effects)
        .unwrap();
    assert_eq!(info.shortcut.as_deref(), Some("Ctrl+Alt+1"));
    for clash in ["alt+control+1", "Ctrl+Shift+F9", "Ctrl+Shift+F12"] {
        let error = rig
            .board
            .set_shortcut(&b, Some(clash.to_owned()), &effects)
            .unwrap_err();
        assert_eq!(error.code(), "audio.shortcut_conflict", "{clash}");
    }
    let error = rig
        .board
        .set_shortcut(&b, Some("Ctrl+".to_owned()), &effects)
        .unwrap_err();
    assert_eq!(error.code(), "audio.invalid_shortcut");
    let again = rig
        .board
        .set_shortcut(&a, Some("Ctrl+Alt+1".to_owned()), &effects);
    assert!(again.is_ok(), "a sound may keep its own shortcut");
    assert_eq!(rig.board.shortcuts().len(), 1);
    rig.board.remove(&mut rig.controller, &a).unwrap();
    assert!(rig.board.shortcuts().is_empty());
    let moved = rig
        .board
        .set_shortcut(&b, Some("Ctrl+Alt+1".to_owned()), &effects);
    assert!(moved.is_ok());
    let unbound = rig.board.set_shortcut(&b, None, &effects).unwrap();
    assert!(unbound.shortcut.is_none());
}

#[test]
fn invalid_or_clashing_stored_shortcuts_are_dropped_on_open() {
    let dir = TempDir::new();
    let with_shortcut = |id: u32, shortcut: &str| {
        let mut sound = record(id, "s", dir.path().join("missing.wav"));
        sound.shortcut = Some(shortcut.to_owned());
        sound
    };
    let board = open(
        &dir,
        vec![
            with_shortcut(1, "Ctrl+Alt+2"),
            with_shortcut(2, "Alt+Ctrl+2"),
            with_shortcut(3, "Ctrl+Shift+F9"),
            with_shortcut(4, "Ctrl+"),
        ],
    );
    let kept: Vec<_> = board
        .shortcuts()
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(kept, ["snd-1"]);
}

#[test]
fn the_limit_and_unusable_paths_are_rejected_with_codes() {
    let dir = TempDir::new();
    let good = write_wav(dir.path(), "good.wav", 480);
    let text = dir.path().join("notes.txt");
    std::fs::write(&text, b"hello").unwrap();
    let mut board = Soundboard::default();
    let outcome = board.add(vec![
        good.clone(),
        dir.path().join("nope.wav"),
        text,
        dir.path().to_path_buf(),
    ]);
    assert_eq!(outcome.added.len(), 1);
    assert_eq!(outcome.added[0].state, SoundState::Loading);
    assert_eq!(outcome.added[0].name, "good");
    let codes: Vec<_> = outcome.rejected.iter().map(|entry| entry.code).collect();
    assert_eq!(
        codes,
        [
            "audio.sound_file_missing",
            "audio.sound_unsupported_format",
            "audio.sound_file_missing"
        ]
    );

    let many = board.add(vec![good; MAX_LIBRARY_SOUNDS + 3]);
    assert_eq!(board.list().len(), MAX_LIBRARY_SOUNDS);
    assert_eq!(many.rejected.len(), 4);
    assert!(
        many.rejected
            .iter()
            .all(|entry| entry.code == "audio.sound_limit_reached")
    );
}

#[test]
fn a_missing_or_damaged_file_is_kept_as_an_unavailable_entry() {
    let dir = TempDir::new();
    let damaged = dir.path().join("damaged.wav");
    std::fs::write(&damaged, b"RIFF this is not audio at all").unwrap();
    let mut controller = fs_soundboard::controller();
    let mut board = open(
        &dir,
        vec![
            record(1, "gone", dir.path().join("gone.wav")),
            record(2, "damaged", damaged),
        ],
    );
    assert!(wait_until(|| {
        board.drain(&mut controller);
        board
            .list()
            .iter()
            .all(|sound| sound.state != SoundState::Loading)
    }));
    let sounds = board.list();
    assert_eq!(sounds.len(), 2, "entries are kept");
    assert!(
        sounds
            .iter()
            .all(|sound| sound.state == SoundState::Unavailable)
    );
    assert_eq!(sounds[0].error, Some("audio.sound_file_missing"));
    assert!(sounds[1].error.is_some());
    assert!(
        sounds
            .iter()
            .all(|sound| sound.duration_ms.is_none() && sound.overview.is_empty())
    );
    assert_eq!(controller.loaded_count(), 0);
}

#[test]
fn a_ready_sound_reports_duration_and_overview_and_reload_recovers_a_restored_file() {
    let dir = TempDir::new();
    let mut controller = fs_soundboard::controller();
    let mut board = open(&dir, vec![record(1, "late", dir.path().join("late.wav"))]);
    assert!(settle_first(&mut board, &mut controller));
    assert_eq!(board.list()[0].state, SoundState::Unavailable);

    write_wav(dir.path(), "late.wav", 48_000);
    board.reload("snd-1").unwrap();
    assert_eq!(board.list()[0].state, SoundState::Loading);
    assert!(settle_first(&mut board, &mut controller));
    let info = &board.list()[0];
    assert_eq!(info.state, SoundState::Ready);
    assert_eq!(info.duration_ms, Some(1_000));
    assert_eq!(info.overview.len(), OVERVIEW_POINTS);
    assert!(info.overview.iter().all(|peak| (0.0..=1.0).contains(peak)));
    assert!(controller.is_loaded(1));
}

#[test]
fn a_stale_result_is_ignored_after_the_sound_was_removed() {
    let mut rig = Rig::with(&[("gone", 4_800)]);
    let id = rig.id(0);
    rig.board.reload(&id).unwrap();
    rig.board.remove(&mut rig.controller, &id).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(rig.board.drain(&mut rig.controller).is_empty());
    assert!(rig.board.list().is_empty());
    assert_eq!(rig.controller.loaded_count(), 0);
}

#[test]
fn a_trim_that_no_longer_fits_a_replaced_file_falls_back_to_the_whole_file() {
    let mut sound = record(1, "t", PathBuf::from("t.wav"));
    sound.volume = 2.0;
    sound.trim_start_ms = 900;
    sound.trim_end_ms = Some(950);
    sound.mode = SoundMode::Loop;
    let settings = settings_for(&sound, 4_800);
    assert_eq!(settings.trim_start_frames, 0);
    assert_eq!(settings.trim_end_frames, None);
    assert_eq!(settings.volume, 2.0);
    assert_eq!(settings.mode, PlayMode::Loop);
}

#[test]
fn the_notifier_is_called_when_a_decode_finishes() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = TempDir::new();
    let path = write_wav(dir.path(), "n.wav", 4_800);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let mut board = Soundboard::default();
    board.set_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    board.add(vec![path]);
    assert!(wait_until(|| calls.load(Ordering::SeqCst) > 0));
    let mut controller = fs_soundboard::controller();
    let changed = board.drain(&mut controller);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].state, SoundState::Ready);
}
