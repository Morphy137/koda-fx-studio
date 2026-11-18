//! Commands for the preset library: listing, saving, renaming, deleting, and exporting or
//! importing `.fspreset` files through the native file dialogs.
//!
//! The dialogs run here, on the Rust side, so the frontend needs no dialog package or permission.
//! The service lock is never held while a dialog is open.

use std::path::PathBuf;

use fs_core_service::locale::{PRESET_FILTER_KEY, translate};
use fs_core_service::storage::preset_file::PRESET_EXTENSION;
use fs_core_service::{ParamValues, PresetEntry, ServiceError};
use tauri::{AppHandle, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};

use crate::audio::{self, ServiceState, lock};
use crate::tray;

/// Every preset: the factory ones first, then the user's by name.
#[tauri::command]
pub async fn audio_presets_list(
    service: ServiceState<'_>,
) -> Result<Vec<PresetEntry>, ServiceError> {
    Ok(lock(&service).presets())
}

/// Saves the current chain values and module order as a new user preset and makes it active.
#[tauri::command]
pub async fn audio_preset_save(
    app: AppHandle,
    service: ServiceState<'_>,
    name: String,
) -> Result<PresetEntry, ServiceError> {
    let entry = lock(&service).save_preset(&name)?;
    tray::sync(&app);
    Ok(entry)
}

/// Replaces the contents of a preset (a built-in becomes an override) with the current chain and
/// makes it active.
#[tauri::command]
pub async fn audio_preset_overwrite(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
) -> Result<PresetEntry, ServiceError> {
    let entry = lock(&service).overwrite_preset(&id)?;
    tray::sync(&app);
    Ok(entry)
}

/// Renames a preset (its id stays); a built-in becomes an override that keeps its values.
#[tauri::command]
pub async fn audio_preset_rename(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
    name: String,
) -> Result<PresetEntry, ServiceError> {
    let entry = lock(&service).rename_preset(&id, &name)?;
    tray::sync(&app);
    Ok(entry)
}

/// Deletes a preset; a built-in is hidden and comes back with the restore command.
#[tauri::command]
pub async fn audio_preset_delete(
    app: AppHandle,
    service: ServiceState<'_>,
    id: String,
) -> Result<(), ServiceError> {
    lock(&service).delete_preset(&id)?;
    tray::sync(&app);
    Ok(())
}

/// Removes the overrides of the built-in presets and brings back the deleted ones; user presets
/// stay. Returns the parameter values (the active built-in is applied again).
#[tauri::command]
pub async fn audio_presets_restore_factory(
    app: AppHandle,
    service: ServiceState<'_>,
) -> Result<ParamValues, ServiceError> {
    let values = lock(&service).restore_factory_presets()?;
    tray::sync(&app);
    audio::emit_params(&app, &values);
    Ok(values)
}

/// Asks the user where to save the preset and writes it there. Returns the path, or `null` when
/// the dialog was cancelled.
#[tauri::command]
pub async fn audio_preset_export(
    app: AppHandle,
    window: WebviewWindow,
    service: ServiceState<'_>,
    id: String,
) -> Result<Option<String>, ServiceError> {
    let locale = lock(&service).tray_summary().locale;
    let suggested = suggested_file_name(&id);
    let chosen = dialog(&app, &window, locale)
        .set_file_name(&suggested)
        .blocking_save_file();
    let Some(chosen) = chosen else {
        return Ok(None);
    };
    let path = with_preset_extension(into_path(chosen)?);
    lock(&service).export_preset(&id, &path)?;
    Ok(Some(path.display().to_string()))
}

/// Asks the user for a preset file and adds it to the user presets (it is not applied). Returns
/// the new entry, or `null` when the dialog was cancelled.
#[tauri::command]
pub async fn audio_preset_import(
    app: AppHandle,
    window: WebviewWindow,
    service: ServiceState<'_>,
) -> Result<Option<PresetEntry>, ServiceError> {
    let locale = lock(&service).tray_summary().locale;
    let Some(chosen) = dialog(&app, &window, locale).blocking_pick_file() else {
        return Ok(None);
    };
    let entry = lock(&service).import_preset(&into_path(chosen)?)?;
    tray::sync(&app);
    Ok(Some(entry))
}

/// A file dialog restricted to `.fspreset`, labelled in the UI language.
fn dialog(app: &AppHandle, window: &WebviewWindow, locale: &str) -> FileDialogBuilder<tauri::Wry> {
    app.dialog()
        .file()
        .set_parent(window)
        .add_filter(translate(locale, PRESET_FILTER_KEY), &[PRESET_EXTENSION])
}

fn into_path(chosen: tauri_plugin_dialog::FilePath) -> Result<PathBuf, ServiceError> {
    chosen
        .into_path()
        .map_err(|error| ServiceError::SettingsIo {
            action: "use the chosen file",
            reason: error.to_string(),
        })
}

/// `my-voice.fspreset` for `user:my-voice`, `radio.fspreset` for `radio`.
fn suggested_file_name(id: &str) -> String {
    let stem = id.strip_prefix("user:").unwrap_or(id);
    format!("{stem}.{PRESET_EXTENSION}")
}

fn with_preset_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_some() {
        path
    } else {
        path.with_extension(PRESET_EXTENSION)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_names_drop_the_user_prefix() {
        assert_eq!(suggested_file_name("user:my-voice"), "my-voice.fspreset");
        assert_eq!(suggested_file_name("radio"), "radio.fspreset");
    }

    #[test]
    fn the_extension_is_added_only_when_missing() {
        assert_eq!(
            with_preset_extension(PathBuf::from("a")),
            PathBuf::from("a.fspreset")
        );
        assert_eq!(
            with_preset_extension(PathBuf::from("a.json")),
            PathBuf::from("a.json")
        );
    }
}
