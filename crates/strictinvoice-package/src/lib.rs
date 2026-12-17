//! Discovers, reads and verifies the resources of a validation package.
//!
//! [`Package::open`] takes a ZIP file or an extracted folder. It checks all
//! entries, groups the rule files, code lists and schemas of each profile, and
//! records versions and hashes. Nothing is written to disk. It never compiles
//! rules or schemas: whether they can be used is decided elsewhere.
//!
//! [`Bundle::open`] reads an archive or folder whose files are not grouped,
//! such as a KoSIT configuration or a release of Schematron rules.

mod archive;
mod bundle;
mod discover;
mod entries;
mod error;
mod folder;
mod hash;
mod version;

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

pub use bundle::Bundle;
pub use discover::{Resource, ResourceGroup, Role};
pub use error::{Hazard, LimitKind, Limits, PackageError};
pub use hash::Sha256;
pub use version::VersionInfo;

/// The resources of a validation package, read into memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// The release of the package. Only file and folder names state it.
    pub release: VersionInfo,
    /// The hash of the ZIP file. A folder has none.
    pub archive_sha256: Option<Sha256>,
    /// One for each folder with a Schematron file, in the order of the paths.
    pub groups: Vec<ResourceGroup>,
    /// Folders with schemas, but without a Schematron file. They are not read.
    pub unused_folders: Vec<String>,
}

impl Package {
    /// Reads a ZIP file or an extracted folder.
    pub fn open(path: impl AsRef<Path>, limits: &Limits) -> Result<Self, PackageError> {
        let path = path.as_ref();
        let failed = |error| PackageError::io(path, error);
        let name = path.file_name().and_then(|name| name.to_str());
        let metadata = fs::metadata(path).map_err(failed)?;
        if metadata.is_dir() {
            return discover::discover(folder::Folder::open(path, limits)?, name, None);
        }
        if !metadata.is_file() {
            let kind = std::io::ErrorKind::InvalidInput;
            return Err(failed(std::io::Error::new(kind, "not a file or folder")));
        }
        // The size is checked while reading, because the file can change.
        let max = limits.max_archive_bytes;
        let mut bytes = Vec::new();
        let file = File::open(path).map_err(failed)?;
        let mut file = file.take(max.saturating_add(1));
        file.read_to_end(&mut bytes).map_err(failed)?;
        Self::read_zip(&bytes, name, limits)
    }

    /// Reads a ZIP file from memory.
    pub fn from_zip(bytes: &[u8], limits: &Limits) -> Result<Self, PackageError> {
        Self::read_zip(bytes, None, limits)
    }

    fn read_zip(bytes: &[u8], name: Option<&str>, limits: &Limits) -> Result<Self, PackageError> {
        LimitKind::ArchiveBytes.check(bytes.len() as u64, limits.max_archive_bytes, None)?;
        let archive = archive::Archive::open(bytes, limits)?;
        discover::discover(archive, name, Some(Sha256::of(bytes)))
    }
}
