//! Tauri commands and the background publisher for the audio service.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use fs_core_service::{
    AudioDevice, AudioService, AudioSettings, AudioSnapshot, ParamDescriptor, ParamValue,
    ParamValues, ServiceError,
};
use tauri::{AppHandle, Emitter, Manager, State};

/// Event carrying an `AudioSnapshot`.
const SNAPSHOT_EVENT: &str = "audio://snapshot";
/// Event carrying one engine event.
const ENGINE_EVENT: &str = "audio://event";
/// Event carrying `ParamValues`, emitted when parameters changed by something other than the
/// UI's own `audio_set_param` call (a preset, the end of gate learning).
const PARAMS_EVENT: &str = "audio://params";
/// Snapshot period while the engine runs (about 30 Hz).
const RUNNING_PUBLISH_INTERVAL: Duration = Duration::from_millis(33);
/// Snapshot period while the engine is stopped (2 Hz heartbeat).
const STOPPED_PUBLISH_INTERVAL: Duration = Duration::from_millis(500);

type ServiceState<'a> = State<'a, Mutex<AudioService>>;

fn lock(service: &Mutex<AudioService>) -> MutexGuard<'_, AudioService> {
    service.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Stops the engine; used when the application exits.
pub fn stop_engine(service: &Mutex<AudioService>) {
    lock(service).stop();
}

/// Starts the thread that pushes snapshots and engine events to the frontend.
pub fn spawn_publisher(app: AppHandle) {
    thread::spawn(move || publish_forever(&app));
}

fn publish_forever(app: &AppHandle) {
    let service = app.state::<Mutex<AudioService>>();
    loop {
        let (snapshot, events, changed_params) = {
            let mut guard = lock(&service);
            let snapshot = guard.snapshot();
            let events = guard.drain_events();
            let changed_params = guard.take_params_changed().then(|| guard.param_values());
            (snapshot, events, changed_params)
        };
        for event in &events {
            let _ = app.emit(ENGINE_EVENT, event);
        }
        if let Some(values) = &changed_params {
            let _ = app.emit(PARAMS_EVENT, values);
        }
        let interval = if snapshot.running {
            RUNNING_PUBLISH_INTERVAL
        } else {
            STOPPED_PUBLISH_INTERVAL
        };
        let _ = app.emit(SNAPSHOT_EVENT, &snapshot);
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
pub async fn audio_start(service: ServiceState<'_>) -> Result<AudioSnapshot, ServiceError> {
    let mut guard = lock(&service);
    guard.start()?;
    Ok(guard.snapshot())
}

#[tauri::command]
pub async fn audio_stop(service: ServiceState<'_>) -> Result<AudioSnapshot, ServiceError> {
    let mut guard = lock(&service);
    guard.stop();
    Ok(guard.snapshot())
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

#[tauri::command]
pub async fn audio_list_presets(
    service: ServiceState<'_>,
) -> Result<Vec<&'static str>, ServiceError> {
    Ok(lock(&service).list_presets())
}

#[tauri::command]
pub async fn audio_apply_preset(
    service: ServiceState<'_>,
    id: String,
) -> Result<ParamValues, ServiceError> {
    lock(&service).apply_preset(&id)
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
