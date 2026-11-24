//! Finding, closing and launching the installed Koda FX.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    TerminateProcess,
};
use windows::core::PWSTR;

use crate::log;

/// Argument that asks the running instance to quit. Keep in sync with the app (`window::QUIT_ARG`).
pub const QUIT_ARG: &str = "--quit";
/// How long a graceful quit may take (the engine stops and the settings are saved).
const QUIT_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(150);

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by this module and is closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn image_path(pid: u32) -> Option<PathBuf> {
    // SAFETY: plain Win32 calls on a handle this function owns.
    unsafe {
        let handle = OwnedHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
        .ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(
            &buffer[..length as usize],
        )))
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

/// Process ids running exactly `exe`. Other copies (a development build) are left alone.
pub fn running(exe: &Path) -> Vec<u32> {
    let Some(file_name) = exe
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    // SAFETY: Toolhelp snapshot iteration with a correctly sized entry.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let snapshot = OwnedHandle(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot.0, &mut entry).is_ok();
        while more {
            let name_length = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..name_length]);
            if name.eq_ignore_ascii_case(&file_name)
                && image_path(entry.th32ProcessID).is_some_and(|path| same_path(&path, exe))
            {
                found.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot.0, &mut entry).is_ok();
        }
    }
    found
}

/// Asks the running instance to quit (the single-instance plugin forwards `--quit` to it) and
/// waits for it. Returns true once nothing runs `exe` any more.
pub fn quit_gracefully(exe: &Path) -> bool {
    if running(exe).is_empty() {
        return true;
    }
    log::info(format!("asking {} to quit", exe.display()));
    if let Err(error) = Command::new(exe)
        .arg(QUIT_ARG)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        log::warn(format!("could not send the quit request: {error}"));
        return false;
    }
    let deadline = Instant::now() + QUIT_TIMEOUT;
    while Instant::now() < deadline {
        if running(exe).is_empty() {
            log::info("Koda FX quit");
            return true;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    log::warn("Koda FX is still running after the quit request");
    false
}

/// Ends every process running `exe` without letting it save. Last resort, the user confirms it.
pub fn terminate(exe: &Path) -> bool {
    for pid in running(exe) {
        // SAFETY: plain Win32 calls on a handle this function owns.
        unsafe {
            if let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let handle = OwnedHandle(handle);
                let _ = TerminateProcess(handle.0, 1);
            }
        }
        log::warn(format!("terminated process {pid}"));
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if running(exe).is_empty() {
            return true;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    false
}

/// True when this process runs elevated ("Run as administrator").
fn is_elevated() -> bool {
    // SAFETY: token query into a correctly sized struct.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let token = OwnedHandle(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned = 0;
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
        .is_ok()
            && elevation.TokenIsElevated != 0
    }
}

/// Starts Koda FX as the signed-in user, detached from the setup. If the setup itself was run
/// elevated, the shell starts it, so the app never inherits administrator rights.
pub fn launch(exe: &Path) -> std::io::Result<()> {
    log::info(format!("launching {}", exe.display()));
    let mut command = if is_elevated() {
        let mut command = Command::new("explorer.exe");
        command.arg(exe);
        command
    } else {
        Command::new(exe)
    };
    if let Some(folder) = exe.parent() {
        command.current_dir(folder);
    }
    command
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(drop)
}
