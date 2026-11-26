//! First-run commands: the components check, the guided VB-Cable install and the restart that
//! may follow. The installer runs elevated and blocks until it exits, so it runs on a blocking
//! worker without the service lock; only the short state updates take the lock.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use fs_core_service::first_run::{
    self, ComponentReport, FirstRunPatch, FirstRunState, FirstRunStatus, InstallResult,
    PackCandidate, system,
};
use fs_core_service::locale::{PACK_FILTER_KEY, translate};
use fs_core_service::{AudioService, ServiceError};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::audio::{ServiceState, lock};
use crate::window::MAIN_WINDOW;

/// Endpoints can take a moment to appear after the installer exits.
const REPROBE_ATTEMPTS: u32 = 5;
const REPROBE_INTERVAL: Duration = Duration::from_millis(800);
const PACK_EXTENSIONS: [&str; 2] = ["zip", "exe"];

fn task_failed(error: impl ToString) -> ServiceError {
    ServiceError::SettingsIo {
        action: "run the first-run task",
        reason: error.to_string(),
    }
}

/// The progress reconciled with the devices and the driver found now.
#[tauri::command]
pub async fn first_run_status(service: ServiceState<'_>) -> Result<FirstRunStatus, ServiceError> {
    let report = tauri::async_runtime::spawn_blocking(first_run::probe_components)
        .await
        .map_err(task_failed)??;
    lock(&service).first_run_status(report, system::boot_time_unix())
}

#[tauri::command]
pub async fn first_run_update(
    service: ServiceState<'_>,
    patch: FirstRunPatch,
) -> Result<FirstRunState, ServiceError> {
    lock(&service).update_first_run(patch)
}

/// "Run setup again" from the settings.
#[tauri::command]
pub async fn first_run_restart_setup(
    service: ServiceState<'_>,
) -> Result<FirstRunState, ServiceError> {
    lock(&service).first_run_restart_setup()
}

/// Opens VB-Audio's official download page in the user's browser.
#[tauri::command]
pub async fn first_run_open_download_page(app: AppHandle) -> Result<(), ServiceError> {
    app.opener()
        .open_url(system::DOWNLOAD_PAGE_URL, None::<&str>)
        .map_err(|error| ServiceError::from(system::SetupError::LaunchFailed(error.to_string())))
}

/// The newest driver pack in the Downloads folder, if any.
#[tauri::command]
pub async fn first_run_find_pack(app: AppHandle) -> Option<PackCandidate> {
    let downloads = app.path().download_dir().ok()?;
    system::newest_pack(system::find_driver_packs(&downloads))
}

fn picked_path(path: tauri_plugin_dialog::FilePath) -> Result<String, ServiceError> {
    path.into_path()
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(task_failed)
}

/// Lets the user point at the pack (zip or installer), or at an extracted folder when `folder`.
#[tauri::command]
pub async fn first_run_pick_pack(
    app: AppHandle,
    window: WebviewWindow,
    service: ServiceState<'_>,
    folder: bool,
) -> Result<Option<String>, ServiceError> {
    let locale = lock(&service).tray_summary().locale;
    let dialog = app.dialog().file().set_parent(&window);
    let chosen = if folder {
        dialog.blocking_pick_folder()
    } else {
        dialog
            .add_filter(translate(locale, PACK_FILTER_KEY), &PACK_EXTENSIONS)
            .blocking_pick_file()
    };
    chosen.map(picked_path).transpose()
}

fn reprobe_until_settled() -> Result<ComponentReport, ServiceError> {
    let mut report = first_run::probe_components()?;
    for _ in 1..REPROBE_ATTEMPTS {
        if report.cable == first_run::CableAvailability::Ready {
            break;
        }
        thread::sleep(REPROBE_INTERVAL);
        report = first_run::probe_components()?;
    }
    Ok(report)
}

fn install_blocking(app: &AppHandle, source: &Path) -> Result<InstallResult, ServiceError> {
    // A private copy, held until the installer exits and removed when it goes out of scope.
    let installer = system::verify_installer(system::prepare_installer(source)?)?;
    let cable_before = first_run::probe_components()?.cable;
    let service = app.state::<std::sync::Mutex<AudioService>>();
    lock(&service).first_run_setup_launched()?;
    let owner = app
        .get_webview_window(MAIN_WINDOW)
        .and_then(|window| window.hwnd().ok())
        .map(|hwnd| hwnd.0 as isize);
    let outcome = match system::run_elevated(&installer, owner) {
        Ok(outcome) => outcome,
        Err(error) => {
            // Nothing ran: the next check puts the phase back to what is really there.
            let report = first_run::probe_components()?;
            lock(&service).first_run_status(report, system::boot_time_unix())?;
            return Err(error.into());
        }
    };
    tracing::info!(?outcome, "VB-Cable installer finished");
    let report = reprobe_until_settled()?;
    lock(&service).first_run_record_install(
        outcome,
        cable_before,
        &report,
        system::boot_time_unix(),
    )
}

/// Copies the installer from the pack, folder or file given, checks VB-Audio's signature and
/// runs that copy elevated; resolves once it exits and the endpoints were checked again.
#[tauri::command]
pub async fn first_run_install(
    app: AppHandle,
    path: String,
) -> Result<InstallResult, ServiceError> {
    tauri::async_runtime::spawn_blocking(move || install_blocking(&app, &PathBuf::from(path)))
        .await
        .map_err(task_failed)?
}

/// Saves everything and restarts Windows.
#[tauri::command]
pub async fn first_run_restart_windows(service: ServiceState<'_>) -> Result<(), ServiceError> {
    lock(&service).flush()?;
    system::restart_windows()?;
    Ok(())
}
