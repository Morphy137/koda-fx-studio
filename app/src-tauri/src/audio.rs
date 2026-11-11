//! Tauri commands and the background publisher for the audio service.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use fs_core_service::{AudioDevice, AudioService, AudioSettings, AudioSnapshot, ServiceError};
use tauri::{AppHandle, Emitter, Manager, State};

/// Event carrying an `AudioSnapshot`.
const SNAPSHOT_EVENT: &str = "audio://snapshot";
/// Event carrying one engine event.
const ENGINE_EVENT: &str = "audio://event";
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
        let (snapshot, events) = {
            let mut guard = lock(&service);
            (guard.snapshot(), guard.drain_events())
        };
        for event in &events {
            let _ = app.emit(ENGINE_EVENT, event);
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
    guard.set_input_gain_db(gain_db);
    Ok(guard.settings())
}
