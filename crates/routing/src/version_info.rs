use std::collections::VecDeque;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::core::PCWSTR;

pub(crate) struct VersionInfoCache {
    capacity: usize,
    entries: VecDeque<(PathBuf, Option<String>)>,
}

impl VersionInfoCache {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: VecDeque::new(),
        }
    }

    pub(crate) fn lookup(&mut self, path: &Path) -> Option<String> {
        self.lookup_with(path, file_description)
    }

    fn lookup_with(
        &mut self,
        path: &Path,
        load: impl FnOnce(&Path) -> Option<String>,
    ) -> Option<String> {
        if let Some((_, value)) = self.entries.iter().find(|(key, _)| key == path) {
            return value.clone();
        }
        let value = load(path);
        if self.capacity > 0 {
            if self.entries.len() == self.capacity {
                self.entries.pop_front();
            }
            self.entries.push_back((path.to_path_buf(), value.clone()));
        }
        value
    }
}

// Version resources are untrusted; reject excessive sizes and pointers outside the buffer.
fn file_description(path: &Path) -> Option<String> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if wide[..wide.len() - 1].contains(&0) {
        return None;
    }
    // SAFETY: wide is a NUL-terminated path valid for the duration of both calls.
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None) };
    if size == 0 || size > 16 * 1024 * 1024 {
        return None;
    }
    let mut buffer = vec![0u32; (size as usize).div_ceil(4)];
    // SAFETY: buffer is aligned and at least size bytes long.
    unsafe {
        GetFileVersionInfoW(
            PCWSTR(wide.as_ptr()),
            None,
            size,
            buffer.as_mut_ptr().cast(),
        )
        .ok()?;
    }
    // SAFETY: the allocated buffer is initialized and contains at least size bytes.
    let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size as usize) };
    let translations = query(bytes, "\\VarFileInfo\\Translation", 1)?;
    let (pairs, remainder) = translations.as_chunks::<4>();
    if !remainder.is_empty() {
        return None;
    }
    for pair in pairs {
        let language = u16::from_le_bytes([pair[0], pair[1]]);
        let codepage = u16::from_le_bytes([pair[2], pair[3]]);
        let key = format!("\\StringFileInfo\\{language:04x}{codepage:04x}\\FileDescription");
        if let Some(description) = query(bytes, &key, 2).and_then(decode_description) {
            return Some(description);
        }
    }
    None
}

fn query<'a>(buffer: &'a [u8], key: &str, unit_size: usize) -> Option<&'a [u8]> {
    let wide: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
    let mut result: *mut c_void = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: buffer came from GetFileVersionInfoW; key is NUL-terminated and output pointers are valid.
    if !unsafe {
        VerQueryValueW(
            buffer.as_ptr().cast(),
            PCWSTR(wide.as_ptr()),
            &mut result,
            &mut len,
        )
    }
    .as_bool()
    {
        return None;
    }
    checked_query_range(
        buffer,
        result as usize,
        (len as usize).checked_mul(unit_size)?,
    )
}

fn checked_query_range(buffer: &[u8], address: usize, len: usize) -> Option<&[u8]> {
    let start = address.checked_sub(buffer.as_ptr() as usize)?;
    let end = start.checked_add(len)?;
    buffer.get(start..end)
}

fn decode_description(bytes: &[u8]) -> Option<String> {
    let (pairs, remainder) = bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let units: Vec<u16> = pairs.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let end = units.iter().position(|&c| c == 0)?;
    let value = String::from_utf16(&units[..end]).ok()?;
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn checked_range_rejects_invalid_pointers_and_lengths() {
        let bytes = [0u8; 8];
        let base = bytes.as_ptr() as usize;
        assert_eq!(checked_query_range(&bytes, base + 2, 3), Some(&bytes[2..5]));
        assert_eq!(checked_query_range(&bytes, base - 1, 1), None);
        assert_eq!(checked_query_range(&bytes, base + 7, 2), None);
        assert_eq!(checked_query_range(&bytes, base + 1, usize::MAX), None);
    }

    #[test]
    fn rejects_malformed_descriptions_and_missing_files() {
        assert_eq!(decode_description(&[65]), None);
        assert_eq!(decode_description(&[65, 0]), None);
        assert_eq!(decode_description(&[0, 0]), None);
        assert_eq!(decode_description(&[0, 0xd8, 0, 0]), None);
        assert_eq!(decode_description(&[65, 0, 0, 0]), Some("A".into()));
        assert_eq!(
            file_description(Path::new("Z:\\definitely-missing-version-test.exe")),
            None
        );
    }

    #[test]
    fn eviction_is_bounded_including_negative_entries() {
        let mut cache = VersionInfoCache::new(1);
        cache.lookup_with(Path::new("a"), |_| None);
        cache.lookup_with(Path::new("b"), |_| Some("B".into()));
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(
            cache.lookup_with(Path::new("a"), |_| Some("A".into())),
            Some("A".into())
        );
        let mut disabled = VersionInfoCache::new(0);
        disabled.lookup_with(Path::new("a"), |_| None);
        assert!(disabled.entries.is_empty());
    }

    #[test]
    fn reads_real_windows_executable_description() {
        let path = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("cmd.exe");
        let mut cache = VersionInfoCache::new(8);
        assert!(cache.lookup(&path).is_some_and(|s| !s.trim().is_empty()));
    }

    #[test]
    fn caches_negative_results() {
        let mut cache = VersionInfoCache::new(2);
        let mut calls = 0;
        assert_eq!(
            cache.lookup_with(Path::new("missing.exe"), |_| {
                calls += 1;
                None
            }),
            None
        );
        assert_eq!(
            cache.lookup_with(Path::new("missing.exe"), |_| {
                calls += 1;
                Some("unexpected".into())
            }),
            None
        );
        assert_eq!(calls, 1);
    }
}
