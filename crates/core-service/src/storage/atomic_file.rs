//! File helpers with crash-safe semantics: atomic replacement, size-limited reads and
//! quarantining of files that cannot be used.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use super::timestamp::compact_utc;

/// Distinguishes the temporary files of concurrent writers inside one process.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
/// Upper bound of the `-N` suffixes tried when a backup name is already taken.
const MAX_BACKUP_SUFFIX: u32 = 1_000;

/// Why a size-limited read failed.
#[derive(Debug)]
pub(crate) enum LimitedReadError {
    TooLarge,
    Io(io::Error),
}

/// Writes `bytes` to `path` atomically: the data goes to a temporary file in the same directory
/// first and is then renamed over the target, so readers see the old or the new content, never a
/// partial file. Creates missing parent directories. On failure the temporary file is removed and
/// the target is untouched.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let temp = temp_path_for(path);
    let result = write_then_rename(&temp, path, bytes);
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn write_then_rename(temp: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, target)
}

fn temp_path_for(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy());
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.{}-{unique}.tmp", std::process::id()))
}

/// Reads a whole file, refusing anything larger than `max_bytes`.
pub(crate) fn read_limited(path: &Path, max_bytes: u64) -> Result<Vec<u8>, LimitedReadError> {
    let file = fs::File::open(path).map_err(LimitedReadError::Io)?;
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(LimitedReadError::Io)?;
    if bytes.len() as u64 > max_bytes {
        return Err(LimitedReadError::TooLarge);
    }
    Ok(bytes)
}

/// Renames `path` to a timestamped `.bak` file next to it and returns the new path.
pub(crate) fn quarantine(path: &Path, now: SystemTime) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy());
    let stamp = compact_utc(now);
    for attempt in 0..=MAX_BACKUP_SUFFIX {
        let candidate = if attempt == 0 {
            path.with_file_name(format!("{name}.{stamp}.bak"))
        } else {
            path.with_file_name(format!("{name}.{stamp}-{attempt}.bak"))
        };
        if !candidate.exists() {
            fs::rename(path, &candidate)?;
            return Ok(candidate);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free backup file name",
    ))
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// A unique empty directory under the system temp directory, removed on drop.
    pub(crate) struct TempDir(PathBuf);

    impl TempDir {
        pub(crate) fn new() -> Self {
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "fifine-studio-test-{}-{unique}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create the temp directory");
            Self(path)
        }

        pub(crate) fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::TempDir;
    use super::*;

    fn file_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn writing_creates_directories_and_replaces_content() {
        let dir = TempDir::new();
        let path = dir.path().join("nested").join("data.json");
        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(file_names(path.parent().unwrap()), ["data.json"]);
    }

    #[test]
    fn a_failed_write_leaves_no_temporary_file_and_the_target_intact() {
        let dir = TempDir::new();
        // A directory in place of the target makes the final rename fail.
        let target = dir.path().join("data.json");
        fs::create_dir(&target).unwrap();
        assert!(write_atomic(&target, b"new").is_err());
        assert!(target.is_dir());
        assert_eq!(file_names(dir.path()), ["data.json"]);
    }

    #[test]
    fn reads_beyond_the_limit_are_refused() {
        let dir = TempDir::new();
        let path = dir.path().join("big.bin");
        fs::write(&path, vec![b'x'; 11]).unwrap();
        assert!(matches!(
            read_limited(&path, 10),
            Err(LimitedReadError::TooLarge)
        ));
        assert_eq!(read_limited(&path, 11).unwrap().len(), 11);
        assert!(matches!(
            read_limited(&dir.path().join("missing"), 10),
            Err(LimitedReadError::Io(_))
        ));
    }

    #[test]
    fn quarantine_renames_to_a_timestamped_backup_without_collisions() {
        let dir = TempDir::new();
        let path = dir.path().join("settings.json");
        let now = SystemTime::UNIX_EPOCH;
        fs::write(&path, b"broken one").unwrap();
        let first = quarantine(&path, now).unwrap();
        fs::write(&path, b"broken two").unwrap();
        let second = quarantine(&path, now).unwrap();
        assert_ne!(first, second);
        assert!(!path.exists());
        assert_eq!(fs::read(&first).unwrap(), b"broken one");
        assert_eq!(fs::read(&second).unwrap(), b"broken two");
        assert!(
            first
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("settings.json.19700101T000000Z")
        );
    }
}
