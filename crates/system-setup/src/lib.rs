//! First-run system checks and the guided VB-Cable install.
//!
//! VB-Cable is never bundled or downloaded by the app: the user downloads the official driver
//! pack from VB-Audio's site, the app finds it (Downloads folder or a file the user picks),
//! copies the installer into a private temporary folder, checks the signature of that copy and
//! launches it elevated, so the user confirms UAC and clicks Install in VB-Audio's own dialog.
//!
//! The decisions (which file is a driver pack, which signer is trusted, whether Windows has
//! restarted) are pure functions in [`pack`]; the operating system calls live in [`system`].

pub mod archive;
pub mod pack;
pub mod packaging;
#[cfg(windows)]
mod signature;
pub mod staging;
pub mod system;

use serde::Serialize;

pub use pack::{
    DOWNLOAD_PAGE_URL, DevNodeStatus, PackCandidate, SETUP_EXE_NAME, SignerIdentity,
    exit_code_requests_restart, is_cable_uninstall_key, is_driver_pack_name, is_trusted_signer,
    newest_pack, rebooted_since,
};
pub use staging::{StagedInstaller, VerifiedInstaller};
pub use system::{
    boot_time_unix, cable_needs_restart, driver_installed, find_driver_packs, prepare_installer,
    restart_windows, run_elevated, verify_installer,
};

/// How an elevated launch ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ElevatedOutcome {
    /// The user said no to the UAC prompt; nothing ran.
    Declined,
    /// The installer ran and exited (whether it installed anything is checked separately).
    Finished { exit_code: u32 },
}

/// Why a setup step could not be carried out.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("no VB-Cable driver pack was found")]
    PackNotFound,
    #[error("the driver pack could not be extracted: {0}")]
    ExtractFailed(String),
    #[error("the driver pack does not contain {SETUP_EXE_NAME}")]
    SetupMissing,
    #[error("the installer is not signed by VB-Audio: {0}")]
    UntrustedInstaller(String),
    #[error("the installer could not be started: {0}")]
    LaunchFailed(String),
    #[error("Windows could not be restarted: {0}")]
    RestartFailed(String),
    #[error("this is only available on Windows")]
    Unsupported,
}

impl SetupError {
    /// Stable machine-readable code; the UI localises messages by this value.
    pub fn code(&self) -> &'static str {
        match self {
            Self::PackNotFound => "setup.pack_not_found",
            Self::ExtractFailed(_) => "setup.extract_failed",
            Self::SetupMissing => "setup.setup_missing",
            Self::UntrustedInstaller(_) => "setup.untrusted_installer",
            Self::LaunchFailed(_) => "setup.launch_failed",
            Self::RestartFailed(_) => "setup.restart_failed",
            Self::Unsupported => "setup.unsupported",
        }
    }
}
