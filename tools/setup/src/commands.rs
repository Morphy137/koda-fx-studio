//! Commands the wizard's UI calls. Long jobs run on a blocking thread and report progress through
//! the [`PROGRESS_EVENT`] event.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

use crate::error::SetupError;
use crate::install::{self, InstallRequest, Step};
use crate::install_state::{self, Installed};
use crate::version::{self, Change};
use crate::{disk, log, payload, processes};

pub const PROGRESS_EVENT: &str = "setup://progress";
/// Primary language id of Spanish (`LANG_SPANISH`).
const LANG_SPANISH: u16 = 0x0a;
const PRIMARY_LANGUAGE_MASK: u16 = 0x3ff;

/// Run-wide state: one job at a time, and the cancel request of the running install.
#[derive(Default)]
pub struct SetupState {
    busy: AtomicBool,
    cancel: Arc<AtomicBool>,
}

/// Holds the busy flag for the duration of a job.
struct BusyGuard<'a>(&'a AtomicBool);

impl<'a> BusyGuard<'a> {
    fn take(flag: &'a AtomicBool) -> Result<Self, SetupError> {
        flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| Self(flag))
            .map_err(|_| SetupError::Busy)
    }
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[derive(Serialize)]
pub struct SetupInfo {
    /// Version the setup installs.
    version: String,
    installed: Option<Installed>,
    change: Change,
    default_folder: PathBuf,
    /// "es" or "en", from the Windows display language.
    language: &'static str,
    log_path: PathBuf,
    payload_available: bool,
    needed_mb: u64,
}

#[derive(Clone, Serialize)]
struct ProgressPayload {
    step: Step,
    fraction: f64,
}

fn windows_language() -> &'static str {
    // SAFETY: no arguments, returns a LANGID.
    let id = unsafe { GetUserDefaultUILanguage() };
    if id & PRIMARY_LANGUAGE_MASK == LANG_SPANISH {
        "es"
    } else {
        "en"
    }
}

#[tauri::command]
pub fn setup_info() -> SetupInfo {
    let installed = install_state::detect();
    let change = version::change(
        installed
            .as_ref()
            .map(|installed| installed.version.as_deref().unwrap_or("")),
        payload::APP_VERSION,
    );
    SetupInfo {
        version: payload::APP_VERSION.to_owned(),
        installed,
        change,
        default_folder: install_state::default_location(),
        language: windows_language(),
        log_path: log::path(),
        payload_available: payload::available(),
        needed_mb: disk::needed_bytes().div_ceil(1024 * 1024),
    }
}

/// Validates a folder the user typed or picked, without creating anything.
#[tauri::command]
pub fn setup_check_folder(folder: PathBuf) -> Result<(), SetupError> {
    disk::validate(&folder)?;
    disk::check_space(&folder, 0)?;
    disk::check_writable(&folder)
}

/// Opens the folder picker; returns the chosen folder with the product name appended unless it
/// already ends with it (as other installers do, so "D:\Apps" becomes "D:\Apps\Koda FX").
#[tauri::command]
pub async fn setup_pick_folder(app: AppHandle, current: PathBuf) -> Option<PathBuf> {
    let start = current
        .ancestors()
        .find(|path| path.is_dir())
        .map(PathBuf::from);
    let mut dialog = app.dialog().file();
    if let Some(start) = start {
        dialog = dialog.set_directory(start);
    }
    let picked = dialog.blocking_pick_folder()?.into_path().ok()?;
    let ends_with_product = picked
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(install_state::PRODUCT_NAME));
    Some(if ends_with_product {
        picked
    } else {
        picked.join(install_state::PRODUCT_NAME)
    })
}

/// True while the installed Koda FX (in `folder`) runs.
#[tauri::command]
pub fn setup_app_running(folder: PathBuf) -> bool {
    !processes::running(&folder.join(install_state::MAIN_BINARY)).is_empty()
}

/// Closes the running Koda FX: gracefully, or by force when `force`. Returns true once it is
/// closed.
#[tauri::command]
pub async fn setup_close_app(folder: PathBuf, force: bool) -> bool {
    let exe = folder.join(install_state::MAIN_BINARY);
    tauri::async_runtime::spawn_blocking(move || {
        if force {
            processes::terminate(&exe)
        } else {
            processes::quit_gracefully(&exe)
        }
    })
    .await
    .unwrap_or(false)
}

fn emitter(app: &AppHandle) -> impl Fn(Step, f64) + Sync + use<> {
    let app = app.clone();
    move |step, fraction| {
        let _ = app.emit(PROGRESS_EVENT, ProgressPayload { step, fraction });
    }
}

#[tauri::command]
pub async fn setup_install(
    app: AppHandle,
    state: State<'_, SetupState>,
    request: InstallRequest,
) -> Result<(), SetupError> {
    let _busy = BusyGuard::take(&state.busy)?;
    state.cancel.store(false, Ordering::SeqCst);
    let cancel = Arc::clone(&state.cancel);
    let progress = emitter(&app);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let previous = install_state::detect();
        install::install(&request, previous.as_ref(), &cancel, &progress)
    })
    .await
    .unwrap_or(Err(SetupError::VerifyFailed));
    if let Err(error) = &result {
        log::error(format!("install failed: {error}"));
    }
    result
}

/// Asks the running fresh install to stop and roll back.
#[tauri::command]
pub fn setup_cancel(state: State<'_, SetupState>) {
    log::info("cancel requested");
    state.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn setup_uninstall(
    app: AppHandle,
    state: State<'_, SetupState>,
    delete_data: bool,
) -> Result<(), SetupError> {
    let _busy = BusyGuard::take(&state.busy)?;
    let progress = emitter(&app);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let installed = install_state::detect().ok_or(SetupError::NotInstalled)?;
        install::uninstall(&installed, delete_data, &progress)
    })
    .await
    .unwrap_or(Err(SetupError::UninstallFailed { exit_code: -1 }));
    if let Err(error) = &result {
        log::error(format!("uninstall failed: {error}"));
    }
    result
}

/// Starts the installed Koda FX as the signed-in user.
#[tauri::command]
pub fn setup_launch() -> Result<(), SetupError> {
    let installed = install_state::detect().ok_or(SetupError::NotInstalled)?;
    let exe = installed.main_binary();
    processes::launch(&exe).map_err(|error| SetupError::Launch {
        what: exe.display().to_string(),
        reason: error.to_string(),
    })
}

/// Opens the setup log in the default text editor.
#[tauri::command]
pub fn setup_open_log() {
    let path = log::path();
    // SAFETY: valid wide strings that outlive the call.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(path.as_os_str()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

/// Shows the window once the UI painted its first screen (it starts hidden to avoid a flash).
#[tauri::command]
pub fn setup_ready(window: WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
}

/// Closes the setup. The UI asks first when a job is running.
#[tauri::command]
pub fn setup_quit(app: AppHandle) {
    log::info("setup closed");
    payload::cleanup();
    if let Some(window) = app.get_webview_window(crate::WINDOW_LABEL) {
        let _ = window.destroy();
    }
    app.exit(0);
}
