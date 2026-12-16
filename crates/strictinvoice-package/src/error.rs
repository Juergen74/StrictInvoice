use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Bounds for reading a package. The defaults are those of
/// `docs/ARCHITECTURE.md`, section 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Size of the ZIP file.
    pub max_archive_bytes: u64,
    /// Size of all files together, also of those that are not needed.
    pub max_total_bytes: u64,
    /// Files and folders.
    pub max_entries: u64,
    /// Parts of one path.
    pub max_path_depth: u64,
    /// Length of one path.
    pub max_path_bytes: u64,
    /// Size of one rule, schema or code-list file.
    pub max_file_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 100_000_000,
            max_total_bytes: 500_000_000,
            max_entries: 5_000,
            max_path_depth: 16,
            max_path_bytes: 1_000,
            max_file_bytes: 16_000_000,
        }
    }
}

/// The limit that was reached. The fields of [`Limits`] describe each one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitKind {
    ArchiveBytes,
    TotalBytes,
    Entries,
    PathDepth,
    PathBytes,
    FileBytes,
}

impl LimitKind {
    /// The path names the entry, if the limit is about one.
    pub(crate) fn check(
        self,
        value: u64,
        max: u64,
        path: Option<&str>,
    ) -> Result<(), PackageError> {
        if value <= max {
            return Ok(());
        }
        Err(PackageError::Limit {
            kind: self,
            max,
            path: path.map(str::to_owned),
        })
    }
}

/// Why a package is not safe to read, or can be read in more than one way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hazard {
    /// The path is absolute, leaves the package, or has a part or a character
    /// that does not mean the same everywhere.
    Path,
    /// Two entries have the same path, maybe in other letter case, or a file
    /// has the path of a folder.
    Conflict,
    /// A symbolic link or a special file.
    Link,
    Encrypted,
    /// The two headers of an entry differ, entries overlap, or the list of
    /// entries is not complete.
    Headers,
}

/// Why a package could not be loaded.
#[derive(Debug)]
pub enum PackageError {
    Io {
        path: PathBuf,
        error: io::Error,
    },
    /// Not a ZIP file, or a damaged one, or one that uses something that is not
    /// supported.
    Unreadable(String),
    /// The detail is the path of the entry, or a message for [`Hazard::Headers`].
    Unsafe {
        hazard: Hazard,
        detail: String,
    },
    Limit {
        kind: LimitKind,
        max: u64,
        path: Option<String>,
    },
    /// There is no folder with a Schematron file.
    NoResources,
}

impl PackageError {
    pub(crate) fn io(path: &Path, error: io::Error) -> Self {
        let path = path.to_owned();
        Self::Io { path, error }
    }

    pub(crate) fn hazard(hazard: Hazard, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        Self::Unsafe { hazard, detail }
    }
}

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Unreadable(reason) => write!(f, "the archive cannot be read: {reason}"),
            Self::Unsafe { hazard, detail } => {
                let reason = match hazard {
                    Hazard::Path => "a path is not safe",
                    Hazard::Conflict => "two entries have the same path",
                    Hazard::Link => "an entry is a link or a special file",
                    Hazard::Encrypted => "an entry is encrypted",
                    Hazard::Headers => "the entries contradict each other",
                };
                // Escaped, because the text comes from the package.
                write!(f, "{reason}: {}", detail.escape_debug())
            }
            Self::Limit { kind, max, path } => {
                let what = match kind {
                    LimitKind::ArchiveBytes => "bytes in the archive",
                    LimitKind::TotalBytes => "bytes in all files",
                    LimitKind::Entries => "files and folders",
                    LimitKind::PathDepth => "parts in a path",
                    LimitKind::PathBytes => "bytes in a path",
                    LimitKind::FileBytes => "bytes in a file",
                };
                write!(f, "more than {max} {what}")?;
                match path {
                    Some(path) => write!(f, ": {}", path.escape_debug()),
                    None => Ok(()),
                }
            }
            Self::NoResources => f.write_str("there is no folder with a Schematron file"),
        }
    }
}

impl std::error::Error for PackageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { error, .. } => Some(error),
            _ => None,
        }
    }
}
