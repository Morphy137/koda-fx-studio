//! The install and uninstall jobs: they drive the Tauri NSIS installer and uninstaller silently
//! and do the few things those cannot be told from the command line.
//!
//! NSIS flags used: `/S` (silent) and `/D=<folder>` (install folder; must be last and unquoted).
//! `/NS` is not used because it skips the Start menu shortcut too: the desktop shortcut is
//! removed afterwards when it is not wanted. The uninstaller runs in place (`_?=<folder>`) so the
//! setup can wait for it; it then cannot delete itself, so the setup does.

use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::error::SetupError;
use crate::install_state::{self, BUNDLE_ID, Installed, MAIN_BINARY, PRODUCT_NAME, UNINSTALLER};
use crate::{disk, log, payload, processes};

/// Hand-off file the app consumes on its next launch. Keep in sync with the app
/// (`installer_handoff::HANDOFF_FILE_NAME`).
pub const HANDOFF_FILE_NAME: &str = "setup-handoff.json";
/// The app's data folder inside `%APPDATA%`.
const DATA_DIR_NAME: &str = "KodaFX";
/// The data folder's name before the rename; the uninstaller removes it too.
const LEGACY_DATA_DIR_NAME: &str = "FifineStudio";

const POLL_INTERVAL: Duration = Duration::from_millis(100);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const UNINSTALL_TIMEOUT: Duration = Duration::from_secs(3 * 60);
/// Time constant of the progress estimate when the executable's size is unknown.
const PROGRESS_TIME_CONSTANT: f64 = 2.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Prepare,
    Unpack,
    Copy,
    Shortcuts,
    Finish,
    Remove,
    Cleanup,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InstallRequest {
    pub folder: PathBuf,
    pub desktop_shortcut: bool,
    /// The start with Windows choice, `None` to leave the app's setting alone (updates).
    pub launch_at_login: Option<bool>,
}

/// Progress callback: the step and the overall fraction (0..=1).
pub type Progress<'a> = &'a (dyn Fn(Step, f64) + Sync);

/// The NSIS command line for a silent install into `folder`. `/D=` is passed raw: NSIS reads
/// the rest of the command line after it as the path and does not accept quotes.
pub fn install_args(folder: &Path) -> (Vec<&'static str>, OsString) {
    let mut raw = OsString::from("/D=");
    raw.push(folder.as_os_str());
    (vec!["/S"], raw)
}

/// The uninstaller command line: silent and in place.
pub fn uninstall_args(folder: &Path) -> (Vec<&'static str>, OsString) {
    let mut raw = OsString::from("_?=");
    raw.push(folder.as_os_str());
    (vec!["/S"], raw)
}

/// Whether the desktop shortcut should exist after the job: the user's choice on a fresh
/// install, what was there before on an update or repair.
pub fn keep_desktop_shortcut(fresh: bool, wanted: bool, existed_before: bool) -> bool {
    if fresh { wanted } else { existed_before }
}

fn desktop_shortcut() -> Option<PathBuf> {
    dirs::desktop_dir().map(|dir| dir.join(format!("{PRODUCT_NAME}.lnk")))
}

fn handoff_json(launch_at_login: bool) -> String {
    serde_json::json!({ "launch_at_login": launch_at_login }).to_string()
}

fn data_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join(DATA_DIR_NAME))
}

fn spawn(program: &Path, args: &[&str], raw: &OsString) -> Result<Child, SetupError> {
    let mut command = Command::new(program);
    command.args(args);
    command.raw_arg(raw);
    command.spawn().map_err(|error| SetupError::Launch {
        what: program.display().to_string(),
        reason: error.to_string(),
    })
}

/// Waits for `child`, calling `tick` between polls. `tick` returning true kills it.
fn wait(
    child: &mut Child,
    timeout: Duration,
    mut tick: impl FnMut() -> bool,
) -> Result<i32, SetupError> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code().unwrap_or(-1)),
            Ok(None) => {}
            Err(error) => {
                log::error(format!("lost track of the installer: {error}"));
                return Ok(-1);
            }
        }
        if tick() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(SetupError::Cancelled);
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(SetupError::Timeout);
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// Estimated fraction of the copy: the new executable's size against the expected size, or a
/// time-based curve when the size is unknown.
fn copy_fraction(exe: &Path, started_wall: SystemTime, elapsed: Duration) -> f64 {
    let expected = payload::app_exe_size();
    if expected > 0
        && let Ok(meta) = std::fs::metadata(exe)
        && meta.modified().is_ok_and(|time| time >= started_wall)
    {
        return (meta.len() as f64 / expected as f64).min(1.0);
    }
    if expected > 0 {
        return 0.0;
    }
    1.0 - (-elapsed.as_secs_f64() / PROGRESS_TIME_CONSTANT).exp()
}

