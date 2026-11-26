//! Commands, events and the background publisher of the soundboard.
//!
//! Playback progress is pushed as an event rather than polled by the UI: it is only emitted while
//! something plays (plus one empty event when the last sound ends), it also reflects sounds
//! started by a global shortcut, and reading it needs no service lock. The decoder thread wakes
//! the publisher code through the service notifier, so a finished sound shows up at once.

use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use fs_core_service::locale::{SOUND_FILTER_KEY, translate};
use fs_core_service::{
    AddOutcome, AudioService, CheckedSoundFile, PlaybackMonitor, PlaybackState, SOUND_EXTENSIONS,
    ServiceError, SoundInfo, SoundMode, SoundboardMix,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::audio::{ServiceState, blocking, lock};
use crate::shortcuts;

/// Event carrying the whole library (`SoundInfo[]`): sounds were added, removed or reordered.
const LIBRARY_EVENT: &str = "soundboard://library";
/// Event carrying one `SoundInfo`: a sound finished loading, or one of its settings changed.
const SOUND_EVENT: &str = "soundboard://sound";
/// Event carrying a `PlaybackState`, emitted while any sound plays and once when the last ends.
const PLAYBACK_EVENT: &str = "soundboard://playback";
/// Playback event period while something plays (about 30 Hz).
const PLAYING_INTERVAL: Duration = Duration::from_millis(33);
/// How often the publisher looks for playback or work to save while idle.
const IDLE_INTERVAL: Duration = Duration::from_millis(100);

/// The result of binding a shortcut: the sound and why the operating system refused the hotkey,
/// if it did (the binding itself is kept).
#[derive(Debug, Clone, Serialize)]
pub struct ShortcutOutcome {
    pub sound: SoundInfo,
    pub warning: Option<String>,
}

/// Wires the soundboard to the frontend: the decoder notifier and the publisher thread.
pub fn init(app: &AppHandle) {
    let monitor = {
        let service = app.state::<Mutex<AudioService>>();
        let guard = lock(&service);
        let notifier_app = app.clone();
        guard.soundboard_set_notifier(move || drain_and_emit(&notifier_app));
        guard.soundboard_monitor()
    };
    let app = app.clone();
    thread::spawn(move || publish_forever(&app, &monitor));
}

fn publish_forever(app: &AppHandle, monitor: &PlaybackMonitor) {
    let service = app.state::<Mutex<AudioService>>();
    let mut was_playing = false;
    loop {
        // Fallback for results the notifier could not hand over (the player's queue was full).
        drain_and_emit(app);
        let save = lock(&service).take_pending_soundboard_save();
        if let Some(save) = save
            && let Err(error) = save.write()
        {
            tracing::warn!("could not save the soundboard library: {error}");
            lock(&service).mark_soundboard_dirty();
        }
        let playing = monitor.read();
        let is_playing = !playing.is_empty();
        if is_playing || was_playing {
            let _ = app.emit(PLAYBACK_EVENT, &PlaybackState { playing });
        }
        was_playing = is_playing;
        thread::sleep(if is_playing {
            PLAYING_INTERVAL
        } else {
            IDLE_INTERVAL
        });
    }
}

/// Hands finished decodes to the player and tells the frontend which sounds changed.
fn drain_and_emit(app: &AppHandle) {
    let Some(service) = app.try_state::<Mutex<AudioService>>() else {
        return;
    };
    let changed = lock(&service).soundboard_drain();
    for sound in &changed {
        let _ = app.emit(SOUND_EVENT, sound);
    }
}

fn emit_library(app: &AppHandle, sounds: &[SoundInfo]) {
    let _ = app.emit(LIBRARY_EVENT, sounds);
}

fn emit_sound(app: &AppHandle, sound: &SoundInfo) {
    let _ = app.emit(SOUND_EVENT, sound);
}

/// Every sound, in library order.
#[tauri::command(async)]
pub fn soundboard_list(service: ServiceState<'_>) -> Result<Vec<SoundInfo>, ServiceError> {
    Ok(lock(&service).soundboard_list())
}

/// Opens the file dialog for audio files and returns the chosen paths (empty when cancelled).
/// Pass them to `soundboard_add`.
#[tauri::command(async)]
pub fn soundboard_pick_files(
    app: AppHandle,
    window: WebviewWindow,
    service: ServiceState<'_>,
) -> Result<Vec<String>, ServiceError> {
    let locale = lock(&service).tray_summary().locale;
    let dialog = app
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter(translate(locale, SOUND_FILTER_KEY), &SOUND_EXTENSIONS);
    let chosen = blocking(|| dialog.blocking_pick_files()).unwrap_or_default();
    chosen
        .into_iter()
        .map(|file| {
            file.into_path()
                .map(|path| path.to_string_lossy().into_owned())
                .map_err(|error| ServiceError::SettingsIo {
                    action: "use the chosen file",
                    reason: error.to_string(),
                })
        })
        .collect()
}

/// Adds sound files by path (from the file dialog or a window drag and drop). Returns at once;
/// the new sounds are `loading` and arrive as `soundboard://sound` events when decoded (a sound
/// longer than 60 s arrives as `on_demand` with `long: true`, its audio already released).
#[tauri::command(async)]
pub fn soundboard_add(
    app: AppHandle,
    service: ServiceState<'_>,
    paths: Vec<String>,
) -> Result<AddOutcome, ServiceError> {
    // Metadata of a network path can take seconds: read it before taking the lock.
    let files = blocking(|| {
        paths
            .into_iter()
            .map(|path| CheckedSoundFile::check(PathBuf::from(path)))
            .collect()
    });
    let (outcome, sounds) = {
        let mut guard = lock(&service);
        let outcome = guard.soundboard_add_checked(files);
        (outcome, guard.soundboard_list())
    };
    if !outcome.added.is_empty() {
        emit_library(&app, &sounds);
    }
    Ok(outcome)
}

/// Removes a sound; its global shortcut is unregistered.
#[tauri::command(async)]
pub fn soundboard_remove(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
) -> Result<(), ServiceError> {
    let (had_shortcut, sounds) = {
        let mut guard = lock(&service);
        let had_shortcut = guard
            .soundboard_shortcuts()
            .iter()
            .any(|entry| entry.id == id);
        guard.soundboard_remove(&id)?;
        (had_shortcut, guard.soundboard_list())
    };
    if had_shortcut {
        shortcuts::reapply(&app);
    }
    emit_library(&app, &sounds);
    Ok(())
}

#[tauri::command(async)]
pub fn soundboard_rename(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
    name: String,
) -> Result<SoundInfo, ServiceError> {
    let sound = lock(&service).soundboard_rename(&id, &name)?;
    emit_sound(&app, &sound);
    Ok(sound)
}

/// Puts the sounds in the order of `ids` (every sound exactly once); returns the library.
#[tauri::command(async)]
pub fn soundboard_reorder(
    app: AppHandle,
    service: ServiceState<'_>,
    ids: Vec<String>,
) -> Result<Vec<SoundInfo>, ServiceError> {
    let sounds = lock(&service).soundboard_reorder(&ids)?;
    emit_library(&app, &sounds);
    Ok(sounds)
}

/// Linear gain, clamped to `0..=4`.
#[tauri::command(async)]
pub fn soundboard_set_volume(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
    volume: f32,
) -> Result<SoundInfo, ServiceError> {
    let sound = lock(&service).soundboard_set_volume(&id, volume)?;
    emit_sound(&app, &sound);
    Ok(sound)
}

/// Trim window in milliseconds; `end_ms: null` plays to the end of the file.
#[tauri::command(async)]
pub fn soundboard_set_trim(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
    start_ms: u32,
    end_ms: Option<u32>,
) -> Result<SoundInfo, ServiceError> {
    let sound = lock(&service).soundboard_set_trim(&id, start_ms, end_ms)?;
    emit_sound(&app, &sound);
    Ok(sound)
}

#[tauri::command(async)]
pub fn soundboard_set_mode(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
    mode: SoundMode,
) -> Result<SoundInfo, ServiceError> {
    let sound = lock(&service).soundboard_set_mode(&id, mode)?;
    emit_sound(&app, &sound);
    Ok(sound)
}

#[tauri::command(async)]
pub fn soundboard_set_colour(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
    colour: String,
) -> Result<SoundInfo, ServiceError> {
    let sound = lock(&service).soundboard_set_colour(&id, &colour)?;
    emit_sound(&app, &sound);
    Ok(sound)
}

/// Binds (or, with `null`, unbinds) the sound's global shortcut. A clash with an effects
/// shortcut or another sound is an error (`audio.shortcut_conflict`); an OS registration failure
/// comes back as `warning` and in `shortcuts_get().warnings["sound:<id>"]`.
#[tauri::command(async)]
pub fn soundboard_set_shortcut(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
    shortcut: Option<String>,
) -> Result<ShortcutOutcome, ServiceError> {
    let sound = lock(&service).soundboard_set_shortcut(&id, shortcut)?;
    shortcuts::reapply(&app);
    emit_sound(&app, &sound);
    let warning = shortcuts::sound_warning(&app, &sound.id);
    Ok(ShortcutOutcome { sound, warning })
}

/// Decodes the sound's file again, after a missing file was restored.
#[tauri::command(async)]
pub fn soundboard_reload(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
) -> Result<SoundInfo, ServiceError> {
    let sound = lock(&service).soundboard_reload(&id)?;
    emit_sound(&app, &sound);
    Ok(sound)
}

/// What a pad or hotkey does: starts, retriggers or (toggle mode) stops the sound. A long sound
/// that is not in memory turns `preparing` (reported by the next `soundboard://sound` event) and
/// starts once decoded; pressing it again cancels. `audio.not_running` while the engine is
/// stopped; `audio.sound_not_ready` while loading; `audio.sound_memory_budget` if it cannot fit.
#[tauri::command(async)]
pub fn soundboard_trigger(service: ServiceState<'_>, id: String) -> Result<(), ServiceError> {
    lock(&service).soundboard_trigger(&id)
}

/// Stops the sound if it plays and starts it otherwise, whatever its mode.
#[tauri::command(async)]
pub fn soundboard_toggle(service: ServiceState<'_>, id: String) -> Result<(), ServiceError> {
    lock(&service).soundboard_toggle(&id)
}

#[tauri::command(async)]
pub fn soundboard_stop(service: ServiceState<'_>, id: String) -> Result<(), ServiceError> {
    lock(&service).soundboard_stop(&id)
}

#[tauri::command(async)]
pub fn soundboard_stop_all(service: ServiceState<'_>) -> Result<(), ServiceError> {
    lock(&service).soundboard_stop_all()
}

/// The sounds playing right now (the same payload as `soundboard://playback`).
#[tauri::command(async)]
pub fn soundboard_playback(service: ServiceState<'_>) -> Result<PlaybackState, ServiceError> {
    let monitor = lock(&service).soundboard_monitor();
    Ok(PlaybackState {
        playing: monitor.read(),
    })
}

#[tauri::command(async)]
pub fn soundboard_mix_get(service: ServiceState<'_>) -> Result<SoundboardMix, ServiceError> {
    Ok(lock(&service).soundboard_mix_settings())
}

/// Sets the mix (clamped) live and returns what applies.
#[tauri::command(async)]
pub fn soundboard_mix_set(
    service: ServiceState<'_>,
    mix: SoundboardMix,
) -> Result<SoundboardMix, ServiceError> {
    Ok(lock(&service).set_soundboard_mix_settings(mix))
}
