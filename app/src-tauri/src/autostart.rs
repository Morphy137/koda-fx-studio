//! Starting with Windows: the `Run` registry entry managed by `tauri-plugin-autostart` for the
//! installer build, the package's startup task for the Microsoft Store (MSIX) build.
//!
//! The persisted `launch_at_login` switch is the source of truth; the entry follows it.
//! The registry entry launches the executable with [`AUTOSTART_ARG`]; the startup task passes no
//! argument, so its launches are recognised by their activation kind. Either keeps the window in
//! the tray.

use fs_core_service::ServiceError;
use fs_core_service::packaging;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Runtime};
use tauri_plugin_autostart::ManagerExt;

/// Argument the registry entry passes: the launch came from signing in to Windows.
pub const AUTOSTART_ARG: &str = "--autostart";

/// Name of the `HKCU\...\Run` value. The NSIS uninstaller deletes the value named after the
/// product name, so both must match or the entry is left behind after uninstalling.
pub const RUN_ENTRY_NAME: &str = "Koda FX";

/// The plugin, configured to pass [`AUTOSTART_ARG`] under [`RUN_ENTRY_NAME`].
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri_plugin_autostart::Builder::new()
        .arg(AUTOSTART_ARG)
        .app_name(RUN_ENTRY_NAME)
        .build()
}

/// True when `args` (a process command line) is a launch from signing in to Windows.
pub fn is_autostart_launch<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|arg| arg.as_ref() == AUTOSTART_ARG)
}

/// True when this process was started by signing in to Windows: the registry entry's argument,
/// or the startup task of the packaged build.
pub fn launched_at_login() -> bool {
    is_autostart_launch(std::env::args()) || packaging::launched_by_startup_task()
}

/// Brings the start with Windows entry in line with `enabled`: the startup task when packaged
/// (a `Run` value written from the package would be private to it and never read by Windows),
/// else the registry entry.
pub fn apply(app: &AppHandle, enabled: bool) -> Result<(), ServiceError> {
    if packaging::has_package_identity() {
        return packaging::set_startup_task(enabled).map_err(|error| ServiceError::SettingsIo {
            action: "update the start with Windows task",
            reason: error.to_string(),
        });
    }
    apply_registry(app, enabled)
}

/// Creates or removes the registry entry. Enabling always rewrites it, so the entry follows the
/// executable if it moved (a reinstall to another folder).
fn apply_registry(app: &AppHandle, enabled: bool) -> Result<(), ServiceError> {
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else if manager.is_enabled().unwrap_or(true) {
        manager.disable()
    } else {
        Ok(())
    };
    result.map_err(|error| ServiceError::SettingsIo {
        action: "update the start with Windows entry",
        reason: error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_entry_name_matches_the_product_name_the_uninstaller_removes() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["productName"], RUN_ENTRY_NAME);
    }

    #[test]
    fn only_the_autostart_argument_marks_an_autostart_launch() {
        assert!(is_autostart_launch(["koda-fx.exe", AUTOSTART_ARG]));
        assert!(!is_autostart_launch(["koda-fx.exe"]));
        assert!(!is_autostart_launch(["koda-fx.exe", "--autostart=no"]));
    }
}
