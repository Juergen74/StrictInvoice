//! Checks that apply to the entries of an archive and of a folder alike.

use std::collections::BTreeMap;

use crate::{Hazard, LimitKind, Limits, PackageError};

/// A file or folder of the package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Relative, with `/` between the parts and none at the end.
    pub(crate) path: String,
    pub(crate) is_folder: bool,
    pub(crate) size: u64,
}

/// Where the entries come from.
pub(crate) trait Source {
    fn entries(&self) -> &[Entry];
    /// Reads one file completely. The number is the index of the entry.
    fn read(&mut self, number: usize) -> Result<Vec<u8>, PackageError>;
}

pub(crate) fn check_path(path: &str, limits: &Limits) -> Result<(), PackageError> {
    LimitKind::PathBytes.check(path.len() as u64, limits.max_path_bytes, None)?;
    let depth = path.split('/').count() as u64;
    LimitKind::PathDepth.check(depth, limits.max_path_depth, Some(path))?;
    let has_drive = matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    let bad_character = path.chars().any(|c| c == '\\' || c.is_control());
    let bad_part = path.split('/').any(|part| matches!(part, "" | "." | ".."));
    if has_drive || bad_character || bad_part {
        return Err(PackageError::hazard(Hazard::Path, path));
    }
    Ok(())
}

/// Checks the entries together. Each path was checked before.
pub(crate) fn check_all(entries: &[Entry], limits: &Limits) -> Result<(), PackageError> {
    LimitKind::Entries.check(entries.len() as u64, limits.max_entries, None)?;
    let sizes = entries.iter().map(|entry| entry.size);
    let total = sizes.fold(0, u64::saturating_add);
    LimitKind::TotalBytes.check(total, limits.max_total_bytes, None)?;

    // Each path and the folders above it, without letter case. The value is the
    // path as written and whether it is a folder.
    let mut seen: BTreeMap<String, (&str, bool)> = BTreeMap::new();
    for entry in entries {
        let path = entry.path.as_str();
        let above = path.match_indices('/').map(|(end, _)| (&path[..end], true));
        for (path, is_folder) in above.chain([(path, entry.is_folder)]) {
            let earlier = seen.insert(path.to_lowercase(), (path, is_folder));
            if earlier.is_some_and(|earlier| earlier != (path, true) || !is_folder) {
                return Err(PackageError::hazard(Hazard::Conflict, path));
            }
        }
    }
    Ok(())
}

/// The folder of a path, and the last part.
pub(crate) fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}
