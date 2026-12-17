//! One supplied archive or folder read as a whole, such as the KoSIT
//! configuration or a release of Schematron rules. Unlike a [`Package`](crate::Package),
//! its files are not grouped: what they are for is decided by whoever uses
//! them.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use crate::entries::Source;
use crate::version::{Evidence, versions_after};
use crate::{LimitKind, Limits, PackageError, Sha256, VersionInfo, archive, folder};

/// The endings of the files that are read. Others are listed by no one.
const ENDINGS: [&str; 4] = ["xml", "xsd", "sch", "xsl"];

/// The XML files of an archive or folder, read into memory.
#[derive(Clone, PartialEq, Eq)]
pub struct Bundle {
    /// The name of the ZIP file or folder.
    pub name: Option<String>,
    /// The hash of the ZIP file. A folder has none.
    pub archive_sha256: Option<Sha256>,
    /// The hash of a text with one line for each file read, in the order of
    /// the paths: its SHA-256, two spaces, its path and a line feed. It is the
    /// same for a ZIP file and its extracted folder.
    pub files_sha256: Sha256,
    /// The files that end in `.xml`, `.xsd`, `.sch` or `.xsl`, by their path
    /// with `/` between the parts.
    pub files: BTreeMap<String, Vec<u8>>,
    /// All paths, also those of files that were not read, for evidence of a
    /// version.
    paths: Vec<String>,
}

impl std::fmt::Debug for Bundle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bundle")
            .field("name", &self.name)
            .field("archive_sha256", &self.archive_sha256)
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

impl Bundle {
    /// Reads a ZIP file or an extracted folder, with the same checks of its
    /// entries as [`Package::open`](crate::Package::open).
    pub fn open(path: impl AsRef<Path>, limits: &Limits) -> Result<Self, PackageError> {
        let path = path.as_ref();
        let failed = |error| PackageError::io(path, error);
        let name = path.file_name().and_then(|name| name.to_str());
        let metadata = fs::metadata(path).map_err(failed)?;
        if metadata.is_dir() {
            return read(folder::Folder::open(path, limits)?, name, None);
        }
        if !metadata.is_file() {
            let kind = std::io::ErrorKind::InvalidInput;
            return Err(failed(std::io::Error::new(kind, "not a file or folder")));
        }
        let max = limits.max_archive_bytes;
        let mut bytes = Vec::new();
        let file = File::open(path).map_err(failed)?;
        let mut file = file.take(max.saturating_add(1));
        file.read_to_end(&mut bytes).map_err(failed)?;
        LimitKind::ArchiveBytes.check(bytes.len() as u64, max, None)?;
        let archive = archive::Archive::open(&bytes, limits)?;
        read(archive, name, Some(Sha256::of(&bytes)))
    }

    /// The version that follows `product` in the name of the archive or
    /// folder, or in the name of one of its files or folders, such as 1.3.16
    /// for `en16931-cii` in `en16931-cii-1.3.16.zip`.
    pub fn version_after(&self, product: &str) -> VersionInfo {
        let mut evidence = Evidence::default();
        for place in self.name.iter().chain(&self.paths) {
            for part in place.split('/') {
                for version in versions_after(part, product) {
                    evidence.add(version, format!("name of {place}"));
                }
            }
        }
        evidence.conclude()
    }
}

fn read(
    mut source: impl Source,
    name: Option<&str>,
    archive_sha256: Option<Sha256>,
) -> Result<Bundle, PackageError> {
    let mut wanted = Vec::new();
    let mut paths = Vec::new();
    for (number, entry) in source.entries().iter().enumerate() {
        if entry.is_folder {
            continue;
        }
        let path = entry.path.as_str();
        let last = path.rsplit('/').next().unwrap_or(path);
        // Made by macOS to store attributes of another file.
        if last.starts_with("._") {
            continue;
        }
        paths.push(path.to_owned());
        let ending = last.rsplit_once('.').map(|it| it.1.to_ascii_lowercase());
        if ending.is_some_and(|ending| ENDINGS.contains(&ending.as_str())) {
            wanted.push((number, path.to_owned()));
        }
    }
    let mut files = BTreeMap::new();
    for (number, path) in wanted {
        files.insert(path, source.read(number)?);
    }
    let mut list = String::new();
    for (path, bytes) in &files {
        list.push_str(&format!("{}  {path}\n", Sha256::of(bytes)));
    }
    paths.sort();
    Ok(Bundle {
        name: name.map(str::to_owned),
        archive_sha256,
        files_sha256: Sha256::of(list.as_bytes()),
        files,
        paths,
    })
}
