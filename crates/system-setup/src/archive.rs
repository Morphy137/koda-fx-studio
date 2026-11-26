//! Pure checks of a zip before it is extracted: the number of entries, the size they claim to
//! unpack to and their paths, all read from the central directory. The claimed sizes can lie,
//! so [`crate::system`] also watches what extraction really writes.

use crate::pack::{MAX_ARCHIVE_ENTRIES, MAX_UNPACKED_BYTES};

const END_SIGNATURE: &[u8] = b"PK\x05\x06";
const ENTRY_SIGNATURE: &[u8] = b"PK\x01\x02";
/// End of central directory record, without its trailing comment.
const END_LEN: usize = 22;
/// Central directory header, without the name, extra field and comment that follow it.
const ENTRY_LEN: usize = 46;
const MAX_COMMENT_LEN: usize = u16::MAX as usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveError {
    /// Not a plain zip (ZIP64 and multi-part archives included; a driver pack is neither).
    Malformed,
    TooManyEntries,
    TooLarge,
    /// A member path that is absolute, names a drive or stream, or climbs with `..`.
    UnsafePath,
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Malformed => "not a plain zip archive",
            Self::TooManyEntries => "the archive has too many entries",
            Self::TooLarge => "the archive unpacks to too much data",
            Self::UnsafePath => "the archive has a path that leaves its folder",
        })
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Whether extraction stays within the entry and size limits.
pub fn within_limits(entries: usize, bytes: u64) -> Result<(), ArchiveError> {
    if entries > MAX_ARCHIVE_ENTRIES {
        Err(ArchiveError::TooManyEntries)
    } else if bytes > MAX_UNPACKED_BYTES {
        Err(ArchiveError::TooLarge)
    } else {
        Ok(())
    }
}

/// Whether a member path can only land inside the folder it is extracted to.
pub fn is_safe_entry_name(name: &[u8]) -> bool {
    let is_separator = |byte: &u8| *byte == b'/' || *byte == b'\\';
    !name.is_empty()
        && !is_separator(&name[0])
        && !name.contains(&b':')
        && !name.contains(&0)
        && name.split(is_separator).all(|part| part != b"..")
}

/// The position of the end record: the last one whose comment reaches the end of the file.
fn find_end(zip: &[u8]) -> Option<usize> {
    let last = zip.len().checked_sub(END_LEN)?;
    let first = last.saturating_sub(MAX_COMMENT_LEN);
    (first..=last).rev().find(|&at| {
        zip[at..].starts_with(END_SIGNATURE)
            && u16_at(zip, at + 20).map(usize::from) == Some(last - at)
    })
}

/// Checks every entry of the central directory.
pub fn check_zip(zip: &[u8]) -> Result<(), ArchiveError> {
    use ArchiveError::{Malformed, UnsafePath};

    let end = find_end(zip).ok_or(Malformed)?;
    let field16 = |at| u16_at(zip, at).ok_or(Malformed);
    let field32 = |at| u32_at(zip, at).ok_or(Malformed);
    let total = field16(end + 10)?;
    let size = field32(end + 12)?;
    let offset = field32(end + 16)?;
    let single_part = field16(end + 4)? == 0 && field16(end + 6)? == 0;
    // All-ones fields mean the real values are in ZIP64 records.
    if !single_part
        || field16(end + 8)? != total
        || total == u16::MAX
        || offset == u32::MAX
        || (offset as usize).checked_add(size as usize) != Some(end)
    {
        return Err(Malformed);
    }
    within_limits(usize::from(total), 0)?;

    let mut at = offset as usize;
    let mut unpacked = 0u64;
    let mut entries = 0usize;
    while at < end {
        if !zip[at..].starts_with(ENTRY_SIGNATURE) {
            return Err(Malformed);
        }
        let claimed = field32(at + 24)?;
        if claimed == u32::MAX {
            return Err(Malformed);
        }
        let name_len = usize::from(field16(at + 28)?);
        let rest = usize::from(field16(at + 30)?) + usize::from(field16(at + 32)?);
        let name_start = at + ENTRY_LEN;
        let name = zip
            .get(name_start..name_start + name_len)
            .ok_or(Malformed)?;
        if !is_safe_entry_name(name) {
            return Err(UnsafePath);
        }
        entries += 1;
        unpacked += u64::from(claimed);
        within_limits(entries, unpacked)?;
        at = name_start + name_len + rest;
    }
    if at == end && entries == usize::from(total) {
        Ok(())
    } else {
        Err(Malformed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zip that is only a central directory: what the checks read.
    fn directory(entries: &[(&str, u32)]) -> Vec<u8> {
        let mut zip = Vec::new();
        for (name, claimed) in entries {
            let mut header = [0u8; ENTRY_LEN];
            header[..4].copy_from_slice(ENTRY_SIGNATURE);
            header[24..28].copy_from_slice(&claimed.to_le_bytes());
            header[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
            zip.extend_from_slice(&header);
            zip.extend_from_slice(name.as_bytes());
        }
        let size = zip.len() as u32;
        let count = (entries.len() as u16).to_le_bytes();
        let mut end = [0u8; END_LEN];
        end[..4].copy_from_slice(END_SIGNATURE);
        end[8..10].copy_from_slice(&count);
        end[10..12].copy_from_slice(&count);
        end[12..16].copy_from_slice(&size.to_le_bytes());
        zip.extend_from_slice(&end);
        zip
    }

    #[test]
    fn an_ordinary_pack_passes() {
        let zip = directory(&[("VBCABLE_Setup_x64.exe", 900_000), ("docs/readme.txt", 10)]);
        assert_eq!(check_zip(&zip), Ok(()));
    }

    #[test]
    fn paths_that_leave_the_folder_are_rejected() {
        for name in [
            "../evil.exe",
            "a/../../evil.exe",
            r"a\..\..\evil.exe",
            "/evil.exe",
            r"\\server\share\evil.exe",
            r"C:\evil.exe",
            "file.txt:stream",
            "..",
        ] {
            let zip = directory(&[("ok.txt", 1), (name, 1)]);
            assert_eq!(check_zip(&zip), Err(ArchiveError::UnsafePath), "{name}");
        }
        assert!(is_safe_entry_name(b"a/..b/c..txt"));
    }

    #[test]
    fn too_much_data_or_too_many_entries_are_rejected() {
        let half = (MAX_UNPACKED_BYTES / 2) as u32;
        let zip = directory(&[("a", half), ("b", half), ("c", 1)]);
        assert_eq!(check_zip(&zip), Err(ArchiveError::TooLarge));
        let many = vec![("a", 0u32); MAX_ARCHIVE_ENTRIES + 1];
        assert_eq!(
            check_zip(&directory(&many)),
            Err(ArchiveError::TooManyEntries)
        );
    }

    #[test]
    fn broken_or_dishonest_directories_are_rejected() {
        assert_eq!(check_zip(b""), Err(ArchiveError::Malformed));
        assert_eq!(check_zip(&[0u8; 100]), Err(ArchiveError::Malformed));
        // The end record counts fewer entries than the directory holds.
        let mut zip = directory(&[("a", 1), ("b", 1)]);
        let end = zip.len() - END_LEN;
        zip[end + 8] = 1;
        zip[end + 10] = 1;
        assert_eq!(check_zip(&zip), Err(ArchiveError::Malformed));
        assert_eq!(
            check_zip(&directory(&[("a", u32::MAX)])),
            Err(ArchiveError::Malformed)
        );
    }
}
