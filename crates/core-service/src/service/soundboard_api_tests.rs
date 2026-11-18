//! Service-level soundboard tests: persistence across sessions, notices and shortcut rules.

use std::time::{Duration, Instant};

use super::*;
use crate::soundboard::SoundState;
use crate::soundboard::test_support::{wait_until, write_wav};
use crate::storage::atomic_file::test_support::TempDir;

fn settled(service: &mut AudioService, count: usize) -> bool {
    wait_until(|| {
        service.soundboard_drain();
        let sounds = service.soundboard_list();
        sounds.len() == count
            && sounds
                .iter()
                .all(|sound| sound.state != SoundState::Loading)
    })
}

#[test]
fn the_library_survives_a_restart_and_loads_in_the_background() {
    let dir = TempDir::new();
    let first = write_wav(dir.path(), "first.wav", 24_000);
    let second = write_wav(dir.path(), "second.wav", 12_000);
    let (mut service, notices) = AudioService::open(dir.path());
    assert!(notices.is_empty());
    let outcome = service.soundboard_add(vec![first.clone(), second]);
    assert_eq!(outcome.added.len(), 2);
    assert!(
        outcome
            .added
            .iter()
            .all(|sound| sound.state == SoundState::Loading)
    );
    assert!(settled(&mut service, 2));
    let id = outcome.added[1].id.clone();
    service.soundboard_rename(&id, "Second").unwrap();
    service.soundboard_set_volume(&id, 0.5).unwrap();
    service.soundboard_set_trim(&id, 50, Some(200)).unwrap();
    service.soundboard_set_mode(&id, SoundMode::Toggle).unwrap();
    service.soundboard_set_colour(&id, "purple").unwrap();
    service
        .soundboard_set_shortcut(&id, Some("Ctrl+Alt+7".to_owned()))
        .unwrap();
    service
        .soundboard_reorder(&[id.clone(), outcome.added[0].id.clone()])
        .unwrap();
    service.flush().unwrap();
    let expected = service.soundboard_list();
    drop(service);

    let (mut reopened, notices) = AudioService::open(dir.path());
    assert!(notices.is_empty());
    let loading = reopened.soundboard_list();
    assert_eq!(
        loading.len(),
        2,
        "the entries are there before decoding ends"
    );
    assert!(settled(&mut reopened, 2));
    let sounds = reopened.soundboard_list();
    for (before, after) in expected.iter().zip(&sounds) {
        assert_eq!(after.state, SoundState::Ready);
        assert_eq!(after.id, before.id);
        assert_eq!(after.name, before.name);
        assert_eq!(after.path, before.path);
        assert_eq!(after.volume, before.volume);
        assert_eq!(after.trim_start_ms, before.trim_start_ms);
        assert_eq!(after.trim_end_ms, before.trim_end_ms);
        assert_eq!(after.mode, before.mode);
        assert_eq!(after.colour, before.colour);
        assert_eq!(after.shortcut, before.shortcut);
        assert_eq!(after.duration_ms, before.duration_ms);
    }
    assert_eq!(sounds[0].name, "Second");
    assert_eq!(sounds[0].trim_end_ms, Some(200));
    assert_eq!(reopened.soundboard_shortcuts().len(), 1);
    let fresh = reopened.soundboard_add(vec![first]);
    assert!(
        expected.iter().all(|sound| sound.id != fresh.added[0].id),
        "ids are never reused"
    );
}

#[test]
fn a_corrupt_library_is_set_aside_with_a_notice_and_the_service_starts_empty() {
    let dir = TempDir::new();
    let path = dir.path().join("soundboard.json");
    std::fs::write(&path, b"{ definitely not json").unwrap();
    let (service, notices) = AudioService::open(dir.path());
    assert!(service.soundboard_list().is_empty());
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].code, "soundboard_recovered");
    let backup = std::path::PathBuf::from(notices[0].backup_path.clone().unwrap());
    assert_eq!(std::fs::read(backup).unwrap(), b"{ definitely not json");
    assert!(!path.exists());
}

#[test]
fn a_missing_audio_file_keeps_its_entry_unavailable() {
    let dir = TempDir::new();
    let path = write_wav(dir.path(), "temp.wav", 4_800);
    let (mut service, _) = AudioService::open(dir.path());
    service.soundboard_add(vec![path.clone()]);
    assert!(settled(&mut service, 1));
    service.flush().unwrap();
    drop(service);
    std::fs::remove_file(&path).unwrap();

    let (mut reopened, _) = AudioService::open(dir.path());
    assert!(settled(&mut reopened, 1));
    let sound = &reopened.soundboard_list()[0];
    assert_eq!(sound.state, SoundState::Unavailable);
    assert_eq!(sound.error, Some("audio.sound_file_missing"));
}

