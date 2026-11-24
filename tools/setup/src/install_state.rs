//! What is installed today, read from the keys the Tauri NSIS installer writes (per user, so
//! under `HKEY_CURRENT_USER`).

use std::path::{Path, PathBuf};

use serde::Serialize;
use windows_registry::CURRENT_USER;

/// Product name: the NSIS keys, folders and shortcuts are all named after it.
pub const PRODUCT_NAME: &str = "Koda FX";
/// The application's executable inside the install folder.
pub const MAIN_BINARY: &str = "koda-fx.exe";
pub const UNINSTALLER: &str = "uninstall.exe";
/// Bundle identifier: the folders Tauri's "delete app data" removes are named after it.
pub const BUNDLE_ID: &str = "com.morphy.kodafx";
/// The publisher (Tauri's "manufacturer"); its key keeps the install folder.
pub const MANUFACTURER: &str = "Morphy137";

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Koda FX";

/// The `Software\<manufacturer>\<product>` key, whose default value is the install folder.
pub fn product_key() -> String {
    format!(r"Software\{MANUFACTURER}\{PRODUCT_NAME}")
}

#[derive(Debug, Clone, Serialize)]
pub struct Installed {
    pub version: Option<String>,
    pub location: PathBuf,
}

impl Installed {
    pub fn main_binary(&self) -> PathBuf {
        self.location.join(MAIN_BINARY)
    }

    pub fn uninstaller(&self) -> PathBuf {
        self.location.join(UNINSTALLER)
    }
}

/// Registry values may be wrapped in quotes (`InstallLocation`, `UninstallString`).
fn unquote(value: &str) -> &str {
    let value = value.trim();
    value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(value)
}

/// The folder an `UninstallString` points into (`"C:\…\uninstall.exe"` → `C:\…`).
fn folder_of_uninstaller(uninstall_string: &str) -> Option<PathBuf> {
    Path::new(unquote(uninstall_string))
        .parent()
        .map(Path::to_path_buf)
}

/// The current installation, if Windows lists one whose executable still exists. A listing whose
/// folder was deleted by hand counts as not installed: a fresh install repairs it.
pub fn detect() -> Option<Installed> {
    let key = CURRENT_USER.open(UNINSTALL_KEY).ok()?;
    let location = key
        .get_string("InstallLocation")
        .ok()
        .map(|value| PathBuf::from(unquote(&value)))
        .filter(|path| !path.as_os_str().is_empty())
        .or_else(|| {
            key.get_string("UninstallString")
                .ok()
                .and_then(|value| folder_of_uninstaller(&value))
        })?;
    let version = key.get_string("DisplayVersion").ok();
    let installed = Installed { version, location };
    installed.main_binary().is_file().then_some(installed)
}

/// Default folder of a per-user install: `%LOCALAPPDATA%\Koda FX`.
pub fn default_location() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(PRODUCT_NAME)
}

/// Removes the `Software\<manufacturer>\<product>` key, as the uninstaller does when the user asks
/// to delete the app data.
pub fn remove_product_key() {
    let _ = CURRENT_USER.remove_tree(product_key());
    if let Ok(key) = CURRENT_USER.open(format!(r"Software\{MANUFACTURER}"))
        && key
            .keys()
            .map(|mut keys| keys.next().is_none())
            .unwrap_or(false)
    {
        let _ = CURRENT_USER.remove_tree(format!(r"Software\{MANUFACTURER}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unquotes_registry_paths() {
        assert_eq!(unquote(r#""C:\Apps\Koda FX""#), r"C:\Apps\Koda FX");
        assert_eq!(unquote(r"C:\Apps\Koda FX"), r"C:\Apps\Koda FX");
        assert_eq!(unquote(r#" "C:\x" "#), r"C:\x");
    }

    #[test]
    fn finds_the_folder_of_the_uninstaller() {
        assert_eq!(
            folder_of_uninstaller(r#""C:\Users\me\AppData\Local\Koda FX\uninstall.exe""#),
            Some(PathBuf::from(r"C:\Users\me\AppData\Local\Koda FX"))
        );
    }
}
