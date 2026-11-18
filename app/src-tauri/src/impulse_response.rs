//! Commands for the convolution reverb's impulse responses: listing the slots, importing a file
//! through the native file dialog and emptying a slot.
//!
//! The dialog runs here, outside the service lock; the import itself (decode, copy, kernel check)
//! runs on the command's worker thread and takes the lock only for its own duration.

use std::path::PathBuf;

use fs_core_service::locale::{SOUND_FILTER_KEY, translate};
use fs_core_service::{ImpulseResponseInfo, SOUND_EXTENSIONS, ServiceError};
use tauri::WebviewWindow;
use tauri_plugin_dialog::DialogExt;

use crate::audio::{ServiceState, lock};

/// The four slots and what each holds.
#[tauri::command]
pub async fn ir_list(service: ServiceState<'_>) -> Result<Vec<ImpulseResponseInfo>, ServiceError> {
    Ok(lock(&service).impulse_responses())
}

/// Opens a file dialog and imports the chosen audio file into `slot`. Resolves with the slot, or
/// `null` when the dialog was cancelled.
#[tauri::command]
pub async fn ir_import(
    app: tauri::AppHandle,
    window: WebviewWindow,
    service: ServiceState<'_>,
    slot: String,
) -> Result<Option<ImpulseResponseInfo>, ServiceError> {
    let locale = lock(&service).tray_summary().locale;
    let Some(chosen) = app
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter(translate(locale, SOUND_FILTER_KEY), &SOUND_EXTENSIONS)
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path: PathBuf = chosen
        .into_path()
        .map_err(|error| ServiceError::SettingsIo {
            action: "use the chosen file",
            reason: error.to_string(),
        })?;
    let info = lock(&service).import_impulse_response(&slot, &path)?;
    Ok(Some(info))
}

/// Empties `slot` and deletes its kept copy.
#[tauri::command]
pub async fn ir_remove(service: ServiceState<'_>, slot: String) -> Result<(), ServiceError> {
    lock(&service).remove_impulse_response(&slot)
}