/// Installs (fresh), updates or repairs Koda FX into `request.folder`.
pub fn install(
    request: &InstallRequest,
    previous: Option<&Installed>,
    cancel: &Arc<AtomicBool>,
    progress: Progress,
) -> Result<(), SetupError> {
    if !payload::available() {
        return Err(SetupError::NoPayload);
    }
    let fresh = previous.is_none();
    let folder = &request.folder;
    log::info(format!(
        "install: folder={} fresh={fresh} desktop_shortcut={} launch_at_login={:?} version={}",
        folder.display(),
        request.desktop_shortcut,
        request.launch_at_login,
        payload::APP_VERSION
    ));

    progress(Step::Prepare, 0.02);
    disk::validate(folder)?;
    let exe = folder.join(MAIN_BINARY);
    let used = std::fs::metadata(&exe).map_or(0, |meta| meta.len());
    disk::check_space(folder, used)?;
    disk::check_writable(folder)?;
    if !processes::running(&exe).is_empty() {
        return Err(SetupError::AppRunning);
    }
    let shortcut = desktop_shortcut();
    let shortcut_existed = shortcut.as_deref().is_some_and(Path::exists);
    let folder_existed = folder.exists();

    progress(Step::Unpack, 0.08);
    let installer = payload::extract().map_err(|error| SetupError::Extract {
        reason: error.to_string(),
    })?;

    progress(Step::Copy, 0.12);
    let (args, raw) = install_args(folder);
    let started = Instant::now();
    let started_wall = SystemTime::now();
    let mut child = spawn(&installer, &args, &raw)?;
    let outcome = wait(&mut child, INSTALL_TIMEOUT, || {
        let fraction = copy_fraction(&exe, started_wall, started.elapsed());
        progress(Step::Copy, 0.12 + 0.7 * fraction);
        // Only a fresh install can be rolled back cleanly; an update runs to the end.
        fresh && cancel.load(Ordering::SeqCst)
    });
    let exit_code = match outcome {
        Ok(code) => code,
        Err(SetupError::Cancelled) => {
            log::warn("install cancelled by the user: rolling back");
            progress(Step::Cleanup, 0.5);
            roll_back(folder, folder_existed);
            payload::cleanup();
            return Err(SetupError::Cancelled);
        }
        Err(error) => {
            log::error(format!("install: {error}"));
            payload::cleanup();
            return Err(error);
        }
    };
    payload::cleanup();
    log::info(format!("installer exit code {exit_code}"));
    if exit_code != 0 {
        return Err(SetupError::InstallerFailed { exit_code });
    }

    progress(Step::Shortcuts, 0.88);
    if let Some(shortcut) = &shortcut
        && !keep_desktop_shortcut(fresh, request.desktop_shortcut, shortcut_existed)
        && shortcut.exists()
    {
        match std::fs::remove_file(shortcut) {
            Ok(()) => log::info("removed the desktop shortcut (not wanted)"),
            Err(error) => log::warn(format!("could not remove the desktop shortcut: {error}")),
        }
    }

    progress(Step::Finish, 0.95);
    if let Some(enabled) = request.launch_at_login {
        write_handoff(enabled);
    }
    let installed = install_state::detect().ok_or(SetupError::VerifyFailed)?;
    if installed.version.as_deref() != Some(payload::APP_VERSION) {
        log::error(format!(
            "verify: expected version {}, found {:?}",
            payload::APP_VERSION,
            installed.version
        ));
        return Err(SetupError::VerifyFailed);
    }
    progress(Step::Finish, 1.0);
    log::info(format!(
        "install finished: {} {}",
        installed.location.display(),
        payload::APP_VERSION
    ));
    Ok(())
}

fn write_handoff(launch_at_login: bool) {
    let Some(dir) = data_dir() else {
        log::warn("no roaming folder: the start with Windows choice is not handed off");
        return;
    };
    let result = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(HANDOFF_FILE_NAME), handoff_json(launch_at_login)));
    match result {
        Ok(()) => log::info(format!(
            "handed off launch_at_login={launch_at_login} to the app"
        )),
        Err(error) => log::warn(format!("could not write the hand-off file: {error}")),
    }
}

