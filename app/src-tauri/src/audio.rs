//! Tauri commands and the background publisher for the audio service.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use fs_core_service::{
    AudioDevice, AudioService, AudioSettings, AudioSnapshot, ParamDescriptor, ParamValue,
    ParamValues, ServiceError, VisualLayout,
};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::tray;

/// Event carrying an `AudioSnapshot`.
const SNAPSHOT_EVENT: &str = "audio://snapshot";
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

pub(crate) fn lock(service: &Mutex<AudioService>) -> MutexGuard<'_, AudioService> {
    service.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Stops the engine and writes any unsaved settings; used when the application exits.
pub fn shutdown(service: &Mutex<AudioService>) {
    let mut guard = lock(service);
    guard.stop();
    if let Err(error) = guard.flush() {
        eprintln!("could not save the settings on exit: {error}");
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
    loop {
        let (snapshot, events, changed_params, visual, save) = {
            let mut guard = lock(&service);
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
            let _ = app.emit(PARAMS_EVENT, values);
        }
        if let Some(frame) = &visual {
            let _ = app.emit(VISUAL_EVENT, frame);
        }
        let _ = app.emit(SNAPSHOT_EVENT, &snapshot);
        // The file is written without the service lock; a failed write is retried.
        if let Some(save) = save
            && let Err(error) = save.write()
        {
            eprintln!("could not save the settings: {error}");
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

#[tauri::command]
pub async fn audio_list_devices(
    service: ServiceState<'_>,
) -> Result<Vec<AudioDevice>, ServiceError> {
    lock(&service).list_devices()
}

#[tauri::command]
pub async fn audio_start(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<AudioSnapshot, ServiceError> {
    let snapshot = {
        let mut guard = lock(&service);
        guard.start()?;
        guard.snapshot()
    };
    tray::sync(&app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn audio_stop(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<AudioSnapshot, ServiceError> {
    let snapshot = {
        let mut guard = lock(&service);
        guard.stop();
        guard.snapshot()
    };
    tray::sync(&app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn audio_snapshot(service: ServiceState<'_>) -> Result<AudioSnapshot, ServiceError> {
    Ok(lock(&service).snapshot())
}

#[tauri::command]
pub async fn audio_apply_settings(
    service: ServiceState<'_>,
    settings: AudioSettings,
) -> Result<AudioSettings, ServiceError> {
    lock(&service).apply_settings(settings)
}

#[tauri::command]
pub async fn audio_set_monitor_enabled(
    service: ServiceState<'_>,
    enabled: bool,
) -> Result<AudioSettings, ServiceError> {
    let mut guard = lock(&service);
    guard.set_monitor_enabled(enabled);
    Ok(guard.settings())
}

#[tauri::command]
pub async fn audio_set_monitor_gain_db(
    service: ServiceState<'_>,
    gain_db: f32,
) -> Result<AudioSettings, ServiceError> {
    let mut guard = lock(&service);
    guard.set_monitor_gain_db(gain_db);
    Ok(guard.settings())
}

#[tauri::command]
pub async fn audio_set_input_gain_db(
    service: ServiceState<'_>,
    gain_db: f32,
) -> Result<AudioSettings, ServiceError> {
    let mut guard = lock(&service);
    guard.set_input_gain_db(gain_db)?;
    Ok(guard.settings())
}

#[tauri::command]
pub async fn audio_describe_params(
    service: ServiceState<'_>,
) -> Result<Vec<ParamDescriptor>, ServiceError> {
    Ok(lock(&service).describe_params())
}

#[tauri::command]
pub async fn audio_param_values(service: ServiceState<'_>) -> Result<ParamValues, ServiceError> {
    Ok(lock(&service).param_values())
}

/// Returns the value that was stored (clamped).
#[tauri::command]
pub async fn audio_set_param(
    service: ServiceState<'_>,
    id: String,
    value: ParamValue,
) -> Result<ParamValue, ServiceError> {
    lock(&service).set_param(&id, value)
}

#[tauri::command]
pub async fn audio_set_params(
    service: ServiceState<'_>,
    changes: BTreeMap<String, ParamValue>,
) -> Result<ParamValues, ServiceError> {
    lock(&service).set_params(&changes)
}

/// The factory preset ids (kept for the existing UI; `audio_presets_list` lists user presets too).
#[tauri::command]
pub async fn audio_list_presets(
    service: ServiceState<'_>,
) -> Result<Vec<&'static str>, ServiceError> {
    Ok(lock(&service).list_presets())
}

/// Applies a factory (`natural`) or user (`user:my-voice`) preset.
#[tauri::command]
pub async fn audio_apply_preset(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
) -> Result<ParamValues, ServiceError> {
    let values = lock(&service).apply_preset(&id)?;
    tray::sync(&app);
    Ok(values)
}

/// Starts (`learning = true`) or finishes (`false`) the noise gate's "learn silence" run.
#[tauri::command]
pub async fn audio_gate_learn(
    service: ServiceState<'_>,
    learning: bool,
) -> Result<(), ServiceError> {
    let mut guard = lock(&service);
    if learning {
        guard.start_gate_learning()
    } else {
        guard.finish_gate_learning()
    }
}

/// The equaliser's response in dB at each requested frequency (hertz).
#[tauri::command]
pub async fn audio_eq_response(
    service: ServiceState<'_>,
    frequencies: Vec<f32>,
) -> Result<Vec<f32>, ServiceError> {
    Ok(lock(&service).eq_response(&frequencies))
}

/// Software mute of everything sent to the virtual cable and the monitor. Returns the new state.
#[tauri::command]
pub async fn audio_set_muted(
    app: AppHandle,
    service: ServiceState<'_>,
    muted: bool,
) -> Result<bool, ServiceError> {
    lock(&service).set_muted(muted);
    tray::sync(&app);
    Ok(muted)
}

/// The order of the seven reorderable modules, first to last.
#[tauri::command]
pub async fn audio_get_chain_order(service: ServiceState<'_>) -> Result<Vec<String>, ServiceError> {
    Ok(lock(&service).chain_order())
}

/// Reorders the modules live; `order` must be a permutation of exactly the seven reorderable
/// module ids. Returns the parameter values, preset and order after the change.
#[tauri::command]
pub async fn audio_set_chain_order(
    service: ServiceState<'_>,
    order: Vec<String>,
) -> Result<ParamValues, ServiceError> {
    lock(&service).set_chain_order(&order)
}

/// Switches the visualiser (`audio://visual` frames and the taps in the chain) on or off.
#[tauri::command]
pub async fn audio_set_visualizer(
    service: ServiceState<'_>,
    enabled: bool,
) -> Result<(), ServiceError> {
    lock(&service).set_visualizer_enabled(enabled);
    Ok(())
}

/// Static description of the visualiser's bands and rates.
#[tauri::command]
pub async fn audio_visual_layout() -> Result<VisualLayout, ServiceError> {
    Ok(VisualLayout::current())
}
