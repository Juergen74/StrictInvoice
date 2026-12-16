//! Loads the official package from a ZIP file, a renamed one, one with another
//! root folder, and an extracted folder. Skipped with a message when no package
//! is supplied.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use strictinvoice_package::{Limits, Package, ResourceGroup, Role, VersionInfo};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

const VARIABLE: &str = "STRICTINVOICE_ZUGFERD_PACKAGE";
/// As in `docs/ARCHITECTURE.md`, section 9.
const ARCHIVE: &str = "4d35c28b486de495b9db58581b1e5b5e38eeaf83b409e813bd8fe1ace7f7d72e";
/// Folder of each profile, and the hash of its files.
const GROUPS: [(&str, &str); 5] = [
    (
        "0_Factur-X_1.09.2_MINIMUM",
        "a490a854cb9c4d11b51a429d9b181df85515440fe9f3d9cb3c170652cdef132a",
    ),
    (
        "1_Factur-X_1.09.2_BASICWL",
        "185f64f31f42e23b50e9802473526012e190413827ebe6e3c1454e818b8d5ba0",
    ),
    (
        "2_Factur-X_1.09.2_BASIC",
        "235451f88f9cdf885f1d5c25953333910463ca1906ebeeb7a44f8ba74e6863a2",
    ),
    (
        "3_Factur-X_1.09.2_EN16931",
        "9270a1ff634972682ced9f8048978295b3647c6814c1de51c03e50b00f4dcf9d",
    ),
    (
        "4_Factur-X_1.09.2_EXTENDED",
        "c67407ab93fbce91053f8e3e785f8b8f45957414f583ae0bae635872aa6d03ee",
    ),
];

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let Some(path) = std::env::var_os(VARIABLE) else {
        println!("SKIPPED official_archive: {VARIABLE} is not set");
        return ExitCode::SUCCESS;
    };
    match run(Path::new(&path)) {
        Ok(files) => {
            println!("ok official_archive: 4 forms, 5 profiles, {files} files");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FAILED official_archive: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: &Path) -> Result<usize> {
    let limits = Limits::default();
    let package = Package::open(path, &limits)?;
    let archive = package.archive_sha256.map(|hash| hash.to_string());
    equal("archive hash", &archive.as_deref(), &Some(ARCHIVE))?;
    let files = check(&package)?;
    equal("unused", &package.unused_folders.len(), &1)?;

    // Extracted by the crate that wrote nothing until here, in its own folder.
    let work = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("official_archive");
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    let extracted = work.join("extracted");
    fs::create_dir_all(&extracted)?;
    let bytes = fs::read(path)?;
    let renamed = work.join("renamed.zip");
    fs::write(&renamed, &bytes)?;
    let mut moved = ZipWriter::new(Cursor::new(Vec::new()));
    let mut zip = ZipArchive::new(Cursor::new(&bytes))?;
    for number in 0..zip.len() {
        let mut entry = zip.by_index(number)?;
        let name = entry.name()?.into_owned();
        if entry.is_dir() {
            fs::create_dir_all(extracted.join(name))?;
            continue;
        }
        let mut content = Vec::new();
        entry.read_to_end(&mut content)?;
        moved.start_file(format!("Root/{name}"), SimpleFileOptions::default())?;
        moved.write_all(&content)?;
        fs::write(extracted.join(name), content)?;
    }
    let moved = Package::from_zip(&moved.finish()?.into_inner(), &limits)?;
    let renamed = Package::open(&renamed, &limits)?;
    let extracted = Package::open(&extracted, &limits)?;
    for other in [&renamed, &moved, &extracted] {
        check(other)?;
        equal("groups", &other.groups, &package.groups)?;
    }
    equal(
        "archive hash",
        &renamed.archive_sha256,
        &package.archive_sha256,
    )?;
    equal("hash of a folder", &extracted.archive_sha256, &None)?;
    fs::remove_dir_all(&work)?;
    Ok(files)
}

fn check(package: &Package) -> Result<usize> {
    let is = |found: &VersionInfo, expected: &str| match found {
        VersionInfo::Known { value, .. } => equal("version", &value.as_str(), &expected),
        VersionInfo::Unknown { .. } => Err(format!("{found:?}, not {expected}").into()),
    };
    is(&package.release, "2.5.2")?;
    let found: Vec<_> = package.groups.iter().map(summary).collect();
    let expected = GROUPS.map(|(folder, hash)| (folder.to_owned(), hash.to_owned()));
    equal("profiles", &found.as_slice(), &expected.as_slice())?;
    for group in &package.groups {
        is(&group.schema_version, "1.09.2")?;
        is(&group.release_date, "2026-08-04")?;
        is(&group.effective_date, "2026-09-01")?;
        let count = |role| group.resources.iter().filter(|it| it.role == role).count();
        let counts = [Role::Schematron, Role::CodeList, Role::Schema].map(count);
        equal("files", &counts, &[1, 1, 4])?;
    }
    Ok(package.groups.iter().map(|it| it.resources.len()).sum())
}

fn summary(group: &ResourceGroup) -> (String, String) {
    (group.folder.clone(), group.sha256.to_string())
}

fn equal<T: PartialEq + std::fmt::Debug>(what: &str, found: &T, expected: &T) -> Result<()> {
    if found == expected {
        return Ok(());
    }
    Err(format!("{what}: {found:?}, not {expected:?}").into())
}