#[test]
fn mix_settings_are_clamped_applied_and_persisted() {
    let dir = TempDir::new();
    let (mut service, _) = AudioService::open(dir.path());
    assert_eq!(service.soundboard_mix_settings(), SoundboardMix::default());
    let applied = service.set_soundboard_mix_settings(SoundboardMix {
        cable_volume: 0.25,
        monitor_volume: 12.0,
        monitor_enabled: true,
        duck_enabled: true,
        duck_depth_db: 99.0,
    });
    assert_eq!(applied.monitor_volume, 4.0);
    assert_eq!(applied.duck_depth_db, 40.0);
    assert_eq!(service.soundboard_mix_settings(), applied);
    assert_eq!(service.soundboard_mix(), applied.to_config());
    service.flush().unwrap();
    drop(service);

    let (reopened, _) = AudioService::open(dir.path());
    assert_eq!(reopened.soundboard_mix_settings(), applied);
    assert_eq!(reopened.soundboard_mix(), applied.to_config());
}

#[test]
fn old_files_without_soundboard_data_still_load() {
    let dir = TempDir::new();
    std::fs::write(
        dir.path().join("settings.json"),
        br#"{"schema_version":1,"audio":{"monitor_gain_db":-3.0},"shortcuts":{"toggle_fx":"Alt+F8"}}"#,
    )
    .unwrap();
    let (service, notices) = AudioService::open(dir.path());
    assert!(notices.is_empty());
    assert_eq!(service.settings().monitor_gain_db, -3.0);
    assert_eq!(service.shortcuts().toggle_fx.as_deref(), Some("Alt+F8"));
    assert!(service.soundboard_list().is_empty());
    assert_eq!(service.soundboard_mix_settings(), SoundboardMix::default());

    std::fs::write(
        dir.path().join("soundboard.json"),
        br#"{"sounds":[{"path":"old.wav","name":"Old"}]}"#,
    )
    .unwrap();
    let (service, notices) = AudioService::open(dir.path());
    assert!(notices.is_empty());
    assert_eq!(service.soundboard_list()[0].name, "Old");
    assert_eq!(service.soundboard_mix_settings(), SoundboardMix::default());
}

#[test]
fn library_changes_are_saved_after_the_quiet_period() {
    let dir = TempDir::new();
    let path = write_wav(dir.path(), "a.wav", 480);
    let (mut service, _) = AudioService::open(dir.path());
    assert!(service.take_pending_soundboard_save().is_none());
    service.soundboard_add(vec![path]);
    assert!(
        service.take_pending_soundboard_save().is_none(),
        "not due yet"
    );
    let mix = service.soundboard_mix_settings();
    let later = Instant::now() + Duration::from_secs(2);
    let save = service.soundboard.take_pending_save(mix, later).unwrap();
    save.write().unwrap();
    assert!(dir.path().join("soundboard.json").exists());
    assert!(service.soundboard.take_pending_save(mix, later).is_none());
}

#[test]
fn shortcuts_cannot_collide_with_effects_actions_or_other_sounds_in_either_direction() {
    let dir = TempDir::new();
    let (mut service, _) = AudioService::open(dir.path());
    let a = write_wav(dir.path(), "a.wav", 480);
    let b = write_wav(dir.path(), "b.wav", 480);
    let added = service.soundboard_add(vec![a, b]).added;
    let (first, second) = (added[0].id.clone(), added[1].id.clone());

    let error = service
        .soundboard_set_shortcut(&first, Some("Ctrl+Shift+F11".to_owned()))
        .unwrap_err();
    assert_eq!(error.code(), "audio.shortcut_conflict");
    service
        .soundboard_set_shortcut(&first, Some("Ctrl+Alt+1".to_owned()))
        .unwrap();
    let error = service
        .soundboard_set_shortcut(&second, Some("Alt+Ctrl+1".to_owned()))
        .unwrap_err();
    assert_eq!(error.code(), "audio.shortcut_conflict");

    let bindings = ShortcutBindings {
        toggle_fx: Some("Ctrl+Alt+1".to_owned()),
        ..Default::default()
    };
    let error = service.set_shortcuts(bindings).unwrap_err();
    assert_eq!(error.code(), "audio.shortcut_conflict");
    assert_eq!(service.shortcuts(), &ShortcutBindings::default());

    service.soundboard_remove(&first).unwrap();
    assert!(service.soundboard_shortcuts().is_empty());
    let bindings = ShortcutBindings {
        toggle_fx: Some("Ctrl+Alt+1".to_owned()),
        ..Default::default()
    };
    assert!(service.set_shortcuts(bindings).is_ok());
}

#[test]
fn playing_needs_the_engine_but_loading_does_not() {
    let mut service = AudioService::new();
    let path = write_wav(
        &std::env::temp_dir(),
        "fifine-studio-stopped-test.wav",
        4_800,
    );
    let id = service.soundboard_add(vec![path.clone()]).added[0]
        .id
        .clone();
    assert!(settled(&mut service, 1));
    assert_eq!(service.soundboard_list()[0].state, SoundState::Ready);
    assert_eq!(
        service.soundboard_trigger(&id).unwrap_err().code(),
        "audio.not_running"
    );
    assert_eq!(
        service.soundboard_toggle(&id).unwrap_err().code(),
        "audio.not_running"
    );
    assert!(service.soundboard_stop(&id).is_ok());
    assert!(service.soundboard_stop_all().is_ok());
    assert!(service.soundboard_monitor().read().is_empty());
    let _ = std::fs::remove_file(path);
}
