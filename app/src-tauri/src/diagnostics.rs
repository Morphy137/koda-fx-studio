//! Local troubleshooting: open the logs folder and build the diagnostic report. Nothing is sent
//! anywhere; the user copies the report by hand.

use std::sync::Mutex;

use fs_core_service::AudioService;
use fs_core_service::diagnostics::redact_home;
use tauri::State;

use crate::audio::{ServiceState, lock};
use crate::logging::Logging;

/// Opens the logs folder in File Explorer.
#[tauri::command(async)]
pub fn diagnostics_open_logs(logging: State<'_, Logging>) -> Result<(), String> {
    let dir = logging
        .dir
        .as_ref()
        .ok_or_else(|| "file logging is disabled".to_owned())?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("explorer.exe")
            .arg(dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        Err("opening the logs folder is only supported on Windows".into())
    }
}

/// The plain-text diagnostic report, with the user's home folder masked in the log lines.
#[tauri::command(async)]
pub fn diagnostics_report(
    service: ServiceState<'_>,
    logging: State<'_, Logging>,
) -> Result<String, String> {
    Ok(build_report(&service, &logging))
}

fn build_report(service: &Mutex<AudioService>, logging: &Logging) -> String {
    let home = std::env::var("USERPROFILE").ok();
    let errors = logging
        .recent
        .lines()
        .iter()
        .map(|line| redact_home(line, home.as_deref()))
        .collect();
    lock(service).diagnostic_report(errors)
}
