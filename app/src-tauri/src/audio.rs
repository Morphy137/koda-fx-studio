//! Tauri commands and the background publisher for the audio service.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use fs_core_service::{
    AudioDevice, AudioService, AudioSettings, AudioSnapshot, CharacterEntry, ParamDescriptor,
    ParamValue, ParamValues, ServiceError, ShortcutBindings, VisualLayout,
};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::shortcuts::{self, ShortcutsState};
use crate::tray;

/// Event carrying an `AudioSnapshot`. The periodic ones omit `settings` and `chain_order` while
/// they are unchanged.
const SNAPSHOT_EVENT: &str = "audio://snapshot";
/// The periodic snapshot is sent whole at least this often, so a listener that started late or
/// holds something stale catches up.
const FULL_SNAPSHOT_INTERVAL: Duration = Duration::from_secs(1);
/// Event carrying one engine event.
const ENGINE_EVENT: &str = "audio://event";
/// Event carrying `ParamValues`, emitted when parameters changed by something other than the
/// UI's own `audio_set_param` call (a preset, the end of gate learning).
const PARAMS_EVENT: &str = "audio://params";
/// Event carrying a `VisualFrame`, emitted while the visualiser is enabled and the engine runs.
const VISUAL_EVENT: &str = "audio://visual";
/// Snapshot (and visualiser frame) period while the engine runs (about 30 Hz).
const RUNNING_PUBLISH_INTERVAL: Duration = Duration::from_millis(33);
/// Snapshot period while the engine is stopped (2 Hz heartbeat).
const STOPPED_PUBLISH_INTERVAL: Duration = Duration::from_millis(500);
/// How often the tray menu is compared with the application state.
const TRAY_SYNC_INTERVAL: Duration = Duration::from_millis(400);

pub(crate) type ServiceState<'a> = State<'a, Mutex<AudioService>>;

/// Runs work that may block for seconds. On a Tokio worker (where `#[tauri::command(async)]`
/// runs) the other tasks are first handed to another worker; elsewhere it just runs.
pub(crate) fn blocking<T>(work: impl FnOnce() -> T) -> T {
    tokio::task::block_in_place(work)
}

/// The service lock. It can be held for seconds (the engine opening its devices), so waiting for
/// it goes through [`blocking`].
pub(crate) fn lock(service: &Mutex<AudioService>) -> MutexGuard<'_, AudioService> {
    match service.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => {
            blocking(|| service.lock().unwrap_or_else(PoisonError::into_inner))
        }
    }
}

/// Runs `action` under the service lock and, when it succeeds, brings the tray menu up to date.
pub(crate) fn lock_then_sync_tray<T>(
    app: &AppHandle,
    service: &Mutex<AudioService>,
    action: impl FnOnce(&mut AudioService) -> Result<T, ServiceError>,
) -> Result<T, ServiceError> {
    let result = action(&mut lock(service));
    if result.is_ok() {
        tray::sync(app);
    }
    result
}

pub(crate) fn emit_params(app: &AppHandle, values: &ParamValues) {
    let _ = app.emit(PARAMS_EVENT, values);
}

pub(crate) fn emit_snapshot(app: &AppHandle, snapshot: &AudioSnapshot) {
    let _ = app.emit(SNAPSHOT_EVENT, snapshot);
}

/// The parts of the snapshot that rarely change, as the publisher last sent them.
#[derive(Default)]
struct SentStatic {
    last: Option<(AudioSettings, Vec<String>, Instant)>,
}

impl SentStatic {
    /// True when `snapshot` has to go out whole; remembers it as sent.
    fn needs_full(&mut self, snapshot: &AudioSnapshot, now: Instant) -> bool {
        let fresh = self.last.as_ref().is_some_and(|(settings, order, at)| {
            *settings == snapshot.settings
                && *order == snapshot.chain_order
                && now.duration_since(*at) < FULL_SNAPSHOT_INTERVAL
        });
        if !fresh {
            self.last = Some((snapshot.settings.clone(), snapshot.chain_order.clone(), now));
        }
        !fresh
    }
}

