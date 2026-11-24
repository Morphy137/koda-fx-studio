//! Errors the wizard shows. They serialise as `{ "code": "...", ...details }`; the UI turns the
//! code into a translated message (`setup.error.<code>`).

use serde::Serialize;

#[derive(Debug, thiserror::Error, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum SetupError {
    #[error("this setup was built without the Koda FX installer")]
    NoPayload,
    #[error("another setup task is running")]
    Busy,
    #[error("the install folder is not valid")]
    InvalidFolder,
    #[error("not enough free space: {needed_mb} MiB needed, {free_mb} MiB free")]
    NotEnoughSpace { needed_mb: u64, free_mb: u64 },
    #[error("cannot write to the install folder: {reason}")]
    NotWritable { reason: String },
    #[error("Koda FX is running")]
    AppRunning,
    #[error("cannot unpack the installer: {reason}")]
    Extract { reason: String },
    #[error("the installer failed with exit code {exit_code}")]
    InstallerFailed { exit_code: i32 },
    #[error("the installer did not finish in time")]
    Timeout,
    #[error("the installation was cancelled")]
    Cancelled,
    #[error("Koda FX is not installed correctly after the installer finished")]
    VerifyFailed,
    #[error("Koda FX is not installed")]
    NotInstalled,
    #[error("the uninstaller failed with exit code {exit_code}")]
    UninstallFailed { exit_code: i32 },
    #[error("cannot start {what}: {reason}")]
    Launch { what: String, reason: String },
}
