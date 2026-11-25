//! Package identity: what changes when Koda FX runs from its MSIX package (Microsoft Store build)
//! instead of the per-user installer.
//!
//! A packaged process differs in three ways that matter here:
//! - New files it writes under `%APPDATA%` / `%LOCALAPPDATA%` are redirected to a private,
//!   per-package location that only the package's own processes see. Folders that other programs
//!   must open (File Explorer for the logs, VB-Audio's elevated installer for the extracted pack)
//!   therefore live in the package's own data folders, which are real paths.
//! - Starting with Windows is the manifest's `windows.startupTask` extension, enabled at run time
//!   through `Windows.ApplicationModel.StartupTask`, not a `Run` registry value (a packaged
//!   process's `HKCU` writes are private too, so Windows would never read it).
//! - A launch by that startup task carries no command-line argument; it is told apart by the
//!   activation kind.
//!
//! The decisions are pure functions; the operating system calls live in [`os`].

use std::path::PathBuf;

/// `TaskId` of the `desktop:StartupTask` in the package manifest. Keep in sync with
/// `packaging/msix/AppxManifest.xml`.
pub const STARTUP_TASK_ID: &str = "KodaFXStartup";

/// Folder name for logs inside the package's local data folder.
const LOG_DIR_NAME: &str = "logs";

/// State of the startup task, as Windows reports it (`StartupTaskState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupTaskState {
    Disabled,
    /// Turned off by the user in Task Manager or Settings; only the user can turn it back on.
    DisabledByUser,
    Enabled,
    /// Turned off by group policy, or startup tasks are not supported on this device.
    DisabledByPolicy,
    EnabledByPolicy,
}

impl StartupTaskState {
    /// Maps the raw `StartupTaskState` value; unknown values are treated as plain `Disabled`.
    pub fn from_raw(value: i32) -> Self {
        match value {
            1 => Self::DisabledByUser,
            2 => Self::Enabled,
            3 => Self::DisabledByPolicy,
            4 => Self::EnabledByPolicy,
            _ => Self::Disabled,
        }
    }

    pub fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled | Self::EnabledByPolicy)
    }
}

/// What to do to the startup task so it matches the "start with Windows" switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupTaskAction {
    /// Already as wanted.
    Nothing,
    RequestEnable,
    Disable,
    /// Windows does not let the app change it; the user (or the administrator) must.
    Blocked(StartupTaskState),
}

/// The action that brings a task in `state` to `enabled`.
pub fn startup_task_action(state: StartupTaskState, enabled: bool) -> StartupTaskAction {
    use StartupTaskState as S;
    match (state, enabled) {
        (S::Enabled | S::EnabledByPolicy, true) => StartupTaskAction::Nothing,
        (S::Disabled | S::DisabledByUser | S::DisabledByPolicy, false) => {
            StartupTaskAction::Nothing
        }
        (S::Disabled, true) => StartupTaskAction::RequestEnable,
        (S::Enabled, false) => StartupTaskAction::Disable,
        (blocked @ (S::DisabledByUser | S::DisabledByPolicy | S::EnabledByPolicy), _) => {
            StartupTaskAction::Blocked(blocked)
        }
    }
}

/// Why the startup task could not be brought in line with the switch.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StartupTaskError {
    #[error(
        "start with Windows was turned off for Koda FX in Task Manager or Settings; turn it back on there"
    )]
    DisabledByUser,
    #[error("start with Windows is managed by a policy on this device")]
    ManagedByPolicy,
    #[error("the startup task could not be changed: {0}")]
    Os(String),
}

/// The error a blocked task reports to the user.
pub fn blocked_error(state: StartupTaskState) -> StartupTaskError {
    match state {
        StartupTaskState::DisabledByUser => StartupTaskError::DisabledByUser,
        _ => StartupTaskError::ManagedByPolicy,
    }
}

/// Where the logs go: the package's local data folder when packaged (a real path File Explorer
/// can open), else `%LOCALAPPDATA%\<app_dir>\logs`.
pub fn log_dir(
    package_local_dir: Option<PathBuf>,
    local_app_data: Option<PathBuf>,
    app_dir: &str,
) -> Option<PathBuf> {
    match package_local_dir {
        Some(dir) => Some(dir.join(LOG_DIR_NAME)),
        None => local_app_data.map(|base| base.join(app_dir).join(LOG_DIR_NAME)),
    }
}

