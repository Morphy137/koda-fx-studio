//! Private copies of what runs elevated. The pack or folder the user points at is writable by
//! any process of theirs, so checking a file there and then running it from the same path
//! would let it be swapped in between. Instead the installer and the files it needs are copied
//! into a new temporary folder, held open so they cannot be rewritten, renamed or deleted,
//! checked there, run from there, and removed afterwards.
//!
//! What this cannot stop: a process of the same user can still *add* a file to that folder
//! between the last check and the moment the installer loads it.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::SetupError;
use crate::pack;

fn extract_failed(error: impl ToString) -> SetupError {
    SetupError::ExtractFailed(error.to_string())
}

/// A new, empty temporary folder, removed with its contents when dropped.
#[derive(Debug)]
pub struct PrivateDir(PathBuf);

impl PrivateDir {
    pub fn create() -> Result<Self, SetupError> {
        static SEQUENCE: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "KodaFX-vbcable-{}-{nanos}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        // `create_dir`, not `create_dir_all`: a folder somebody else made first is refused.
        fs::create_dir(&dir).map_err(extract_failed)?;
        Ok(Self(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        // Best effort: a leftover in the temporary folder is harmless.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Copies a file into a new one, refusing to write more than `limit` bytes (the source may
/// grow while it is read). Returns the bytes written.
pub fn copy_capped(source: &Path, dest: &Path, limit: u64) -> Result<u64, SetupError> {
    let input = File::open(source).map_err(extract_failed)?;
    let mut output = File::create_new(dest).map_err(extract_failed)?;
    let written =
        io::copy(&mut input.take(limit.saturating_add(1)), &mut output).map_err(extract_failed)?;
    if written > limit {
        return Err(extract_failed("the files are too large"));
    }
    Ok(written)
}

/// Opens a file so that, while the handle lives, others can read (and run) it but cannot
/// write, rename or delete it.
fn open_locked(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x1;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

/// The installer and its companion files, copied to a private folder and held open.
#[derive(Debug)]
pub struct StagedInstaller {
    // Declared before `dir`: the handles close before the folder is removed.
    files: Vec<(PathBuf, File)>,
    setup: PathBuf,
    dir: PrivateDir,
}

impl StagedInstaller {
    /// Copies the installer at `setup` and the driver files beside it (see
    /// [`pack::is_installer_payload`]; anything else, DLLs included, stays behind).
    pub(crate) fn copy_of(setup: &Path) -> Result<Self, SetupError> {
        let setup_name = setup.file_name().ok_or(SetupError::SetupMissing)?;
        let source_dir = match setup.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let mut names = vec![setup_name.to_os_string()];
        for entry in fs::read_dir(source_dir).map_err(extract_failed)? {
            let entry = entry.map_err(extract_failed)?;
            let name = entry.file_name();
            if name != setup_name
                && entry.file_type().map_err(extract_failed)?.is_file()
                && pack::is_installer_payload(&name.to_string_lossy())
            {
                if names.len() >= pack::MAX_STAGED_FILES {
                    return Err(extract_failed("too many files beside the installer"));
                }
                names.push(name);
            }
        }
        let dir = PrivateDir::create()?;
        let mut budget = pack::MAX_UNPACKED_BYTES;
        let mut files = Vec::with_capacity(names.len());
        for name in names {
            let dest = dir.path().join(&name);
            budget -= copy_capped(&source_dir.join(&name), &dest, budget)?;
            let handle = open_locked(&dest).map_err(extract_failed)?;
            files.push((dest, handle));
        }
        Ok(Self {
            setup: dir.path().join(setup_name),
            files,
            dir,
        })
    }

    /// The private copy of the installer.
    pub fn setup_path(&self) -> &Path {
        &self.setup
    }

    /// The staged files with their open handles.
    pub(crate) fn files(&self) -> impl Iterator<Item = (&Path, &File)> {
        self.files.iter().map(|(path, file)| (path.as_path(), file))
    }

    /// Fails if the folder holds anything that was not staged here.
    pub(crate) fn ensure_nothing_added(&self) -> Result<(), SetupError> {
        let staged: BTreeSet<OsString> = self
            .files()
            .filter_map(|(path, _)| path.file_name().map(OsString::from))
            .collect();
        for entry in fs::read_dir(self.dir.path()).map_err(extract_failed)? {
            let name = entry.map_err(extract_failed)?.file_name();
            if !staged.contains(&name) {
                return Err(SetupError::UntrustedInstaller(format!(
                    "unexpected file beside the installer: {}",
                    name.to_string_lossy()
                )));
            }
        }
        Ok(())
    }
}

/// A staged installer whose signatures were checked; only this can be run elevated.
#[derive(Debug)]
pub struct VerifiedInstaller(pub(crate) StagedInstaller);

#[cfg(test)]
mod tests {
    use super::*;

    fn source_with(files: &[&str]) -> PrivateDir {
        let source = PrivateDir::create().unwrap();
        for name in files {
            fs::write(source.path().join(name), name.as_bytes()).unwrap();
        }
        source
    }

    fn names_in(dir: &Path) -> BTreeSet<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn only_the_installer_payload_is_copied_and_it_is_removed_afterwards() {
        let source = source_with(&[
            pack::SETUP_EXE_NAME,
            "vbMmeCable64_win10.inf",
            "driver.sys",
            "version.dll",
            "VBCABLE_Setup_x64.exe.manifest",
            "unrelated.exe",
        ]);
        let staged = StagedInstaller::copy_of(&source.path().join(pack::SETUP_EXE_NAME)).unwrap();
        let folder = staged.setup_path().parent().unwrap().to_path_buf();
        assert_ne!(folder, source.path());
        assert_eq!(
            names_in(&folder),
            BTreeSet::from([
                pack::SETUP_EXE_NAME.to_owned(),
                "vbMmeCable64_win10.inf".to_owned(),
                "driver.sys".to_owned(),
            ])
        );
        // Swapping the original no longer matters.
        fs::write(source.path().join(pack::SETUP_EXE_NAME), b"swapped").unwrap();
        assert_eq!(
            fs::read(staged.setup_path()).unwrap(),
            pack::SETUP_EXE_NAME.as_bytes()
        );
        drop(staged);
        assert!(!folder.exists());
    }

    #[cfg(windows)]
    #[test]
    fn the_staged_copy_cannot_be_changed_while_held() {
        let source = source_with(&[pack::SETUP_EXE_NAME]);
        let staged = StagedInstaller::copy_of(&source.path().join(pack::SETUP_EXE_NAME)).unwrap();
        let setup = staged.setup_path();
        assert!(fs::write(setup, b"swapped").is_err());
        assert!(fs::remove_file(setup).is_err());
        assert!(fs::rename(setup, setup.with_extension("old")).is_err());
        assert!(fs::read(setup).is_ok());
    }

    #[test]
    fn a_file_added_to_the_staging_folder_is_noticed() {
        let source = source_with(&[pack::SETUP_EXE_NAME]);
        let staged = StagedInstaller::copy_of(&source.path().join(pack::SETUP_EXE_NAME)).unwrap();
        assert!(staged.ensure_nothing_added().is_ok());
        let planted = staged.setup_path().with_file_name("version.dll");
        fs::write(planted, b"x").unwrap();
        assert!(matches!(
            staged.ensure_nothing_added(),
            Err(SetupError::UntrustedInstaller(_))
        ));
    }

    #[test]
    fn copying_stops_at_the_limit() {
        let source = source_with(&["four"]);
        let from = source.path().join("four");
        assert_eq!(copy_capped(&from, &source.path().join("a"), 4).unwrap(), 4);
        assert!(copy_capped(&from, &source.path().join("b"), 3).is_err());
    }
}
