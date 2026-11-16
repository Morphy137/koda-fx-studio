//! Executable icon extraction for non-real-time worker threads.
//!
//! Uses ExtractIconExW and Windows Imaging Component, without GDI bitmaps.
//! Results are cached by exact executable path with bounded storage.
//!
//! API references:
//! - <https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-extracticonexw>
//! - <https://learn.microsoft.com/en-us/windows/win32/api/wincodec/nn-wincodec-iwicimagingfactory>
//! - <https://learn.microsoft.com/en-us/windows/win32/api/combaseapi/nf-combaseapi-coinitializeex>
//! - <https://learn.microsoft.com/en-us/windows/win32/api/combaseapi/nf-combaseapi-createstreamonhglobal>

use std::{
    collections::HashMap,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::HGLOBAL,
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_ContainerFormatPng, IWICImagingFactory,
            WICBitmapEncoderNoCache,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize, STREAM_SEEK_END, STREAM_SEEK_SET,
            StructuredStorage::CreateStreamOnHGlobal,
        },
        UI::{
            Shell::ExtractIconExW,
            WindowsAndMessaging::{DestroyIcon, HICON},
        },
    },
    core::PCWSTR,
};

/// In-memory cache. Extraction and encoding may block; never call from an audio callback.
#[derive(Default)]
pub struct IconCache {
    icons: HashMap<PathBuf, Option<Vec<u8>>>,
}

impl IconCache {
    /// Returns a PNG for an executable, or None if extraction/encoding fails.
    /// Both successful and failed extractions are cached until invalidated.
    pub fn get(&mut self, path: &Path) -> Option<Vec<u8>> {
        if let Some(icon) = self.icons.get(path) {
            return icon.clone();
        }
        if self.icons.len() >= 256 {
            self.clear();
        }
        let icon = extract(path);
        self.icons.insert(path.to_owned(), icon.clone());
        icon
    }

    /// Discards cached icons, for example after an application update.
    pub fn clear(&mut self) {
        self.icons.clear();
    }
}

struct OwnedIcon(HICON);
impl Drop for OwnedIcon {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}

struct ComGuard(bool);
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn extract(path: &Path) -> Option<Vec<u8>> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if wide[..wide.len() - 1].contains(&0) {
        return None;
    }
    unsafe {
        // A pre-existing STA is usable as-is; do not uninitialize someone else's apartment.
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let initialized = init.is_ok();
        if !initialized && init.0 != 0x80010106_u32 as i32 {
            return None;
        }
        let _com = ComGuard(initialized);
        let mut icon = HICON::default();
        if ExtractIconExW(PCWSTR(wide.as_ptr()), 0, Some(&mut icon), None, 1) != 1
            || icon.is_invalid()
        {
            return None;
        }
        let icon = OwnedIcon(icon);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let bitmap = factory.CreateBitmapFromHICON(icon.0).ok()?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).ok()?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .ok()?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache).ok()?;
        let mut frame = None;
        encoder
            .CreateNewFrame(&mut frame, std::ptr::null_mut())
            .ok()?;
        let frame = frame?;
        frame.Initialize(None).ok()?;
        frame.WriteSource(&bitmap, std::ptr::null()).ok()?;
        frame.Commit().ok()?;
        encoder.Commit().ok()?;
        let mut size = 0;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut size)).ok()?;
        let size = u32::try_from(size).ok()?;
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let mut png = vec![0; size as usize];
        let mut read = 0;
        stream
            .Read(png.as_mut_ptr().cast(), size, Some(&mut read))
            .ok()
            .ok()?;
        if read != size {
            return None;
        }
        Some(png)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_failure_until_explicitly_cleared() {
        let path =
            std::env::temp_dir().join(format!("routing-icon-missing-{}.exe", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut cache = IconCache::default();
        assert!(cache.get(&path).is_none());
        std::fs::copy(r"C:\Windows\explorer.exe", &path).unwrap();
        assert!(cache.get(&path).is_none());
        cache.clear();
        assert!(cache.get(&path).is_some());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn cache_retains_icon_after_source_is_removed() {
        let path = std::env::temp_dir().join(format!("routing-icon-{}.exe", std::process::id()));
        std::fs::copy(r"C:\Windows\explorer.exe", &path).unwrap();
        let mut cache = IconCache::default();
        let first = cache.get(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(cache.get(&path), Some(first));
        cache.clear();
        assert!(cache.get(&path).is_none());
    }

    #[test]
    fn extracts_png_from_windows_explorer() {
        let path = std::path::Path::new(r"C:\Windows\explorer.exe");
        let mut cache = IconCache::default();
        let png = cache.get(path).expect("Explorer has an icon");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    }
}