/// `snapshot` without the fields the listener already has.
fn live_part(snapshot: &AudioSnapshot) -> serde_json::Result<serde_json::Value> {
    let mut value = serde_json::to_value(snapshot)?;
    if let Some(fields) = value.as_object_mut() {
        fields.remove("settings");
        fields.remove("chain_order");
    }
    Ok(value)
}

/// Stops the engine and writes any unsaved settings; used when the application exits.
pub fn shutdown(service: &Mutex<AudioService>) {
    let mut guard = lock(service);
    guard.shut_down();
    if let Err(error) = guard.flush() {
        tracing::error!(%error, "could not save the settings on exit");
    }
}

/// Starts the thread that pushes snapshots, visualiser frames and engine events to the frontend,
/// writes the settings when they are due and keeps the tray menu in sync.
pub fn spawn_publisher(app: AppHandle) {
    thread::spawn(move || publish_forever(&app));
}

fn publish_forever(app: &AppHandle) {
    let service = app.state::<Mutex<AudioService>>();
    let mut last_tray_sync = Instant::now();
    let mut sent = SentStatic::default();
    loop {
        let (snapshot, events, changed_params, visual, save) = {
            let mut guard = lock(&service);
            guard.supervise_engine();
            let snapshot = guard.snapshot();
            let events = guard.drain_events();
            let changed_params = guard.take_params_changed().then(|| guard.param_values());
            let visual = guard.take_visual_frame();
            let save = guard.take_pending_save();
            (snapshot, events, changed_params, visual, save)
        };
        for event in &events {
            let _ = app.emit(ENGINE_EVENT, event);
        }
        if let Some(values) = &changed_params {
            emit_params(app, values);
        }
        if let Some(frame) = &visual {
            let _ = app.emit(VISUAL_EVENT, frame);
        }
        if sent.needs_full(&snapshot, Instant::now()) {
            emit_snapshot(app, &snapshot);
        } else if let Ok(live) = live_part(&snapshot) {
            let _ = app.emit(SNAPSHOT_EVENT, live);
        }
        // The file is written without the service lock; a failed write is retried.
        if let Some(save) = save
            && let Err(error) = save.write()
        {
            tracing::warn!(%error, "could not save the settings; retrying");
            lock(&service).mark_dirty();
        }
        if last_tray_sync.elapsed() >= TRAY_SYNC_INTERVAL {
            tray::sync(app);
            last_tray_sync = Instant::now();
        }
        let interval = if snapshot.running {
            RUNNING_PUBLISH_INTERVAL
        } else {
            STOPPED_PUBLISH_INTERVAL
        };
        thread::sleep(interval);
    }
}

#[tauri::command(async)]
pub fn audio_list_devices() -> Result<Vec<AudioDevice>, ServiceError> {
    AudioService::list_devices()
}

