use std::io::{Cursor, Read};

use zip::ZipArchive;
use zip::result::ZipError;

use crate::entries::{Entry, Source, check_all, check_path};
use crate::{Hazard, LimitKind, Limits, PackageError};

/// The types of a file in a Unix mode.
const FILE_TYPE: u32 = 0o170_000;
const FOLDER: u32 = 0o040_000;
const REGULAR: u32 = 0o100_000;

/// A checked ZIP file in memory.
#[derive(Debug)]
pub(crate) struct Archive<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    entries: Vec<Entry>,
    max_file_bytes: u64,
}

impl<'a> Archive<'a> {
    pub(crate) fn open(bytes: &'a [u8], limits: &Limits) -> Result<Self, PackageError> {
        // The list of entries is built in memory before it can be checked.
        // Without ZIP64 it has at most 65,535 entries.
        if is_zip64(bytes) {
            return Err(PackageError::Unreadable("ZIP64 is not supported".into()));
        }
        let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(unreadable)?;
        if zip.has_duplicate_names() {
            return Err(PackageError::hazard(Hazard::Conflict, "in the archive"));
        }
        let mut entries = Vec::with_capacity(zip.len());
        for number in 0..zip.len() {
            // Without reading the content, which also works if it is encrypted.
            let entry = zip.by_index_data(number).map_err(unreadable)?;
            let name = entry.name().map_err(unreadable)?;
            let path = name.strip_suffix('/').unwrap_or(&name);
            check_path(path, limits)?;
            let is_folder = entry.is_dir();
            let expected = if is_folder { FOLDER } else { REGULAR };
            let file_type = entry.unix_mode().unwrap_or(0) & FILE_TYPE;
            if file_type != 0 && file_type != expected {
                return Err(PackageError::hazard(Hazard::Link, path));
            }
            if entry.encrypted() {
                return Err(PackageError::hazard(Hazard::Encrypted, path));
            }
            entries.push(Entry {
                path: path.to_owned(),
                is_folder,
                size: entry.size(),
            });
        }
        check_all(&entries, limits)?;
        // Also finds entries that overlap or are missing in the list.
        zip.validate_header_consistency()
            .map_err(|error| PackageError::hazard(Hazard::Headers, error.to_string()))?;
        Ok(Self {
            zip,
            entries,
            max_file_bytes: limits.max_file_bytes,
        })
    }
}

impl Source for Archive<'_> {
    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn read(&mut self, number: usize) -> Result<Vec<u8>, PackageError> {
        let mut file = self.zip.by_index(number).map_err(unreadable)?;
        let path = file.name().map_err(unreadable)?.into_owned();
        let size = file.size();
        LimitKind::FileBytes.check(size, self.max_file_bytes, Some(&path))?;
        let damaged = |reason: &str| PackageError::Unreadable(format!("{path}: {reason}"));
        // One byte more than stated shows that the stated size is wrong. The
        // checksum is checked at the end of the content.
        let mut bytes = Vec::new();
        let mut content = file.by_ref().take(size.saturating_add(1));
        let read = content.read_to_end(&mut bytes);
        read.map_err(|error| damaged(&error.to_string()))?;
        if bytes.len() as u64 != size {
            return Err(damaged("the size is not the stated one"));
        }
        Ok(bytes)
    }
}

/// Whether an end record has the locator of ZIP64 directly before it. The end
/// record is followed by a comment of at most 65,535 bytes.
fn is_zip64(bytes: &[u8]) -> bool {
    let tail = &bytes[bytes.len().saturating_sub(66_000)..];
    let mut windows = tail.windows(24);
    windows.any(|it| it.starts_with(b"PK\x06\x07") && it.ends_with(b"PK\x05\x06"))
}

fn unreadable(error: ZipError) -> PackageError {
    PackageError::Unreadable(error.to_string())
}
