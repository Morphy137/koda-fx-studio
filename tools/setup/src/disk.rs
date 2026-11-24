//! Checks on the install folder: a usable path, enough free space and write access.

use std::path::{Component, Path, PathBuf, Prefix};

use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::core::HSTRING;

use crate::error::SetupError;
use crate::payload;

/// Space asked for when the build did not record the executable's size.
const DEFAULT_NEEDED_BYTES: u64 = 80 * 1024 * 1024;
/// Margin over the executable's size (uninstaller, shortcuts, file system slack).
const NEEDED_MARGIN: f64 = 1.5;
/// Paths longer than this would break the uninstaller's in-place run and Windows shortcuts.
const MAX_PATH_CHARS: usize = 200;
const INVALID_CHARS: &[char] = &['<', '>', '"', '|', '?', '*'];
const MIB: u64 = 1024 * 1024;

/// A local or UNC absolute path, not a drive root, with no character Windows rejects.
pub fn validate(dir: &Path) -> Result<(), SetupError> {
    let text = dir.to_string_lossy();
    if text.chars().count() > MAX_PATH_CHARS || !dir.is_absolute() {
        return Err(SetupError::InvalidFolder);
    }
    let mut components = dir.components();
    let prefix_ok = matches!(
        components.next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::UNC(..) | Prefix::VerbatimDisk(_))
    );
    let mut has_folder = false;
    for component in components {
        match component {
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                if name.contains(INVALID_CHARS) || name.contains(':') || name.ends_with(['.', ' '])
                {
                    return Err(SetupError::InvalidFolder);
                }
                has_folder = true;
            }
            Component::RootDir => {}
            _ => return Err(SetupError::InvalidFolder),
        }
    }
    if prefix_ok && has_folder {
        Ok(())
    } else {
        Err(SetupError::InvalidFolder)
    }
}

/// The deepest part of `dir` that already exists.
fn existing_ancestor(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|path| path.is_dir())
        .map(Path::to_path_buf)
}

pub fn needed_bytes() -> u64 {
    match payload::app_exe_size() {
        0 => DEFAULT_NEEDED_BYTES,
        size => (size as f64 * NEEDED_MARGIN) as u64,
    }
}

fn free_bytes(path: &Path) -> Option<u64> {
    let mut free = 0u64;
    // SAFETY: the out pointer refers to a live u64.
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(path.as_os_str()),
            Some(&mut free),
            None,
            None,
        )
        .ok()?;
    }
    Some(free)
}

/// Enough free space on the folder's drive. `already_used` is what an existing install there
/// occupies, which the new files replace.
pub fn check_space(dir: &Path, already_used: u64) -> Result<(), SetupError> {
    let Some(anchor) = existing_ancestor(dir) else {
        return Err(SetupError::InvalidFolder);
    };
    let needed = needed_bytes().saturating_sub(already_used);
    match free_bytes(&anchor) {
        Some(free) if free < needed => Err(SetupError::NotEnoughSpace {
            needed_mb: needed.div_ceil(MIB),
            free_mb: free / MIB,
        }),
        _ => Ok(()),
    }
}

/// Write access, probed with a temporary file in the folder (or its deepest existing parent,
/// so nothing is created for a folder the user may still change).
pub fn check_writable(dir: &Path) -> Result<(), SetupError> {
    let anchor = existing_ancestor(dir).ok_or(SetupError::InvalidFolder)?;
    let probe = anchor.join(format!(".kodafx-setup-probe-{}", std::process::id()));
    std::fs::write(&probe, b"probe").map_err(|error| SetupError::NotWritable {
        reason: error.to_string(),
    })?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(path: &str) -> bool {
        validate(Path::new(path)).is_ok()
    }

    #[test]
    fn accepts_ordinary_folders() {
        assert!(ok(r"C:\Users\me\AppData\Local\Koda FX"));
        assert!(ok(r"D:\Apps\Koda FX"));
        assert!(ok(r"\\server\share\Koda FX"));
    }

    #[test]
    fn rejects_roots_relative_and_invalid_names() {
        assert!(!ok(r"C:\"));
        assert!(!ok(r"Koda FX"));
        assert!(!ok(r"C:\Apps\..\Koda FX"));
        assert!(!ok(r"C:\Apps\Koda|FX"));
        assert!(!ok(r"C:\Apps\Koda FX."));
        assert!(!ok(r"C:\Apps\Koda:FX"));
        assert!(!ok(&format!(r"C:\{}", "a".repeat(MAX_PATH_CHARS))));
    }
}