/// Undoes a cancelled fresh install: the uninstaller if it was already written (it also removes
/// the registry entries and shortcuts written after it), else the copied executable.
fn roll_back(folder: &Path, folder_existed: bool) {
    let uninstaller = folder.join(UNINSTALLER);
    if uninstaller.is_file() {
        let (args, raw) = uninstall_args(folder);
        match spawn(&uninstaller, &args, &raw)
            .and_then(|mut child| wait(&mut child, UNINSTALL_TIMEOUT, || false))
        {
            Ok(code) => log::info(format!("rollback uninstaller exit code {code}")),
            Err(error) => log::error(format!("rollback uninstaller: {error}")),
        }
    }
    remove_leftovers(folder);
    if !folder_existed {
        let _ = std::fs::remove_dir(folder);
    }
    log::info(format!("rollback done; folder left: {}", folder.exists()));
}

/// Deletes the files the setup knows about and the folder if that leaves it empty. Never
/// deletes anything else a user may have put in a folder they chose.
fn remove_leftovers(folder: &Path) {
    for name in [MAIN_BINARY, UNINSTALLER] {
        let path = folder.join(name);
        if path.exists()
            && let Err(error) = std::fs::remove_file(&path)
        {
            log::warn(format!("could not delete {}: {error}", path.display()));
        }
    }
    let _ = std::fs::remove_dir(folder);
}

/// Folders Tauri's "delete app data" removes, plus the app's own data folders (see
/// `app/src-tauri/installer/hooks.nsh`).
fn data_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(roaming) = dirs::config_dir() {
        folders.push(roaming.join(DATA_DIR_NAME));
        folders.push(roaming.join(LEGACY_DATA_DIR_NAME));
        folders.push(roaming.join(BUNDLE_ID));
    }
    if let Some(local) = dirs::data_local_dir() {
        folders.push(local.join(BUNDLE_ID));
    }
    folders
}

