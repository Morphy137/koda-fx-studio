//! Read-only process facts for per-app profiles: which executables run, which one owns the
//! foreground window and which ones show a window. Cheap enough to poll every second.

use std::collections::HashSet;
use std::os::windows::ffi::OsStringExt;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetForegroundWindow, GetWindow, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::BOOL;

/// One running process: its id and executable file name (`notepad.exe`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub name: String,
}

struct Snapshot(HANDLE);
impl Drop for Snapshot {
    fn drop(&mut self) {
        // SAFETY: owned snapshot handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Every running process with its executable file name.
pub fn running_processes() -> Result<Vec<ProcessEntry>, String> {
    // SAFETY: a process snapshot has no preconditions; the handle is closed by `Snapshot`.
    let snapshot = Snapshot(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(|e| e.to_string())?,
    );
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut processes = Vec::with_capacity(256);
    // SAFETY: `entry` is a valid PROCESSENTRY32W with `dwSize` set.
    let mut next = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    while next.is_ok() {
        let length = entry
            .szExeFile
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = std::ffi::OsString::from_wide(&entry.szExeFile[..length])
            .to_string_lossy()
            .into_owned();
        if !name.is_empty() {
            processes.push(ProcessEntry {
                pid: entry.th32ProcessID,
                name,
            });
        }
        // SAFETY: as above.
        next = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    Ok(processes)
}

/// The process that owns the foreground window, if any.
pub fn foreground_pid() -> Option<u32> {
    // SAFETY: plain reads of the window manager state.
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

/// Processes that show at least one visible, titled, top-level window: the "apps" a user
/// recognises, as opposed to services and helpers.
pub fn windowed_pids() -> HashSet<u32> {
    let mut pids = HashSet::new();
    // SAFETY: the callback only runs during this call and receives `&mut pids` as LPARAM.
    let _ = unsafe { EnumWindows(Some(collect_window), LPARAM(&mut pids as *mut _ as isize)) };
    pids
}

unsafe extern "system" fn collect_window(window: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `&mut HashSet<u32>` passed by `windowed_pids`, alive for the call.
    let pids = unsafe { &mut *(data.0 as *mut HashSet<u32>) };
    // SAFETY: plain reads of the window manager state for a window handed to the callback.
    unsafe {
        let owned = GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
        if IsWindowVisible(window).as_bool() && !owned && GetWindowTextLengthW(window) > 0 {
            let mut pid = 0u32;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid != 0 {
                pids.insert(pid);
            }
        }
    }
    BOOL(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_process_is_listed() {
        let processes = running_processes().unwrap();
        let own = std::process::id();
        assert!(processes.iter().any(|process| process.pid == own));
    }
}
