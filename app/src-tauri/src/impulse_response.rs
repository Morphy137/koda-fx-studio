//! Commands for the convolution reverb's impulse responses: listing the library, adding or
//! replacing a file through the native file dialog, and removing an entry.
//!
//! The dialog and the slow half of an import (decode, kernel check, copy) run outside the
//! service lock, which is taken only to register the prepared file.

use std::path::PathBuf;

use fs_core_service::locale::{SOUND_FILTER_KEY, translate};
use fs_core_service::{ImpulseResponseInfo, SOUND_EXTENSIONS, ServiceError};
use tauri::{AppHandle, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::audio::{ServiceState, blocking, emit_params, lock};

fn pick_ir_file(
    app: &AppHandle,
    window: &WebviewWindow,
    service: &ServiceState<'_>,
) -> Result<Option<PathBuf>, ServiceError> {
    let locale = lock(service).tray_summary().locale;
    let dialog = app
        .dialog()
        .file()
        .set_parent(window)
        .add_filter(translate(locale, SOUND_FILTER_KEY), &SOUND_EXTENSIONS);
    let Some(chosen) = blocking(|| dialog.blocking_pick_file()) else {
        return Ok(None);
    };
    let path = chosen
        .into_path()
        .map_err(|error| ServiceError::SettingsIo {
            action: "use the chosen file",
            reason: error.to_string(),
        })?;
    Ok(Some(path))
}

/// Every imported impulse response, in library order.
#[tauri::command(async)]
pub fn ir_list(service: ServiceState<'_>) -> Result<Vec<ImpulseResponseInfo>, ServiceError> {
    Ok(lock(&service).impulse_responses())
}

/// Opens a file dialog and appends the chosen audio file to the impulse response library.
/// Resolves with the added entry, or `null` when the dialog was cancelled.
#[tauri::command(async)]
pub fn ir_add(
    app: AppHandle,
    window: WebviewWindow,
    service: ServiceState<'_>,
) -> Result<Option<ImpulseResponseInfo>, ServiceError> {
    let Some(path) = pick_ir_file(&app, &window, &service)? else {
        return Ok(None);
    };
    let importer = lock(&service).impulse_response_importer();
    let prepared = blocking(|| importer.prepare(&path))?;
    let info = lock(&service).add_impulse_response(prepared)?;
    Ok(Some(info))
}

/// Opens a file dialog and replaces impulse response `id` in place. Resolves with the updated
/// entry, or `null` when the dialog was cancelled.
#[tauri::command(async)]
pub fn ir_replace(
    app: AppHandle,
    window: WebviewWindow,
    service: ServiceState<'_>,
    id: String,
) -> Result<Option<ImpulseResponseInfo>, ServiceError> {
    let Some(path) = pick_ir_file(&app, &window, &service)? else {
        return Ok(None);
    };
    let importer = lock(&service).impulse_response_importer();
    let prepared = blocking(|| importer.prepare(&path))?;
    let info = lock(&service).replace_impulse_response(&id, prepared)?;
    Ok(Some(info))
}

/// Removes impulse response `id` and deletes its kept copy. Emits `audio://params` when the
/// removed item was active and `fx_ir_reverb.ir` was reset to `none`.
#[tauri::command(async)]
pub fn ir_remove(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
) -> Result<(), ServiceError> {
    let updated_params = {
        let mut guard = lock(&service);
        let reset_selection = guard.remove_impulse_response(&id)?;
        reset_selection.then(|| guard.param_values())
    };
    if let Some(values) = updated_params {
        emit_params(&app, &values);
    }
    Ok(())
}
