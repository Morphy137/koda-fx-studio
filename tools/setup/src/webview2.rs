//! WebView2 detection, done before any window exists: without the runtime the branded wizard
//! cannot open, and the setup falls back to the classic NSIS installer, which installs it.

use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

/// The Evergreen WebView2 Runtime client id (the same one the Tauri NSIS template checks).
const CLIENT_KEY: &str =
    r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
const CLIENT_KEY_WOW64: &str =
    r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

/// A registered version that means "not installed" (left behind by a removed runtime).
fn is_real_version(version: &str) -> bool {
    let version = version.trim();
    !version.is_empty() && version != "0.0.0.0"
}

/// The installed WebView2 Runtime version, machine-wide or for this user.
pub fn installed_version() -> Option<String> {
    [
        (&LOCAL_MACHINE, CLIENT_KEY_WOW64),
        (&LOCAL_MACHINE, CLIENT_KEY),
        (&CURRENT_USER, CLIENT_KEY),
    ]
    .into_iter()
    .filter_map(|(root, path)| root.open(path).ok()?.get_string("pv").ok())
    .find(|version| is_real_version(version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_versions_do_not_count() {
        assert!(is_real_version("131.0.2903.70"));
        assert!(!is_real_version(""));
        assert!(!is_real_version("0.0.0.0"));
    }
}
