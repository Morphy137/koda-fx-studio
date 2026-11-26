//! Commands for the persisted behaviour switches, the frontend's own preferences and quitting.

use fs_core_service::{BehaviorPatch, BehaviorSettings, ServiceError};
use serde_json::Value;
use tauri::AppHandle;

use crate::audio::{ServiceState, lock};
use crate::{autostart, tray, window};

/// The launch and window behaviour: `start_engine_on_launch`, `resume_engine_state`,
/// `launch_at_login`, `close_to_tray`, `start_minimized`, `silence_soundboard_when_muted`.
#[tauri::command(async)]
pub fn behavior_get(service: ServiceState<'_>) -> Result<BehaviorSettings, ServiceError> {
    Ok(lock(&service).behavior())
}

/// Updates the fields present in `patch` and returns the full behaviour. `launch_at_login` is
/// applied to Windows first; if that fails nothing is changed.
#[tauri::command(async)]
pub fn behavior_update(
    app: AppHandle,
    service: ServiceState<'_>,
    patch: BehaviorPatch,
) -> Result<BehaviorSettings, ServiceError> {
    if let Some(enabled) = patch.launch_at_login {
        autostart::apply(&app, enabled)?;
    }
    let behavior = lock(&service).update_behavior(patch);
    window::remember_close_to_tray(&app, behavior.close_to_tray);
    Ok(behavior)
}

/// The frontend's preferences, a JSON object (`{}` until something was stored).
#[tauri::command(async)]
pub fn ui_prefs_get(service: ServiceState<'_>) -> Result<Value, ServiceError> {
    Ok(lock(&service).ui_prefs())
}

/// Replaces the frontend's preferences. `value` must be a JSON object of at most 64 KiB.
#[tauri::command(async)]
pub fn ui_prefs_set(
    app: AppHandle,
    service: ServiceState<'_>,
    value: Value,
) -> Result<(), ServiceError> {
    lock(&service).set_frontend_ui_prefs(value)?;
    // The tray follows the language stored under `locale`.
    tray::sync(&app);
    Ok(())
}

/// Stops the engine, saves the settings and exits the application.
#[tauri::command(async)]
pub fn app_quit(app: AppHandle) {
    window::quit(&app);
}
