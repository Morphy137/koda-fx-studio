//! The third-party licence texts shipped next to the application.

use tauri::path::BaseDirectory;
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

/// Written by `scripts/generate-licences.mjs` and bundled by `tauri.licences.conf.json`.
const LICENCES_FILE: &str = "THIRD-PARTY-LICENSES.txt";

/// Opens the licence file in the default text editor. Fails in builds made without the build
/// scripts (such as `tauri dev`), which do not bundle it.
#[tauri::command(async)]
pub fn licences_open(app: AppHandle) -> Result<(), String> {
    let path = app
        .path()
        .resolve(LICENCES_FILE, BaseDirectory::Resource)
        .map_err(|error| error.to_string())?;
    if !path.is_file() {
        return Err("the licence file is not part of this build".to_owned());
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|error| error.to_string())
}
