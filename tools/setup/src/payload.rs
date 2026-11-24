//! The embedded Koda FX NSIS installer (see `build.rs`).

use std::path::PathBuf;

use crate::install_state::PRODUCT_NAME;

static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));

/// The version of Koda FX the payload installs.
pub const APP_VERSION: &str = env!("KODA_SETUP_APP_VERSION");

/// Size in bytes of the installed executable, 0 when the build did not say.
pub fn app_exe_size() -> u64 {
    env!("KODA_SETUP_APP_EXE_SIZE").parse().unwrap_or(0)
}

/// False in development builds made without `KODA_SETUP_PAYLOAD`.
pub fn available() -> bool {
    !PAYLOAD.is_empty()
}

/// The per-run temporary folder the payload is extracted to.
fn work_dir() -> PathBuf {
    std::env::temp_dir().join(format!("KodaFXSetup-{}", std::process::id()))
}

/// Writes the installer to the temporary folder and returns its path.
pub fn extract() -> std::io::Result<PathBuf> {
    let dir = work_dir();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{PRODUCT_NAME}_{APP_VERSION}_x64-setup.exe"));
    std::fs::write(&path, PAYLOAD)?;
    Ok(path)
}

/// Deletes the temporary folder (best effort).
pub fn cleanup() {
    let _ = std::fs::remove_dir_all(work_dir());
}
