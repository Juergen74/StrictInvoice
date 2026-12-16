use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::entries::{Entry, Source, check_all, check_path};
use crate::{Hazard, LimitKind, Limits, PackageError};

/// A checked folder on disk.
#[derive(Debug)]
pub(crate) struct Folder {
    root: PathBuf,
    entries: Vec<Entry>,
    max_file_bytes: u64,
}

impl Folder {
    /// Lists everything below the folder. Links are not followed.
    pub(crate) fn open(root: &Path, limits: &Limits) -> Result<Self, PackageError> {
        let mut entries = Vec::new();
        let mut waiting = vec![String::new()];
        while let Some(folder) = waiting.pop() {
            let place = root.join(&folder);
            let failed = |error| PackageError::io(&place, error);
            for item in fs::read_dir(&place).map_err(failed)? {
                let item = item.map_err(failed)?;
                let name = item.file_name();
                let Some(name) = name.to_str() else {
                    let name = item.path().to_string_lossy().into_owned();
                    return Err(PackageError::hazard(Hazard::Path, name));
                };
                let path = match folder.as_str() {
                    "" => name.to_owned(),
                    folder => format!("{folder}/{name}"),
                };
                check_path(&path, limits)?;
                let metadata = item.metadata().map_err(failed)?;
                let is_folder = metadata.is_dir();
                if !is_folder && !metadata.is_file() {
                    return Err(PackageError::hazard(Hazard::Link, path));
                }
                if is_folder {
                    waiting.push(path.clone());
                }
                let size = if is_folder { 0 } else { metadata.len() };
                entries.push(Entry {
                    path,
                    is_folder,
                    size,
                });
                LimitKind::Entries.check(entries.len() as u64, limits.max_entries, None)?;
            }
        }
        check_all(&entries, limits)?;
        Ok(Self {
            root: root.to_owned(),
            entries,
            max_file_bytes: limits.max_file_bytes,
        })
    }
}

impl Source for Folder {
    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn read(&mut self, number: usize) -> Result<Vec<u8>, PackageError> {
        let path = &self.entries[number].path;
        let place = self.root.join(path);
        let failed = |error| PackageError::io(&place, error);
        // The size is checked while reading, because the file can change.
        let mut bytes = Vec::new();
        let file = File::open(&place).map_err(failed)?;
        let mut content = file.take(self.max_file_bytes.saturating_add(1));
        content.read_to_end(&mut bytes).map_err(failed)?;
        LimitKind::FileBytes.check(bytes.len() as u64, self.max_file_bytes, Some(path))?;
        Ok(bytes)
    }
}