/// Uninstalls Koda FX. User data is kept unless `delete_data`.
pub fn uninstall(
    installed: &Installed,
    delete_data: bool,
    progress: Progress,
) -> Result<(), SetupError> {
    let folder = &installed.location;
    log::info(format!(
        "uninstall: folder={} delete_data={delete_data}",
        folder.display()
    ));
    progress(Step::Prepare, 0.05);
    if !processes::running(&installed.main_binary()).is_empty() {
        return Err(SetupError::AppRunning);
    }
    let uninstaller = installed.uninstaller();
    if !uninstaller.is_file() {
        return Err(SetupError::NotInstalled);
    }

    progress(Step::Remove, 0.2);
    let (args, raw) = uninstall_args(folder);
    let started = Instant::now();
    let mut child = spawn(&uninstaller, &args, &raw)?;
    let exit_code = wait(&mut child, UNINSTALL_TIMEOUT, || {
        let fraction = 1.0 - (-started.elapsed().as_secs_f64() / PROGRESS_TIME_CONSTANT).exp();
        progress(Step::Remove, 0.2 + 0.6 * fraction);
        false
    })?;
    log::info(format!("uninstaller exit code {exit_code}"));
    if exit_code != 0 {
        return Err(SetupError::UninstallFailed { exit_code });
    }

    progress(Step::Cleanup, 0.85);
    remove_leftovers(folder);
    if delete_data {
        for dir in data_folders() {
            if dir.exists() {
                match std::fs::remove_dir_all(&dir) {
                    Ok(()) => log::info(format!("deleted {}", dir.display())),
                    Err(error) => log::warn(format!("could not delete {}: {error}", dir.display())),
                }
            }
        }
        install_state::remove_product_key();
    } else {
        // A pending hand-off would otherwise surprise a later reinstall.
        if let Some(dir) = data_dir() {
            let _ = std::fs::remove_file(dir.join(HANDOFF_FILE_NAME));
        }
        log::info("user data kept");
    }
    progress(Step::Finish, 1.0);
    if install_state::detect().is_some() {
        log::error("verify: Koda FX is still listed after uninstalling");
        return Err(SetupError::UninstallFailed { exit_code: 0 });
    }
    log::info("uninstall finished");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_folder_is_passed_raw_and_last() {
        let (args, raw) = install_args(Path::new(r"C:\Users\me\AppData\Local\Koda FX"));
        assert_eq!(args, ["/S"]);
        assert_eq!(raw, OsString::from(r"/D=C:\Users\me\AppData\Local\Koda FX"));
    }

    #[test]
    fn uninstaller_runs_in_place() {
        let (args, raw) = uninstall_args(Path::new(r"C:\Apps\Koda FX"));
        assert_eq!(args, ["/S"]);
        assert_eq!(raw, OsString::from(r"_?=C:\Apps\Koda FX"));
    }

    #[test]
    fn desktop_shortcut_follows_the_choice_only_on_fresh_installs() {
        assert!(keep_desktop_shortcut(true, true, false));
        assert!(!keep_desktop_shortcut(true, false, true));
        assert!(keep_desktop_shortcut(false, false, true));
        assert!(!keep_desktop_shortcut(false, true, false));
    }

    /// Runs the real jobs against the embedded installer on this machine: fresh install, launch
    /// and graceful quit, repair, uninstall keeping the data, and a cancelled fresh install.
    /// Needs a payload: `KODA_SETUP_PAYLOAD=<nsis.exe> cargo test -p koda-fx-setup --release
    /// -- --ignored real_install_cycle`. Requires Koda FX not to be installed.
    #[test]
    #[ignore = "installs and removes Koda FX for the current user"]
    fn real_install_cycle() {
        let no_progress = |_: Step, _: f64| {};
        let cancel = Arc::new(AtomicBool::new(false));
        assert!(payload::available(), "build with KODA_SETUP_PAYLOAD");
        assert!(install_state::detect().is_none(), "uninstall Koda FX first");
        let data_existed = data_dir().is_some_and(|dir| dir.exists());
        let folder = install_state::default_location();
        let request = InstallRequest {
            folder: folder.clone(),
            desktop_shortcut: false,
            launch_at_login: None,
        };

        // Fresh install without a desktop shortcut.
        install(&request, None, &cancel, &no_progress).expect("fresh install");
        let installed = install_state::detect().expect("listed after install");
        assert_eq!(installed.version.as_deref(), Some(payload::APP_VERSION));
        assert!(installed.main_binary().is_file());
        assert!(
            !desktop_shortcut().unwrap().exists(),
            "desktop shortcut removed"
        );
        let start_menu = dirs::data_dir()
            .unwrap()
            .join(r"Microsoft\Windows\Start Menu\Programs\Koda FX.lnk");
        assert!(start_menu.exists(), "start menu shortcut kept");

        // Running app: the install refuses, `--quit` closes it gracefully.
        let exe = installed.main_binary();
        processes::launch(&exe).expect("launch");
        let started = Instant::now();
        while processes::running(&exe).is_empty() && started.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(POLL_INTERVAL);
        }
        assert!(!processes::running(&exe).is_empty(), "app started");
        std::thread::sleep(Duration::from_secs(3));
        assert!(matches!(
            install(&request, Some(&installed), &cancel, &no_progress),
            Err(SetupError::AppRunning)
        ));
        assert!(processes::quit_gracefully(&exe), "app quit on --quit");

        // Repair over the same version.
        install(&request, Some(&installed), &cancel, &no_progress).expect("repair");

        // Uninstall keeping the data.
        uninstall(&installed, false, &no_progress).expect("uninstall");
        assert!(install_state::detect().is_none());
        assert!(!folder.exists(), "install folder removed");
        assert!(!start_menu.exists(), "start menu shortcut removed");
        assert_eq!(
            data_dir().is_some_and(|dir| dir.exists()),
            data_existed,
            "data kept"
        );

        // A fresh install cancelled midway leaves nothing behind.
        let flag = Arc::clone(&cancel);
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            flag.store(true, Ordering::SeqCst);
        });
        let result = install(&request, None, &cancel, &no_progress);
        canceller.join().unwrap();
        match result {
            Err(SetupError::Cancelled) => {
                assert!(install_state::detect().is_none(), "rolled back");
                assert!(!folder.join(MAIN_BINARY).exists(), "files removed");
            }
            // The installer can finish before the cancel lands on a fast disk.
            Ok(()) => {
                let installed = install_state::detect().unwrap();
                uninstall(&installed, false, &no_progress).expect("cleanup uninstall");
            }
            Err(error) => panic!("unexpected error {error}"),
        }
        assert!(install_state::detect().is_none());
    }

    #[test]
    fn handoff_matches_what_the_app_reads() {
        let value: serde_json::Value = serde_json::from_str(&handoff_json(true)).unwrap();
        assert_eq!(value["launch_at_login"], true);
    }
}
