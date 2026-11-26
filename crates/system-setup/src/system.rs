//! Operating system calls of the guided install. None of them runs on the audio thread; the
//! elevated launch blocks until the installer exits and must run on a worker thread.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::archive;
use crate::pack::{self, PackCandidate, PackSource};
use crate::staging::{self, PrivateDir, StagedInstaller, VerifiedInstaller};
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

/// Rejects a zip whose directory is over the limits or names paths outside the target.
fn check_archive(zip: &Path) -> Result<(), SetupError> {
    let bytes = fs::read(zip).map_err(|error| SetupError::ExtractFailed(error.to_string()))?;
    archive::check_zip(&bytes).map_err(|error| SetupError::ExtractFailed(error.to_string()))
}

/// How many entries are under `root` and what their files add up to, giving up once either
/// is over its limit.
fn extracted_usage(root: &Path) -> (usize, u64) {
    let (mut entries, mut bytes) = (0usize, 0u64);
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(listing) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in listing.flatten() {
            entries += 1;
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => pending.push(entry.path()),
                // Asked of the file itself: a directory listing lags behind a file that is
                // still being written.
                _ => bytes += fs::symlink_metadata(entry.path()).map_or(0, |data| data.len()),
            }
            if archive::within_limits(entries, bytes).is_err() {
                return (entries, bytes);
            }
        }
    }
    (entries, bytes)
}

/// Fails once what was really extracted is over the limits, whatever the zip claimed.
fn check_extracted(dir: &Path) -> Result<(), SetupError> {
    let (entries, bytes) = extracted_usage(dir);
    archive::within_limits(entries, bytes)
        .map_err(|error| SetupError::ExtractFailed(error.to_string()))
}

