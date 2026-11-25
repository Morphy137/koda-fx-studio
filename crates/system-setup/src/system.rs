//! Operating system calls of the guided install. None of them runs on the audio thread; the
//! elevated launch blocks until the installer exits and must run on a worker thread.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::pack::{self, PackCandidate, PackSource};
use crate::{ElevatedOutcome, SetupError};

/// How deep an extracted pack or a picked folder is searched for the installer.
const MAX_SEARCH_DEPTH: usize = 3;
/// Most directory entries looked at while searching; a picked folder could be huge.
const MAX_SEARCH_ENTRIES: usize = 2_000;

fn unix_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Driver packs in `dir` (not recursive), newest first.
pub fn find_driver_packs(dir: &Path) -> Vec<PackCandidate> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PackCandidate> = entries
        .flatten()
        .filter(|entry| pack::is_driver_pack_name(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            metadata.is_file().then(|| PackCandidate {
                path: entry.path(),
                modified_unix: metadata.modified().map_or(0, unix_secs),
                size: metadata.len(),
            })
        })
        .collect();
    found.sort_by_key(|candidate| std::cmp::Reverse(candidate.modified_unix));
    found
}

/// Every file under `root`, at most [`MAX_SEARCH_DEPTH`] levels down.
fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![(root.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_SEARCH_ENTRIES {
                return files;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth + 1 < MAX_SEARCH_DEPTH {
                pending.push((entry.path(), depth + 1));
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    files
}

/// A new, empty folder for one extraction. A packaged build uses the package's own temporary
/// folder: its writes to the user's `%TEMP%` may be private to the package, and VB-Audio's
/// elevated installer runs outside the package, so it must find its files at a real path.
fn fresh_extract_dir() -> Result<PathBuf, SetupError> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let base = crate::packaging::package_temp_dir().unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("KodaFX-vbcable-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|error| SetupError::ExtractFailed(error.to_string()))?;
    Ok(dir)
}

/// Turns what the user pointed at (or the pack found in Downloads) into the installer to run:
/// a zip is extracted to a fresh temporary folder first.
pub fn prepare_installer(source: &Path) -> Result<PathBuf, SetupError> {
    let metadata = fs::metadata(source).map_err(|_| SetupError::PackNotFound)?;
    let kind = pack::classify_source(source, metadata.is_dir()).ok_or(SetupError::SetupMissing)?;
    match kind {
        PackSource::Setup(path) => Ok(path),
        PackSource::Folder(dir) => {
            pack::find_setup_in(files_under(&dir)).ok_or(SetupError::SetupMissing)
        }
        PackSource::Zip(zip) => {
            if metadata.len() == 0 || metadata.len() > pack::MAX_PACK_BYTES {
                return Err(SetupError::ExtractFailed("unexpected file size".into()));
            }
            let dir = fresh_extract_dir()?;
            imp::extract_zip(&zip, &dir)?;
            pack::find_setup_in(files_under(&dir)).ok_or(SetupError::SetupMissing)
        }
    }
}

/// Whether the VB-Cable driver is installed (its uninstall entry exists), whether or not its
/// endpoints are active yet. Installed without endpoints usually means a restart is pending.
pub fn driver_installed() -> bool {
    imp::driver_installed()
}

/// Whether the VB-Cable device node waits for Windows to restart (`DN_NEED_RESTART` or
/// `CM_PROB_NEED_RESTART`). False when the device is not there at all.
pub fn cable_needs_restart() -> bool {
    imp::cable_devnode_status().is_some_and(pack::devnode_needs_restart)
}

/// When Windows last started, in seconds since the Unix epoch (now minus uptime; drifts by a
/// few seconds, see [`pack::rebooted_since`]).
pub fn boot_time_unix() -> u64 {
    unix_secs(SystemTime::now()).saturating_sub(imp::uptime_secs())
}

/// Checks that the installer carries a valid signature from VB-Audio.
pub fn verify_installer(setup: &Path) -> Result<(), SetupError> {
    imp::verify_installer(setup)
}

/// Runs the installer elevated (the UAC prompt) and waits for it to exit. `owner` is the window
/// handle the prompt belongs to, so it comes to the front.
pub fn run_elevated(setup: &Path, owner: Option<isize>) -> Result<ElevatedOutcome, SetupError> {
    imp::run_elevated(setup, owner)
}

/// Asks Windows to restart now.
pub fn restart_windows() -> Result<(), SetupError> {
    imp::restart_windows()
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_DEVNODE_STATUS_FLAGS, CM_DRP_HARDWAREID, CM_GETIDLIST_FILTER_PRESENT,
        CM_Get_DevNode_Registry_PropertyW, CM_Get_DevNode_Status, CM_Get_Device_ID_List_SizeW,
        CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_PROB, CR_SUCCESS,
        DN_HAS_PROBLEM, DN_NEED_RESTART,
    };
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_SUCCESS, HWND};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, RegCloseKey, RegEnumKeyExW,
        RegOpenKeyExW,
    };
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{
        SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HRESULT, PCWSTR, PWSTR, w};

    use crate::pack::{self, DevNodeStatus};
    use crate::{ElevatedOutcome, SetupError};

    /// Keeps helper tools (tar, PowerShell, shutdown) from flashing a console window.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const UNINSTALL_KEY: PCWSTR = w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall");
    /// Longest registry key name, plus the terminator.
    const MAX_KEY_NAME: usize = 256;
    /// Environment variable that carries the installer's path to PowerShell, so the path is
    /// never parsed as part of the command.
    const VERIFY_PATH_VAR: &str = "KODA_FX_VERIFY_PATH";
    const VERIFY_SCRIPT: &str = "$s = Get-AuthenticodeSignature -LiteralPath $env:KODA_FX_VERIFY_PATH; \
         Write-Output (\"{0}|{1}\" -f $s.Status, $s.SignerCertificate.Subject)";
    const VALID_SIGNATURE: &str = "Valid";

    fn system32(tool: &str) -> PathBuf {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(root).join("System32").join(tool)
    }

    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn uptime_secs() -> u64 {
        // SAFETY: no arguments; reads a counter.
        unsafe { GetTickCount64() / 1000 }
    }

    pub fn driver_installed() -> bool {
        let mut key = HKEY::default();
        // SAFETY: `key` receives an open handle on success and is closed below.
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                UNINSTALL_KEY,
                None,
                KEY_READ | KEY_WOW64_64KEY,
                &mut key,
            )
        };
        if opened != ERROR_SUCCESS {
            return false;
        }
        let mut found = false;
        let mut name = [0u16; MAX_KEY_NAME];
        for index in 0.. {
            let mut len = name.len() as u32;
            // SAFETY: `name` holds `len` UTF-16 units; the key handle is open.
            let status = unsafe {
                RegEnumKeyExW(
                    key,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if status != ERROR_SUCCESS {
                break;
            }
            let text = String::from_utf16_lossy(&name[..len as usize]);
            if pack::is_cable_uninstall_key(&text) {
                found = true;
                break;
            }
        }
        // SAFETY: closes the handle opened above.
        unsafe {
            let _ = RegCloseKey(key);
        }
        found
    }

    /// Splits a `REG_MULTI_SZ` / device ID list buffer into its strings.
    fn multi_sz(buffer: &[u16]) -> Vec<String> {
        buffer
            .split(|unit| *unit == 0)
            .filter(|part| !part.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }

    fn hardware_ids(devinst: u32) -> Vec<String> {
        let mut len = 0u32;
        // SAFETY: a size query with no buffer.
        unsafe {
            let _ = CM_Get_DevNode_Registry_PropertyW(
                devinst,
                CM_DRP_HARDWAREID,
                None,
                None,
                &mut len,
                0,
            );
        }
        if len == 0 {
            return Vec::new();
        }
        let mut buffer = vec![0u16; (len as usize).div_ceil(2)];
        // SAFETY: `buffer` holds `len` bytes.
        let result = unsafe {
            CM_Get_DevNode_Registry_PropertyW(
                devinst,
                CM_DRP_HARDWAREID,
                None,
                Some(buffer.as_mut_ptr().cast()),
                &mut len,
                0,
            )
        };
        if result == CR_SUCCESS {
            multi_sz(&buffer)
        } else {
            Vec::new()
        }
    }

    /// The Plug and Play status of the first present device whose hardware ID is VB-Cable's.
    pub fn cable_devnode_status() -> Option<DevNodeStatus> {
        let mut len = 0u32;
        // SAFETY: a size query; no filter string.
        if unsafe {
            CM_Get_Device_ID_List_SizeW(&mut len, PCWSTR::null(), CM_GETIDLIST_FILTER_PRESENT)
        } != CR_SUCCESS
        {
            return None;
        }
        let mut ids = vec![0u16; len as usize];
        // SAFETY: `ids` holds `len` UTF-16 units, as sized above.
        if unsafe { CM_Get_Device_ID_ListW(PCWSTR::null(), &mut ids, CM_GETIDLIST_FILTER_PRESENT) }
            != CR_SUCCESS
        {
            return None;
        }
        for id in multi_sz(&ids) {
            let wide_id: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
            let mut devinst = 0u32;
            // SAFETY: `wide_id` is NUL-terminated and outlives the call.
            if unsafe {
                CM_Locate_DevNodeW(
                    &mut devinst,
                    PCWSTR(wide_id.as_ptr()),
                    CM_LOCATE_DEVNODE_NORMAL,
                )
            } != CR_SUCCESS
            {
                continue;
            }
            if !hardware_ids(devinst)
                .iter()
                .any(|hw| pack::is_cable_hardware_id(hw))
            {
                continue;
            }
            let mut flags = CM_DEVNODE_STATUS_FLAGS(0);
            let mut problem = CM_PROB(0);
            // SAFETY: both out-pointers are valid locals.
            if unsafe { CM_Get_DevNode_Status(&mut flags, &mut problem, devinst, 0) } != CR_SUCCESS
            {
                continue;
            }
            return Some(DevNodeStatus {
                need_restart_flag: flags.0 & DN_NEED_RESTART.0 != 0,
                problem: (flags.0 & DN_HAS_PROBLEM.0 != 0).then_some(problem.0),
            });
        }
        None
    }

    pub fn extract_zip(zip: &Path, dest: &Path) -> Result<(), SetupError> {
        // Windows' bsdtar reads zip archives and refuses absolute and `..` member paths.
        let output = Command::new(system32("tar.exe"))
            .arg("-xf")
            .arg(zip)
            .arg("-C")
            .arg(dest)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|error| SetupError::ExtractFailed(error.to_string()))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(SetupError::ExtractFailed(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ))
        }
    }

    pub fn verify_installer(setup: &Path) -> Result<(), SetupError> {
        let output = Command::new(system32(r"WindowsPowerShell\v1.0\powershell.exe"))
            .args(["-NoProfile", "-NonInteractive", "-Command", VERIFY_SCRIPT])
            .env(VERIFY_PATH_VAR, setup)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|error| SetupError::UntrustedInstaller(error.to_string()))?;
        let text = String::from_utf8_lossy(&output.stdout);
        let line = text.trim();
        let (status, subject) = line.split_once('|').unwrap_or((line, ""));
        if status == VALID_SIGNATURE && pack::is_trusted_signer(subject) {
            Ok(())
        } else {
            Err(SetupError::UntrustedInstaller(format!(
                "{status} {subject}"
            )))
        }
    }

    pub fn run_elevated(setup: &Path, owner: Option<isize>) -> Result<ElevatedOutcome, SetupError> {
        let file = wide(setup.as_os_str());
        let directory = setup.parent().map(|dir| wide(dir.as_os_str()));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            hwnd: HWND(owner.unwrap_or(0) as *mut _),
            lpVerb: w!("runas"),
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: directory
                .as_ref()
                .map_or(PCWSTR::null(), |dir| PCWSTR(dir.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: every pointer in `info` outlives the call.
        if let Err(error) = unsafe { ShellExecuteExW(&mut info) } {
            if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Ok(ElevatedOutcome::Declined);
            }
            return Err(SetupError::LaunchFailed(error.message()));
        }
        if info.hProcess.is_invalid() {
            return Ok(ElevatedOutcome::Finished { exit_code: 0 });
        }
        let mut exit_code = 0u32;
        // SAFETY: the process handle is valid until closed below.
        unsafe {
            WaitForSingleObject(info.hProcess, INFINITE);
            let _ = GetExitCodeProcess(info.hProcess, &mut exit_code);
            let _ = CloseHandle(info.hProcess);
        }
        Ok(ElevatedOutcome::Finished { exit_code })
    }

    pub fn restart_windows() -> Result<(), SetupError> {
        let status = Command::new(system32("shutdown.exe"))
            .args(["/r", "/t", "0"])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|error| SetupError::RestartFailed(error.to_string()))?;
        if status.success() {
            Ok(())
        } else {
            Err(SetupError::RestartFailed(format!("exit status {status}")))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use crate::{ElevatedOutcome, SetupError};

    pub fn uptime_secs() -> u64 {
        0
    }

    pub fn driver_installed() -> bool {
        false
    }

    pub fn cable_devnode_status() -> Option<crate::pack::DevNodeStatus> {
        None
    }

    pub fn extract_zip(_zip: &Path, _dest: &Path) -> Result<(), SetupError> {
        Err(SetupError::Unsupported)
    }

    pub fn verify_installer(_setup: &Path) -> Result<(), SetupError> {
        Err(SetupError::Unsupported)
    }

    pub fn run_elevated(
        _setup: &Path,
        _owner: Option<isize>,
    ) -> Result<ElevatedOutcome, SetupError> {
        Err(SetupError::Unsupported)
    }

    pub fn restart_windows() -> Result<(), SetupError> {
        Err(SetupError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fs-system-setup-test-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn packs_in_a_folder_are_listed_and_others_ignored() {
        let dir = scratch("packs");
        fs::write(dir.join("VBCABLE_Driver_Pack45.zip"), b"zip").unwrap();
        fs::write(dir.join("notes.txt"), b"x").unwrap();
        fs::create_dir(dir.join("VBCABLE_Driver_Pack44.zip")).unwrap();
        let found = find_driver_packs(&dir);
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("VBCABLE_Driver_Pack45.zip"));
        assert_eq!(found[0].size, 3);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_extracted_folder_yields_its_installer() {
        let dir = scratch("folder");
        fs::create_dir_all(dir.join("pack")).unwrap();
        fs::write(dir.join("pack").join(pack::SETUP_EXE_NAME), b"MZ").unwrap();
        assert_eq!(
            prepare_installer(&dir).unwrap(),
            dir.join("pack").join(pack::SETUP_EXE_NAME)
        );
        let empty = scratch("empty");
        assert!(matches!(
            prepare_installer(&empty),
            Err(SetupError::SetupMissing)
        ));
        assert!(matches!(
            prepare_installer(&empty.join("missing.zip")),
            Err(SetupError::PackNotFound)
        ));
        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&empty).unwrap();
    }

    /// On this machine VB-Cable is installed and running; elsewhere the probe must not crash.
    #[cfg(windows)]
    #[test]
    fn the_cable_device_status_is_read_without_crashing() {
        let status = imp::cable_devnode_status();
        if driver_installed() {
            assert!(status.is_some());
        }
        let _ = cable_needs_restart();
    }

    #[test]
    fn the_boot_time_is_in_the_past() {
        let boot = boot_time_unix();
        assert!(boot <= unix_secs(SystemTime::now()));
    }

    /// On this machine VB-Cable is installed; elsewhere the probe must simply not crash.
    #[cfg(windows)]
    #[test]
    #[ignore = "depends on the machine: run where VB-Cable is installed"]
    fn the_installed_driver_is_detected() {
        assert!(driver_installed());
    }

    /// The installer VB-Audio leaves under Program Files carries their signature; a copy of
    /// this test binary does not.
    #[cfg(windows)]
    #[test]
    #[ignore = "depends on the machine: run where VB-Cable is installed"]
    fn the_signature_check_accepts_vb_audio_only() {
        let installed = Path::new(r"C:\Program Files\VB\CABLE").join(pack::SETUP_EXE_NAME);
        assert!(verify_installer(&installed).is_ok());
        let own = std::env::current_exe().unwrap();
        assert!(matches!(
            verify_installer(&own),
            Err(SetupError::UntrustedInstaller(_))
        ));
    }

    /// Extracts a real zip made with Windows' own tar.
    #[cfg(windows)]
    #[test]
    fn a_zip_is_extracted_and_its_installer_found() {
        use std::os::windows::process::CommandExt;
        let dir = scratch("zip");
        let source = dir.join("src");
        fs::create_dir_all(source.join("inner")).unwrap();
        fs::write(source.join("inner").join(pack::SETUP_EXE_NAME), b"MZ").unwrap();
        let zip = dir.join("VBCABLE_Driver_Pack99.zip");
        let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("tar.exe");
        let status = std::process::Command::new(tar)
            .arg("-a")
            .arg("-cf")
            .arg(&zip)
            .arg("-C")
            .arg(&source)
            .arg("inner")
            .creation_flags(0x0800_0000)
            .status()
            .unwrap();
        assert!(status.success());
        let setup = prepare_installer(&zip).unwrap();
        assert!(setup.ends_with(PathBuf::from("inner").join(pack::SETUP_EXE_NAME)));
        assert!(setup.starts_with(std::env::temp_dir()));
        fs::remove_dir_all(setup.parent().unwrap().parent().unwrap()).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }
}
