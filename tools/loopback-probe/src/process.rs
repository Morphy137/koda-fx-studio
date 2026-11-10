//! Process helpers: executable name of a PID (read-only query).

use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

/// Long enough for extended-length paths.
const IMAGE_PATH_CAPACITY: usize = 32_768;

/// Process handle opened with query-only rights, closed on drop.
struct ProcessHandle(HANDLE);

impl ProcessHandle {
    fn open_for_query(pid: u32) -> Option<Self> {
        // SAFETY: plain FFI call; the returned handle is owned by `Self` and closed in Drop.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        Some(Self(handle))
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `open_for_query` and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Executable file name (e.g. `Discord.exe`) of `pid`, or `None` if it cannot be queried.
pub fn executable_name(pid: u32) -> Option<String> {
    let full_path = image_path(pid)?;
    let file_name = Path::new(&full_path).file_name()?.to_string_lossy();
    Some(file_name.into_owned())
}

fn image_path(pid: u32) -> Option<String> {
    let process = ProcessHandle::open_for_query(pid)?;
    let mut buffer = vec![0u16; IMAGE_PATH_CAPACITY];
    let mut length = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `buffer` holds `length` writable UTF-16 units and outlives the call; on success
    // `length` receives the number of units written (without the terminator).
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    let written = usize::try_from(length).ok()?.min(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..written]))
}