/// `true` when this process runs with package identity (installed from the MSIX package).
pub fn has_package_identity() -> bool {
    os::has_package_identity()
}

/// The package's local data folder (`%LOCALAPPDATA%\Packages\<family>\LocalState`), when packaged.
pub fn package_local_dir() -> Option<PathBuf> {
    has_package_identity().then(os::local_folder).flatten()
}

/// The package's temporary folder (`%LOCALAPPDATA%\Packages\<family>\AC\Temp`), when packaged.
pub fn package_temp_dir() -> Option<PathBuf> {
    has_package_identity().then(os::temporary_folder).flatten()
}

/// Logs folder for this process (see [`log_dir`]).
pub fn current_log_dir(app_dir: &str) -> Option<PathBuf> {
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    log_dir(package_local_dir(), local_app_data, app_dir)
}

/// `true` when Windows started this packaged process through its startup task (sign-in).
/// The activation is read once and remembered: Windows hands it out on the first call only.
pub fn launched_by_startup_task() -> bool {
    static LAUNCHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LAUNCHED.get_or_init(|| has_package_identity() && os::activated_by_startup_task())
}

/// Brings the startup task in line with the "start with Windows" switch.
pub fn set_startup_task(enabled: bool) -> Result<(), StartupTaskError> {
    let state = os::startup_task_state().map_err(StartupTaskError::Os)?;
    match startup_task_action(state, enabled) {
        StartupTaskAction::Nothing => Ok(()),
        StartupTaskAction::Blocked(state) => Err(blocked_error(state)),
        StartupTaskAction::Disable => os::disable_startup_task().map_err(StartupTaskError::Os),
        StartupTaskAction::RequestEnable => {
            let after = os::request_enable_startup_task().map_err(StartupTaskError::Os)?;
            if after.is_enabled() {
                Ok(())
            } else {
                Err(blocked_error(after))
            }
        }
    }
}

#[cfg(windows)]
mod os {
    use std::path::PathBuf;
    use std::sync::OnceLock;

    use windows::ApplicationModel::Activation::ActivationKind;
    use windows::ApplicationModel::{AppInstance, StartupTask};
    use windows::Storage::{ApplicationData, StorageFolder};
    use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
    use windows::core::HSTRING;

    use super::{STARTUP_TASK_ID, StartupTaskState};

    pub fn has_package_identity() -> bool {
        static PACKAGED: OnceLock<bool> = OnceLock::new();
        *PACKAGED.get_or_init(|| {
            let mut length = 0u32;
            // SAFETY: a null buffer with length 0 only asks for the required length.
            let result = unsafe { GetCurrentPackageFullName(&mut length, None) };
            // Without identity the call fails with APPMODEL_ERROR_NO_PACKAGE instead.
            result == ERROR_INSUFFICIENT_BUFFER
        })
    }

    /// Runs a WinRT call on a fresh (multithreaded apartment) thread, so blocking on its result
    /// never stalls a single-threaded apartment such as the UI thread.
    fn on_worker<T: Send + 'static>(
        call: impl FnOnce() -> windows::core::Result<T> + Send + 'static,
    ) -> Result<T, String> {
        std::thread::spawn(call)
            .join()
            .map_err(|_| "the WinRT call panicked".to_owned())?
            .map_err(|error| error.message())
    }

    fn folder_path(folder: windows::core::Result<StorageFolder>) -> windows::core::Result<PathBuf> {
        Ok(PathBuf::from(folder?.Path()?.to_os_string()))
    }

    pub fn local_folder() -> Option<PathBuf> {
        on_worker(|| folder_path(ApplicationData::Current()?.LocalFolder())).ok()
    }

    pub fn temporary_folder() -> Option<PathBuf> {
        on_worker(|| folder_path(ApplicationData::Current()?.TemporaryFolder())).ok()
    }

    pub fn activated_by_startup_task() -> bool {
        on_worker(|| {
            Ok(AppInstance::GetActivatedEventArgs()?.Kind()? == ActivationKind::StartupTask)
        })
        .unwrap_or(false)
    }

    fn task() -> windows::core::Result<StartupTask> {
        StartupTask::GetAsync(&HSTRING::from(STARTUP_TASK_ID))?.join()
    }

    pub fn startup_task_state() -> Result<StartupTaskState, String> {
        on_worker(|| Ok(StartupTaskState::from_raw(task()?.State()?.0)))
    }

    pub fn request_enable_startup_task() -> Result<StartupTaskState, String> {
        on_worker(|| {
            Ok(StartupTaskState::from_raw(
                task()?.RequestEnableAsync()?.join()?.0,
            ))
        })
    }

    pub fn disable_startup_task() -> Result<(), String> {
        on_worker(|| task()?.Disable())
    }
}

