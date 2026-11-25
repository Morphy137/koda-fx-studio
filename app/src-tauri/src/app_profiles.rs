//! Per-app profiles: the commands of the rule editor and the watcher thread that switches the
//! voice while a program runs. The watcher probes processes without the service lock, about
//! once a second, and only while the feature is on.

use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use fs_core_service::app_profiles::{
    ActiveProfileStatus, AppProfilesConfig, AppProfilesRuntime, ProcessObservation,
    probe_processes, running_apps,
};
use fs_core_service::{AudioService, ServiceError};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::audio::{ServiceState, lock};
use crate::tray;

/// The profile in effect changed. Payload: `ActiveProfileStatus | null`.
const STATUS_EVENT: &str = "app-profiles://status";
/// How often the running programs are compared with the rules.
const POLL_INTERVAL: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub struct AppProfilesState(Mutex<AppProfilesRuntime>);

fn runtime(state: &AppProfilesState) -> std::sync::MutexGuard<'_, AppProfilesRuntime> {
    state.0.lock().unwrap_or_else(|e| e.into_inner())
}

/// The feature switch and the rules.
#[tauri::command]
pub async fn app_profiles_get(
    service: ServiceState<'_>,
) -> Result<AppProfilesConfig, ServiceError> {
    Ok(lock(&service).app_profiles())
}

/// Replaces the rules; returns them as stored (sanitized). Takes effect on the next poll.
#[tauri::command]
pub async fn app_profiles_set(
    service: ServiceState<'_>,
    config: AppProfilesConfig,
) -> Result<AppProfilesConfig, ServiceError> {
    lock(&service).set_app_profiles(config)
}

/// The profile in effect, if any.
#[tauri::command(async)]
pub fn app_profiles_status(state: State<'_, AppProfilesState>) -> Option<ActiveProfileStatus> {
    runtime(&state).status()
}

/// Executable names of the programs that show a window, to pick a rule's process from.
#[tauri::command]
pub async fn app_profiles_running_apps() -> Vec<String> {
    running_apps()
}

/// Starts the watcher thread.
pub fn spawn_watcher(app: AppHandle) {
    thread::spawn(move || {
        loop {
            watch_once(&app);
            thread::sleep(POLL_INTERVAL);
        }
    });
}

fn watch_once(app: &AppHandle) {
    let service = app.state::<Mutex<AudioService>>();
    let enabled = lock(&service).app_profiles().enabled;
    // While off, an empty observation lets an active profile restore the previous voice.
    let observation = if enabled {
        probe_processes()
    } else {
        ProcessObservation::default()
    };
    let state = app.state::<AppProfilesState>();
    let outcome = {
        let mut runtime = runtime(&state);
        runtime.tick(&mut lock(&service), &observation)
    };
    // The publisher emits the new values (the switch flags a parameter change).
    if outcome.values.is_some() {
        tray::sync(app);
    }
    if outcome.status_changed {
        let _ = app.emit(STATUS_EVENT, &outcome.status);
    }
}
