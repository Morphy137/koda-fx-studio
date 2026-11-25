//! The setup log: one plain text file, appended to by every run.
//!
//! It lives next to the application's own logs (`%LOCALAPPDATA%\KodaFX\logs\setup.log`), which
//! an uninstall keeps, so a failed run can be read after the fact. If that folder cannot be
//! created the log goes to `%TEMP%\KodaFX-setup.log`.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::System::SystemInformation::GetLocalTime;

const LOG_DIR_APP: &str = "KodaFX";
const LOG_DIR_NAME: &str = "logs";
const LOG_FILE_NAME: &str = "setup.log";
const FALLBACK_FILE_NAME: &str = "KodaFX-setup.log";

struct SetupLog {
    path: PathBuf,
    file: Mutex<Option<File>>,
}

static LOG: OnceLock<SetupLog> = OnceLock::new();

fn open(path: &Path) -> Option<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok()?;
    }
    OpenOptions::new().create(true).append(true).open(path).ok()
}

fn get() -> &'static SetupLog {
    LOG.get_or_init(|| {
        let preferred = dirs::data_local_dir()
            .map(|dir| dir.join(LOG_DIR_APP).join(LOG_DIR_NAME).join(LOG_FILE_NAME));
        if let Some(path) = preferred
            && let Some(file) = open(&path)
        {
            return SetupLog {
                path,
                file: Mutex::new(Some(file)),
            };
        }
        let path = std::env::temp_dir().join(FALLBACK_FILE_NAME);
        let file = open(&path);
        SetupLog {
            path,
            file: Mutex::new(file),
        }
    })
}

/// Where the log is written.
pub fn path() -> PathBuf {
    get().path.clone()
}

/// Appends one timestamped line. Never fails: a setup that cannot log still installs.
pub fn write(level: &str, message: &str) {
    // SAFETY: GetLocalTime only fills the returned struct.
    let now = unsafe { GetLocalTime() };
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {level:<5} {message}\r\n",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond, now.wMilliseconds
    );
    let log = get();
    let mut guard = log.file.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(file) = guard.as_mut() {
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    }
}

pub fn info(message: impl AsRef<str>) {
    write("INFO", message.as_ref());
}

pub fn warn(message: impl AsRef<str>) {
    write("WARN", message.as_ref());
}

pub fn error(message: impl AsRef<str>) {
    write("ERROR", message.as_ref());
}