/// Turns what the user pointed at (or the pack found in Downloads) into a private, locked
/// copy of the installer and its files. A zip is first copied and extracted in a temporary
/// folder of its own, which is removed before returning.
pub fn prepare_installer(source: &Path) -> Result<StagedInstaller, SetupError> {
    let metadata = fs::metadata(source).map_err(|_| SetupError::PackNotFound)?;
    let kind = pack::classify_source(source, metadata.is_dir()).ok_or(SetupError::SetupMissing)?;
    let find = |dir: &Path| pack::find_setup_in(files_under(dir)).ok_or(SetupError::SetupMissing);
    match kind {
        PackSource::Setup(path) => StagedInstaller::copy_of(&path),
        PackSource::Folder(dir) => StagedInstaller::copy_of(&find(&dir)?),
        PackSource::Zip(zip) => {
            if metadata.len() == 0 || metadata.len() > pack::MAX_PACK_BYTES {
                return Err(SetupError::ExtractFailed("unexpected file size".into()));
            }
            let scratch = PrivateDir::create()?;
            let archive = scratch.path().join("pack.zip");
            staging::copy_capped(&zip, &archive, pack::MAX_PACK_BYTES)?;
            check_archive(&archive)?;
            let unpacked = scratch.path().join("files");
            fs::create_dir(&unpacked)
                .map_err(|error| SetupError::ExtractFailed(error.to_string()))?;
            imp::extract_zip(&archive, &unpacked, &|| check_extracted(&unpacked))?;
            check_extracted(&unpacked)?;
            StagedInstaller::copy_of(&find(&unpacked)?)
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

/// Checks that the staged installer, and every other executable copied with it, carries a
/// valid signature from VB-Audio and that nothing else is in its folder.
pub fn verify_installer(staged: StagedInstaller) -> Result<VerifiedInstaller, SetupError> {
    imp::verify_installer(&staged)?;
    staged.ensure_nothing_added()?;
    Ok(VerifiedInstaller(staged))
}

/// Runs the installer elevated (the UAC prompt) and waits for it to exit. `owner` is the window
/// handle the prompt belongs to, so it comes to the front. The private copy is removed when
/// `installer` is dropped.
pub fn run_elevated(
    installer: &VerifiedInstaller,
    owner: Option<isize>,
) -> Result<ElevatedOutcome, SetupError> {
    installer.0.ensure_nothing_added()?;
    imp::run_elevated(installer.0.setup_path(), owner)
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
    use std::process::{Command, Stdio};
    use std::time::Duration;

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
    use crate::staging::StagedInstaller;
    use crate::{ElevatedOutcome, SetupError};

    /// Keeps helper tools (tar, shutdown) from flashing a console window.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    /// How often the extracted data is measured against its limits.
    const EXTRACT_CHECK_INTERVAL: Duration = Duration::from_millis(25);
    const UNINSTALL_KEY: PCWSTR = w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall");
    /// Longest registry key name, plus the terminator.
    const MAX_KEY_NAME: usize = 256;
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

    /// Runs the extraction, calling `check` while it goes and stopping it when that fails.
    pub fn extract_zip(
        zip: &Path,
        dest: &Path,
        check: &dyn Fn() -> Result<(), SetupError>,
    ) -> Result<(), SetupError> {
        let failed = |error: std::io::Error| SetupError::ExtractFailed(error.to_string());
        // To a file, not a pipe: nobody drains a pipe while the loop below runs.
        let log = zip.with_extension("log");
        // Windows' bsdtar reads zip archives and refuses absolute and `..` member paths.
        let mut child = Command::new(system32("tar.exe"))
            .arg("-xf")
            .arg(zip)
            .arg("-C")
            .arg(dest)
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&log).map_err(failed)?)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(failed)?;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(failed)? {
                break status;
            }
            if let Err(error) = check() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
            std::thread::sleep(EXTRACT_CHECK_INTERVAL);
        };
        if status.success() {
            Ok(())
        } else {
            let output = std::fs::read(&log).unwrap_or_default();
            Err(SetupError::ExtractFailed(
                String::from_utf8_lossy(&output).trim().to_owned(),
            ))
        }
    }

    pub fn verify_installer(staged: &StagedInstaller) -> Result<(), SetupError> {
        for (path, file) in staged.files() {
            let is_executable = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
            if is_executable || path == staged.setup_path() {
                crate::signature::verify(path, file)?;
            }
        }
        Ok(())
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

    use crate::staging::StagedInstaller;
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

    pub fn extract_zip(
        _zip: &Path,
        _dest: &Path,
        _check: &dyn Fn() -> Result<(), SetupError>,
    ) -> Result<(), SetupError> {
        Err(SetupError::Unsupported)
    }

    pub fn verify_installer(_staged: &StagedInstaller) -> Result<(), SetupError> {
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
        let original = dir.join("pack").join(pack::SETUP_EXE_NAME);
        fs::write(&original, b"MZ").unwrap();
        let staged = prepare_installer(&dir).unwrap();
        assert_ne!(staged.setup_path(), original);
        assert_eq!(fs::read(staged.setup_path()).unwrap(), b"MZ");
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
        let installed = Path::new(r"C:\Program Files\VB\CABLE");
        let staged = prepare_installer(installed).unwrap();
        verify_installer(staged).unwrap();

        let dir = scratch("unsigned");
        fs::copy(
            std::env::current_exe().unwrap(),
            dir.join(pack::SETUP_EXE_NAME),
        )
        .unwrap();
        assert!(matches!(
            verify_installer(prepare_installer(&dir).unwrap()),
            Err(SetupError::UntrustedInstaller(_))
        ));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extracted_data_is_measured_against_the_limits() {
        let dir = scratch("usage");
        fs::create_dir(dir.join("inner")).unwrap();
        fs::write(dir.join("inner").join("a"), [0u8; 10]).unwrap();
        fs::write(dir.join("b"), [0u8; 5]).unwrap();
        assert_eq!(extracted_usage(&dir), (3, 15));
        assert!(check_extracted(&dir).is_ok());
        let huge = fs::File::create(dir.join("huge")).unwrap();
        huge.set_len(pack::MAX_UNPACKED_BYTES + 1).unwrap();
        assert!(matches!(
            check_extracted(&dir),
            Err(SetupError::ExtractFailed(_))
        ));
        drop(huge);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_zip_that_climbs_out_of_its_folder_is_refused() {
        let dir = scratch("traversal");
        // One stored, empty entry named `../x`.
        let name = b"../x";
        let mut zip = b"PK\x03\x04".to_vec();
        zip.extend([0u8; 22]);
        zip.extend((name.len() as u16).to_le_bytes());
        zip.extend([0u8; 2]);
        zip.extend(name);
        let offset = zip.len() as u32;
        zip.extend(b"PK\x01\x02");
        zip.extend([0u8; 24]);
        zip.extend((name.len() as u16).to_le_bytes());
        zip.extend([0u8; 16]);
        zip.extend(name);
        let size = zip.len() as u32 - offset;
        zip.extend(b"PK\x05\x06");
        zip.extend([0, 0, 0, 0, 1, 0, 1, 0]);
        zip.extend(size.to_le_bytes());
        zip.extend(offset.to_le_bytes());
        zip.extend([0u8; 2]);
        let path = dir.join("VBCABLE_Driver_Pack98.zip");
        fs::write(&path, zip).unwrap();
        let error = prepare_installer(&path).unwrap_err();
        assert!(
            matches!(&error, SetupError::ExtractFailed(reason) if reason.contains("leaves its folder")),
            "{error}"
        );
        fs::remove_dir_all(&dir).unwrap();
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
        let staged = prepare_installer(&zip).unwrap();
        assert!(staged.setup_path().ends_with(pack::SETUP_EXE_NAME));
        assert!(staged.setup_path().starts_with(std::env::temp_dir()));
        assert_eq!(fs::read(staged.setup_path()).unwrap(), b"MZ");
        fs::remove_dir_all(&dir).unwrap();
    }
}