#[cfg(not(windows))]
mod os {
    use std::path::PathBuf;

    use super::StartupTaskState;

    pub fn has_package_identity() -> bool {
        false
    }

    pub fn local_folder() -> Option<PathBuf> {
        None
    }

    pub fn temporary_folder() -> Option<PathBuf> {
        None
    }

    pub fn activated_by_startup_task() -> bool {
        false
    }

    pub fn startup_task_state() -> Result<StartupTaskState, String> {
        Err("startup tasks are only available on Windows".into())
    }

    pub fn request_enable_startup_task() -> Result<StartupTaskState, String> {
        startup_task_state()
    }

    pub fn disable_startup_task() -> Result<(), String> {
        startup_task_state().map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use StartupTaskState as S;

    #[test]
    fn raw_states_map_to_windows_values() {
        assert_eq!(S::from_raw(0), S::Disabled);
        assert_eq!(S::from_raw(1), S::DisabledByUser);
        assert_eq!(S::from_raw(2), S::Enabled);
        assert_eq!(S::from_raw(3), S::DisabledByPolicy);
        assert_eq!(S::from_raw(4), S::EnabledByPolicy);
        assert_eq!(S::from_raw(99), S::Disabled);
    }

    #[test]
    fn a_task_already_as_wanted_is_left_alone() {
        assert_eq!(
            startup_task_action(S::Enabled, true),
            StartupTaskAction::Nothing
        );
        assert_eq!(
            startup_task_action(S::EnabledByPolicy, true),
            StartupTaskAction::Nothing
        );
        assert_eq!(
            startup_task_action(S::Disabled, false),
            StartupTaskAction::Nothing
        );
        assert_eq!(
            startup_task_action(S::DisabledByUser, false),
            StartupTaskAction::Nothing
        );
        assert_eq!(
            startup_task_action(S::DisabledByPolicy, false),
            StartupTaskAction::Nothing
        );
    }

    #[test]
    fn the_app_enables_or_disables_only_what_it_may_change() {
        assert_eq!(
            startup_task_action(S::Disabled, true),
            StartupTaskAction::RequestEnable
        );
        assert_eq!(
            startup_task_action(S::Enabled, false),
            StartupTaskAction::Disable
        );
    }

    #[test]
    fn user_and_policy_choices_are_never_overridden() {
        assert_eq!(
            startup_task_action(S::DisabledByUser, true),
            StartupTaskAction::Blocked(S::DisabledByUser)
        );
        assert_eq!(
            startup_task_action(S::DisabledByPolicy, true),
            StartupTaskAction::Blocked(S::DisabledByPolicy)
        );
        assert_eq!(
            startup_task_action(S::EnabledByPolicy, false),
            StartupTaskAction::Blocked(S::EnabledByPolicy)
        );
        assert_eq!(
            blocked_error(S::DisabledByUser),
            StartupTaskError::DisabledByUser
        );
        assert_eq!(
            blocked_error(S::EnabledByPolicy),
            StartupTaskError::ManagedByPolicy
        );
    }

    #[test]
    fn logs_go_to_the_package_folder_when_packaged() {
        let package = PathBuf::from(r"C:\Users\u\AppData\Local\Packages\Koda_x\LocalState");
        let local = PathBuf::from(r"C:\Users\u\AppData\Local");
        assert_eq!(
            log_dir(Some(package.clone()), Some(local.clone()), "KodaFX"),
            Some(package.join("logs"))
        );
        assert_eq!(
            log_dir(None, Some(local.clone()), "KodaFX"),
            Some(local.join("KodaFX").join("logs"))
        );
        assert_eq!(log_dir(None, None, "KodaFX"), None);
    }

    #[test]
    fn a_test_process_has_no_package_identity() {
        assert!(!has_package_identity());
        assert!(package_local_dir().is_none());
        assert!(package_temp_dir().is_none());
        assert!(!launched_by_startup_task());
    }
}