#[tauri::command(async)]
pub fn audio_start(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<AudioSnapshot, ServiceError> {
    blocking(|| {
        lock_then_sync_tray(&app, &service, |audio| {
            audio.start()?;
            Ok(audio.snapshot())
        })
    })
}

#[tauri::command(async)]
pub fn audio_stop(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<AudioSnapshot, ServiceError> {
    blocking(|| {
        lock_then_sync_tray(&app, &service, |audio| {
            audio.stop();
            Ok(audio.snapshot())
        })
    })
}

#[tauri::command(async)]
pub fn audio_snapshot(service: ServiceState<'_>) -> Result<AudioSnapshot, ServiceError> {
    Ok(lock(&service).snapshot())
}

#[tauri::command(async)]
pub fn audio_apply_settings(
    service: ServiceState<'_>,
    settings: AudioSettings,
) -> Result<AudioSettings, ServiceError> {
    blocking(|| lock(&service).apply_settings(settings))
}

#[tauri::command(async)]
pub fn audio_set_monitor_enabled(
    service: ServiceState<'_>,
    enabled: bool,
) -> Result<AudioSettings, ServiceError> {
    let mut guard = lock(&service);
    guard.set_monitor_enabled(enabled);
    Ok(guard.settings())
}

#[tauri::command(async)]
pub fn audio_set_monitor_gain_db(
    service: ServiceState<'_>,
    gain_db: f32,
) -> Result<AudioSettings, ServiceError> {
    let mut guard = lock(&service);
    guard.set_monitor_gain_db(gain_db);
    Ok(guard.settings())
}

#[tauri::command(async)]
pub fn audio_set_feedback_auto_duck(
    service: ServiceState<'_>,
    enabled: bool,
) -> Result<AudioSettings, ServiceError> {
    let mut guard = lock(&service);
    guard.set_feedback_auto_duck(enabled);
    Ok(guard.settings())
}

/// Dismisses the live feedback warning and restores the monitored voice.
#[tauri::command(async)]
pub fn audio_acknowledge_feedback(service: ServiceState<'_>) -> Result<(), ServiceError> {
    lock(&service).acknowledge_feedback();
    Ok(())
}

#[tauri::command(async)]
pub fn audio_set_input_gain_db(
    service: ServiceState<'_>,
    gain_db: f32,
) -> Result<AudioSettings, ServiceError> {
    let mut guard = lock(&service);
    guard.set_input_gain_db(gain_db)?;
    Ok(guard.settings())
}

#[tauri::command(async)]
pub fn audio_describe_params(
    service: ServiceState<'_>,
) -> Result<Vec<ParamDescriptor>, ServiceError> {
    Ok(lock(&service).describe_params())
}

#[tauri::command(async)]
pub fn audio_param_values(service: ServiceState<'_>) -> Result<ParamValues, ServiceError> {
    Ok(lock(&service).param_values())
}

/// Returns the value that was stored (clamped).
#[tauri::command(async)]
pub fn audio_set_param(
    service: ServiceState<'_>,
    id: String,
    value: ParamValue,
) -> Result<ParamValue, ServiceError> {
    lock(&service).set_param(&id, value)
}

#[tauri::command(async)]
pub fn audio_set_params(
    service: ServiceState<'_>,
    changes: BTreeMap<String, ParamValue>,
) -> Result<ParamValues, ServiceError> {
    lock(&service).set_params(&changes)
}

/// Applies a factory (`natural`) or user (`user:my-voice`) preset.
#[tauri::command(async)]
pub fn audio_apply_preset(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
) -> Result<ParamValues, ServiceError> {
    lock_then_sync_tray(&app, &service, |audio| audio.apply_preset(&id))
}

/// Starts (`learning = true`) or finishes (`false`) the noise gate's "learn silence" run.
#[tauri::command(async)]
pub fn audio_gate_learn(service: ServiceState<'_>, learning: bool) -> Result<(), ServiceError> {
    let mut guard = lock(&service);
    if learning {
        guard.start_gate_learning()
    } else {
        guard.finish_gate_learning()
    }
}

/// The equaliser's response in dB at each requested frequency (hertz).
#[tauri::command(async)]
pub fn audio_eq_response(
    service: ServiceState<'_>,
    frequencies: Vec<f32>,
) -> Result<Vec<f32>, ServiceError> {
    Ok(lock(&service).eq_response(&frequencies))
}

/// Software mute of everything sent to the virtual cable and the monitor. Returns the new state.
#[tauri::command(async)]
pub fn audio_set_muted(
    app: AppHandle,
    service: ServiceState<'_>,
    muted: bool,
) -> Result<bool, ServiceError> {
    lock(&service).set_muted(muted);
    tray::sync(&app);
    Ok(muted)
}

/// The order of the seven reorderable modules, first to last.
#[tauri::command(async)]
pub fn audio_get_chain_order(service: ServiceState<'_>) -> Result<Vec<String>, ServiceError> {
    Ok(lock(&service).chain_order())
}

/// Reorders the modules live; `order` must be a permutation of exactly the seven reorderable
/// module ids. Returns the parameter values, preset and order after the change.
#[tauri::command(async)]
pub fn audio_set_chain_order(
    service: ServiceState<'_>,
    order: Vec<String>,
) -> Result<ParamValues, ServiceError> {
    lock(&service).set_chain_order(&order)
}

/// Switches the visualiser (`audio://visual` frames and the taps in the chain) on or off.
#[tauri::command(async)]
pub fn audio_set_visualizer(service: ServiceState<'_>, enabled: bool) -> Result<(), ServiceError> {
    lock(&service).set_visualizer_enabled(enabled);
    Ok(())
}

/// Static description of the visualiser's bands and rates.
#[tauri::command(async)]
pub fn audio_visual_layout() -> Result<VisualLayout, ServiceError> {
    Ok(VisualLayout::current())
}

/// Every visible character in grid order: the built-in ones that were not deleted (`"none"`
/// first), then the user's by name.
#[tauri::command(async)]
pub fn audio_list_characters(
    service: ServiceState<'_>,
) -> Result<Vec<CharacterEntry>, ServiceError> {
    Ok(lock(&service).characters())
}

/// Saves the current `fx_*` values as a new user character and makes it active.
#[tauri::command(async)]
pub fn audio_character_save(
    service: ServiceState<'_>,
    name: String,
) -> Result<CharacterEntry, ServiceError> {
    lock(&service).save_character(&name)
}

/// Overwrites the active character (a built-in becomes an override) with the current `fx_*`
/// values and broadcasts `audio://params`.
#[tauri::command(async)]
pub fn audio_character_save_active(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<ParamValues, ServiceError> {
    let values = lock(&service).save_active_character()?;
    emit_params(&app, &values);
    Ok(values)
}

/// Renames a character, built-in or user (its id stays).
#[tauri::command(async)]
pub fn audio_character_rename(
    service: ServiceState<'_>,
    id: String,
    name: String,
) -> Result<CharacterEntry, ServiceError> {
    lock(&service).rename_character(&id, &name)
}

/// Deletes a character; a built-in is hidden. Broadcasts `audio://params`.
#[tauri::command(async)]
pub fn audio_character_delete(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
) -> Result<ParamValues, ServiceError> {
    let values = lock(&service).delete_character(&id)?;
    emit_params(&app, &values);
    Ok(values)
}

/// Removes the overrides of the built-in characters and brings back the deleted ones; user
/// characters stay. Broadcasts `audio://params`.
#[tauri::command(async)]
pub fn audio_characters_restore_factory(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<ParamValues, ServiceError> {
    let values = lock(&service).restore_factory_characters()?;
    emit_params(&app, &values);
    Ok(values)
}

/// Applies voice character preset `id` (`fx_*` parameters only) and broadcasts `audio://params`.
#[tauri::command(async)]
pub fn audio_apply_character(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
) -> Result<ParamValues, ServiceError> {
    let values = lock(&service).apply_character(&id)?;
    emit_params(&app, &values);
    Ok(values)
}

/// Cycles forward through character presets and broadcasts `audio://params`.
#[tauri::command(async)]
pub fn audio_next_character(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<ParamValues, ServiceError> {
    let values = lock(&service).next_character()?;
    emit_params(&app, &values);
    Ok(values)
}

/// Cycles backward through character presets and broadcasts `audio://params`.
#[tauri::command(async)]
pub fn audio_prev_character(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<ParamValues, ServiceError> {
    let values = lock(&service).prev_character()?;
    emit_params(&app, &values);
    Ok(values)
}

/// Switches the master FX bypass without altering individual `<fx_*>.enabled` states or the
/// active character, and broadcasts `audio://params`.
#[tauri::command(async)]
pub fn audio_set_fx_enabled(
    app: AppHandle,
    service: ServiceState<'_>,
    enabled: bool,
) -> Result<ParamValues, ServiceError> {
    let values = lock(&service).set_fx_enabled(enabled)?;
    emit_params(&app, &values);
    Ok(values)
}

/// Triggers the radio PTT start chime when the audio engine is running.
#[tauri::command(async)]
pub fn audio_radio_ptt_start(service: ServiceState<'_>) -> Result<(), ServiceError> {
    lock(&service).trigger_radio_ptt_start();
    Ok(())
}

/// Triggers the radio PTT release chime when the audio engine is running.
#[tauri::command(async)]
pub fn audio_radio_ptt_end(service: ServiceState<'_>) -> Result<(), ServiceError> {
    lock(&service).trigger_radio_ptt_end();
    Ok(())
}

/// Presses the censor bleep hold when the audio engine is running.
#[tauri::command(async)]
pub fn audio_bleep_start(service: ServiceState<'_>) -> Result<(), ServiceError> {
    lock(&service).trigger_bleep_start();
    Ok(())
}

/// Releases the censor bleep hold when the audio engine is running.
#[tauri::command(async)]
pub fn audio_bleep_end(service: ServiceState<'_>) -> Result<(), ServiceError> {
    lock(&service).trigger_bleep_end();
    Ok(())
}

/// Returns the persisted global shortcut bindings together with any OS registration warnings.
#[tauri::command(async)]
pub fn shortcuts_get(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<ShortcutsState, ServiceError> {
    let bindings = lock(&service).shortcuts().clone();
    Ok(shortcuts::state_for(&app, bindings))
}

/// Validates and saves new global shortcut bindings, re-registers them with the OS (recording
/// per-action warnings on failure without aborting), and emits `shortcuts://changed`.
#[tauri::command(async)]
pub fn shortcuts_set(
    app: AppHandle,
    service: ServiceState<'_>,
    shortcuts: ShortcutBindings,
) -> Result<ShortcutsState, ServiceError> {
    let bindings = lock(&service).set_shortcuts(shortcuts)?;
    Ok(apply_and_emit_shortcuts(&app, bindings))
}

/// Resets global shortcut bindings to defaults, re-registers them with the OS, and emits
/// `shortcuts://changed`.
#[tauri::command(async)]
pub fn shortcuts_reset(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<ShortcutsState, ServiceError> {
    let bindings = lock(&service).reset_shortcuts()?;
    Ok(apply_and_emit_shortcuts(&app, bindings))
}

fn apply_and_emit_shortcuts(app: &AppHandle, bindings: ShortcutBindings) -> ShortcutsState {
    let state = shortcuts::apply(app, bindings);
    shortcuts::emit_changed(app, &state);
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_fields_are_sent_on_change_and_periodically() {
        let mut service = AudioService::new();
        let mut snapshot = service.snapshot();
        let mut sent = SentStatic::default();
        let start = Instant::now();
        let soon = start + RUNNING_PUBLISH_INTERVAL;
        assert!(sent.needs_full(&snapshot, start), "the first one is whole");
        assert!(!sent.needs_full(&snapshot, soon));
        snapshot.chain_order.reverse();
        assert!(sent.needs_full(&snapshot, soon), "a new order");
        snapshot.settings.monitor_gain_db -= 1.0;
        assert!(sent.needs_full(&snapshot, soon), "new settings");
        assert!(!sent.needs_full(&snapshot, soon));
        assert!(sent.needs_full(&snapshot, soon + FULL_SNAPSHOT_INTERVAL));
    }

    #[test]
    fn the_live_part_omits_only_the_static_fields() {
        let value = live_part(&AudioService::new().snapshot()).unwrap();
        let fields = value.as_object().unwrap();
        assert!(!fields.contains_key("settings"));
        assert!(!fields.contains_key("chain_order"));
        assert!(fields.contains_key("meters") && fields.contains_key("running"));
    }
}
