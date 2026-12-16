//! Packages written for this project, with the layout of an official one.
#![allow(clippy::panic, clippy::expect_used)]

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use strictinvoice_package::{
    Hazard, LimitKind, Limits, Package, PackageError, ResourceGroup, Role, VersionInfo,
};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const XSD: &str = "<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema'/>";
const CODES: &str = "<!-- Version: 1.2.3 --><codes/>";

fn rules(version: &str) -> String {
    format!(
        "<?xml version='1.0'?>\n<!-- About this file\n     Version: {version}\n     Release date: 2030-01-02\n     Effective date: 2030-02-03\n-->\n<schema xmlns='http://purl.oclc.org/dsdl/schematron'><title>Rules for Factur-X; {version}; A</title></schema>"
    )
}

/// Two profiles, one folder without rules, and files that are not needed.
fn files() -> Vec<(String, Vec<u8>)> {
    let files = [
        ("Docs/ZUGFeRD_2.9.1_Manual.pdf", "manual".to_owned()),
        ("Examples/one.xml", "<invoice/>".to_owned()),
        ("Schema/1_Factur-X_1.2.3_A/a.sch", rules("1.2.3")),
        ("Schema/1_Factur-X_1.2.3_A/a_codes.xml", CODES.to_owned()),
        ("Schema/1_Factur-X_1.2.3_A/a.xsd", XSD.to_owned()),
        ("Schema/1_Factur-X_1.2.3_A/a.xlsx", "table".to_owned()),
        ("Schema/1_Factur-X_1.2.3_A/_XSLT/a.xslt", "<x/>".to_owned()),
        (
            "Schema/1_Factur-X_1.2.3_A/_XSLT/a_codes.xml",
            CODES.to_owned(),
        ),
        ("Schema/2_Factur-X_1.2.3_B/b.SCH", rules("1.2.3")),
        ("Schema/2_Factur-X_1.2.3_B/b.xsd", XSD.to_owned()),
        ("Schema/3_Other/c.xsd", XSD.to_owned()),
    ];
    let files = files.into_iter();
    files
        .map(|(path, text)| (path.to_owned(), text.into_bytes()))
        .collect()
}

fn replace(files: &mut [(String, Vec<u8>)], path: &str, text: &str) {
    let file = files.iter_mut().find(|file| file.0 == path);
    file.expect("the file").1 = text.as_bytes().to_vec();
}

fn deflated() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)
}

fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in files {
        zip.start_file(path.as_str(), deflated()).expect("start");
        zip.write_all(bytes).expect("write");
    }
    zip.finish().expect("finish").into_inner()
}

/// A small package with one more file.
fn zip_with(path: &str) -> Vec<u8> {
    let file = |path: &str, text: String| (path.to_owned(), text.into_bytes());
    zip(&[file("S/a/a.sch", rules("1.2.3")), file(path, "x".into())])
}

/// An empty folder for one test.
fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if path.exists() {
        fs::remove_dir_all(&path).expect("remove");
    }
    fs::create_dir_all(&path).expect("create");
    path
}

fn extract(files: &[(String, Vec<u8>)], root: &Path) {
    for (path, bytes) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("create");
        fs::write(path, bytes).expect("write");
    }
}

fn load(zip: &[u8]) -> Result<Package, PackageError> {
    Package::from_zip(zip, &Limits::default())
}

fn loaded(zip: &[u8]) -> Package {
    load(zip).unwrap_or_else(|error| panic!("{error}"))
}

fn known(value: &str, evidence: &[&str]) -> VersionInfo {
    VersionInfo::Known {
        value: value.into(),
        evidence: evidence.iter().map(|it| (*it).to_owned()).collect(),
    }
}

fn unknown(candidates: &[&str]) -> VersionInfo {
    VersionInfo::Unknown {
        candidates: candidates.iter().map(|it| (*it).to_owned()).collect(),
    }
}

#[track_caller]
fn assert_unsafe(result: Result<Package, PackageError>, expected: Hazard) {
    match result {
        Err(PackageError::Unsafe { hazard, .. }) if hazard == expected => {}
        other => panic!("{other:?}, not {expected:?}"),
    }
}

#[track_caller]
fn assert_limit(result: Result<Package, PackageError>, expected: LimitKind) {
    match result {
        Err(PackageError::Limit { kind, .. }) if kind == expected => {}
        other => panic!("{other:?}, not {expected:?}"),
    }
}

#[test]
fn finds_the_files_of_each_profile() {
    let package = loaded(&zip(&files()));
    let names = |group: &ResourceGroup| -> Vec<_> {
        let resources = group.resources.iter();
        resources.map(|it| (it.name.clone(), it.role)).collect()
    };
    let [a, b] = package.groups.as_slice() else {
        panic!("{package:?}");
    };
    assert_eq!(a.folder, "1_Factur-X_1.2.3_A");
    assert_eq!(a.title.as_deref(), Some("Rules for Factur-X; 1.2.3; A"));
    let expected = [
        ("a.sch".to_owned(), Role::Schematron),
        ("a.xsd".to_owned(), Role::Schema),
        ("a_codes.xml".to_owned(), Role::CodeList),
    ];
    assert_eq!(names(a), expected);
    assert_eq!(a.resources[2].bytes, CODES.as_bytes());
    assert_eq!(b.folder, "2_Factur-X_1.2.3_B");
    let expected = [
        ("b.SCH".to_owned(), Role::Schematron),
        ("b.xsd".to_owned(), Role::Schema),
    ];
    assert_eq!(names(b), expected);
    assert_eq!(package.unused_folders, ["Schema/3_Other"]);
}

#[test]
fn versions_come_with_their_evidence() {
    let package = loaded(&zip(&files()));
    let release = known("2.9.1", &["name of Docs/ZUGFeRD_2.9.1_Manual.pdf"]);
    assert_eq!(package.release, release);
    let a = &package.groups[0];
    let evidence = [
        "name of 1_Factur-X_1.2.3_A",
        "comment in a.sch",
        "title in a.sch",
        "comment in a_codes.xml",
    ];
    assert_eq!(a.schema_version, known("1.2.3", &evidence));
    assert_eq!(a.release_date, known("2030-01-02", &["comment in a.sch"]));
    assert_eq!(a.effective_date, known("2030-02-03", &["comment in a.sch"]));
}

#[test]
fn conflicting_or_missing_evidence_gives_unknown() {
    let mut files = files();
    files.push(("Docs/zugferd 2.8.pdf".into(), Vec::new()));
    replace(
        &mut files,
        "Schema/1_Factur-X_1.2.3_A/a.sch",
        &rules("1.2.4"),
    );
    let package = loaded(&zip(&files));
    assert_eq!(package.release, unknown(&["2.8", "2.9.1"]));
    // The other profile is not affected.
    assert_eq!(
        package.groups[0].schema_version,
        unknown(&["1.2.3", "1.2.4"])
    );
    assert!(matches!(
        package.groups[1].schema_version,
        VersionInfo::Known { .. }
    ));

    // No number, no point, a longer word, and text outside a comment.
    let rules = "<s>Version: 1.2</s>".to_owned();
    let names = [
        "ZUGFeRD.pdf",
        "ZUGFeRD_2.pdf",
        "ZUGFeRD2.1.pdf",
        "ZUGFeRD_2.1b.pdf",
    ];
    let mut files: Vec<_> = names.map(|name| (name.to_owned(), Vec::new())).into();
    files.push(("S/a/Factur-X.sch".into(), rules.into_bytes()));
    let package = loaded(&zip(&files));
    assert_eq!(package.release, unknown(&[]));
    let a = &package.groups[0];
    assert_eq!(
        [&a.schema_version, &a.release_date, &a.effective_date],
        [&unknown(&[]); 3]
    );
}

#[test]
fn the_same_content_has_the_same_resource_hash() {
    let files = files();
    let bytes = zip(&files);
    let package = loaded(&bytes);
    let hashes = |package: &Package| -> Vec<_> {
        let groups = package.groups.iter();
        groups.map(|it| (it.folder.clone(), it.sha256)).collect()
    };
    let expected = hashes(&package);

    let root = folder("same_content");
    let path = root.join("other name.zip");
    fs::write(&path, &bytes).expect("write");
    let renamed = Package::open(&path, &Limits::default()).expect("a ZIP");
    assert_eq!(renamed, package);

    let moved = files
        .iter()
        .map(|(path, bytes)| (format!("Extra/{path}"), bytes.clone()));
    let moved = loaded(&zip(&moved.collect::<Vec<_>>()));
    assert_eq!(hashes(&moved), expected);
    assert_ne!(moved.archive_sha256, package.archive_sha256);

    extract(&files, &root.join("extracted"));
    let extracted = Package::open(root.join("extracted"), &Limits::default()).expect("a folder");
    assert_eq!(extracted.groups, package.groups);
    assert_eq!(extracted.unused_folders, package.unused_folders);
    assert_eq!(extracted.release, package.release);
    assert_eq!(extracted.archive_sha256, None);

    // Only the profile with the changed file gets another hash.
    let mut changed = files.clone();
    replace(
        &mut changed,
        "Schema/1_Factur-X_1.2.3_A/a.xsd",
        &format!("{XSD} "),
    );
    let changed = hashes(&loaded(&zip(&changed)));
    assert_ne!(changed[0], expected[0]);
    assert_eq!(changed[1], expected[1]);
}

#[test]
fn the_hashes_can_be_made_with_other_tools() {
    let file = |path: &str, text: &str| (path.to_owned(), text.as_bytes().to_vec());
    let package = loaded(&zip(&[
        file("S/a/a.sch", "<a/>"),
        file("S/a/b.xsd", "<b/>"),
    ]));
    let group = &package.groups[0];
    // printf '<a/>' | shasum -a 256, and so on. The last one is the hash of the
    // two lines that `shasum -a 256 a/a.sch a/b.xsd` prints.
    assert_eq!(
        group.resources[0].sha256.to_string(),
        "29114363f749a0226b6988dda3ca2492a954117ab6b5f382706c20300dabc079"
    );
    assert_eq!(
        group.resources[1].sha256.to_string(),
        "c5a1c182c87ac852d7d4621a27899d9d002b02dd501be9355d1fc4f58e9ccc7f"
    );
    assert_eq!(
        group.sha256.to_string(),
        "38a094984d6d1dc5acb06ae88323bf76c86c746d79d06dbf98f157b425a385ac"
    );
}

#[test]
fn the_name_of_the_package_is_evidence() {
    let root = folder("name_is_evidence");
    let path = root.join("ZUGFeRD_2.7_DE.zip");
    fs::write(&path, zip_with("x.txt")).expect("write");
    let package = Package::open(&path, &Limits::default()).expect("a ZIP");
    assert_eq!(
        package.release,
        known("2.7", &["name of ZUGFeRD_2.7_DE.zip"])
    );
}

#[test]
fn attribute_files_of_macos_change_nothing() {
    let mut files = files();
    let package = loaded(&zip(&files));
    assert!(matches!(&package.release, VersionInfo::Known { value, .. } if value == "2.9.1"));
    for path in [
        "._ZUGFeRD_9.9_metadata",
        "Docs/._ZUGFeRD_9.8.pdf",
        // Only the folder states a version here.
        "__MACOSX/ZUGFeRD_9.7/._a.pdf",
        "._ZUGFeRD_9.6/a.pdf",
        "Schema/1_Factur-X_1.2.3_A/._Factur-X_9.5.sch",
        "Schema/1_Factur-X_1.2.3_A/._a.xsd",
        "Schema/4_Factur-X_9.4_D/._d.sch",
    ] {
        files.push((path.to_owned(), rules("9.9").into_bytes()));
    }
    let root = folder("attribute_files");
    extract(&files, &root);
    let in_folder = Package::open(&root, &Limits::default()).expect("a folder");
    for other in [loaded(&zip(&files)), in_folder] {
        assert_eq!(other.release, package.release);
        // Also the resources, their hashes and the evidence of each profile.
        assert_eq!(other.groups, package.groups);
        assert_eq!(other.unused_folders, package.unused_folders);
    }
}

#[test]
fn a_profile_with_a_broken_file_stays_visible() {
    let mut files = files();
    replace(&mut files, "Schema/1_Factur-X_1.2.3_A/a.sch", "<schema");
    replace(&mut files, "Schema/1_Factur-X_1.2.3_A/a.xsd", "<other/>");
    replace(&mut files, "Schema/1_Factur-X_1.2.3_A/a_codes.xml", "");
    let package = loaded(&zip(&files));
    assert_eq!(package.groups.len(), 2);
    let roles: Vec<_> = package.groups[0]
        .resources
        .iter()
        .map(|it| it.role)
        .collect();
    assert_eq!(roles, [Role::Schematron, Role::Schema, Role::CodeList]);
}

#[test]
fn the_content_tells_what_an_xml_file_is() {
    let file = |path: &str, text: &str| (path.to_owned(), text.as_bytes().to_vec());
    let package = loaded(&zip(&[
        file("a.sch", &rules("1.2.3")),
        file("b.xml", &rules("1.2.3")),
        file("c.xml", XSD),
        file("d.xml", "<schema/>"),
        file("._a.sch", "attributes of macOS"),
        file("__MACOSX/x/._a.sch", "attributes of macOS"),
    ]));
    let [group] = package.groups.as_slice() else {
        panic!("{package:?}");
    };
    assert_eq!(group.folder, "");
    let roles: Vec<_> = group.resources.iter().map(|it| it.role).collect();
    let expected = [
        Role::Schematron,
        Role::Schematron,
        Role::Schema,
        Role::CodeList,
    ];
    assert_eq!(roles, expected);
}

#[test]
fn a_package_without_rules_is_refused() {
    for path in ["a.xsd", "a.xml", "sch", "a.sch/a.txt"] {
        let bytes = zip(&[(path.to_owned(), XSD.into())]);
        assert!(
            matches!(load(&bytes), Err(PackageError::NoResources)),
            "{path}"
        );
    }
}

#[test]
fn unsafe_paths_are_refused() {
    for path in [
        "../x", "a/../x", "a/..", "/x", "a//x", "./x", "a/./x", "C:/x", "c:x", "a\\x", "a\nx",
        "a\0x",
    ] {
        // The writer may correct a path, so another one of the same length is
        // replaced in the finished file.
        let place = "#".repeat(path.len());
        let bytes = patch(&zip_with(&place), place.as_bytes(), path.as_bytes());
        assert_unsafe(load(&bytes), Hazard::Path);
    }
    for path in ["a..b", "...", "a b", "ab:c", "ä", "-x"] {
        loaded(&zip_with(path));
    }
}

/// Replaces all places. Both texts have the same length.
fn patch(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let mut bytes = bytes.to_vec();
    let mut found = 0;
    for at in 0..=bytes.len() - from.len() {
        if bytes[at..].starts_with(from) {
            bytes[at..at + from.len()].copy_from_slice(to);
            found += 1;
        }
    }
    assert!(found > 0, "{from:?}");
    bytes
}

#[test]
fn two_entries_with_the_same_path_are_refused() {
    let duplicate = patch(&zip_with("S/a/b.sch"), b"b.sch", b"a.sch");
    assert_unsafe(load(&duplicate), Hazard::Conflict);
    for path in ["S/a/A.sch", "s/a/b.sch", "S/a/a.sch/x", "S/a", "S"] {
        assert_unsafe(load(&zip_with(path)), Hazard::Conflict);
    }
    loaded(&zip_with("S/ab"));
}

#[test]
fn links_and_encrypted_entries_are_refused() {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.add_symlink("a.sch", "/etc/passwd", deflated())
        .expect("add");
    let bytes = zip.finish().expect("finish").into_inner();
    assert_unsafe(load(&bytes), Hazard::Link);
    // A pipe: the type of the file is the upper half of the Unix mode.
    let pipe = patch(&bytes, &[0xFF, 0xA1], &[0xFF, 0x11]);
    assert_unsafe(load(&pipe), Hazard::Link);

    // The first flag of both headers of each entry.
    let mut bytes = zip_with("x");
    for at in 0..bytes.len() - 8 {
        if bytes[at..].starts_with(b"PK\x03\x04") {
            bytes[at + 6] |= 1;
        }
        if bytes[at..].starts_with(b"PK\x01\x02") {
            bytes[at + 8] |= 1;
        }
    }
    assert_unsafe(load(&bytes), Hazard::Encrypted);
}

#[cfg(unix)]
#[test]
fn links_in_a_folder_are_refused() {
    let root = folder("links_in_a_folder");
    extract(&files(), &root.join("real"));
    std::os::unix::fs::symlink(root.join("real"), root.join("link")).expect("link");
    assert_unsafe(Package::open(&root, &Limits::default()), Hazard::Link);
    // The package itself may be reached through one.
    assert!(Package::open(root.join("link"), &Limits::default()).is_ok());
}

/// The position of the central directory, from the end record.
fn directory(bytes: &[u8]) -> usize {
    let at = bytes.len() - 22 + 16;
    let start = bytes[at..at + 4].try_into().expect("four bytes");
    u32::from_le_bytes(start) as usize
}

#[test]
fn contradicting_headers_are_refused() {
    let bytes = zip_with("S/a/b.xsd");
    let start = directory(&bytes);
    // Another name in front of the content than in the list of entries.
    let mut other_name = patch(&bytes[..start], b"b.xsd", b"c.xsd");
    other_name.extend(&bytes[start..]);
    assert_unsafe(load(&other_name), Hazard::Headers);

    // The list states one entry less, as when the count is too large for it.
    let mut hidden = bytes.clone();
    let end = hidden.len() - 22;
    hidden[end + 8] = 1;
    hidden[end + 10] = 1;
    assert_unsafe(load(&hidden), Hazard::Headers);

    // Both entries use the content of the first one.
    let mut shared = bytes;
    let at = |bytes: &[u8], nth| {
        let found = (start..bytes.len()).filter(|at| bytes[*at..].starts_with(b"PK\x01\x02"));
        found.clone().nth(nth).expect("an entry")
    };
    let second = at(&shared, 1);
    shared[second + 42..second + 46].fill(0);
    assert_unsafe(load(&shared), Hazard::Headers);
}

#[test]
fn damaged_content_is_refused() {
    let content = rules("1.2.3");
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("a.sch", options).expect("start");
    zip.write_all(content.as_bytes()).expect("write");
    let bytes = zip.finish().expect("finish").into_inner();
    loaded(&bytes);
    let bytes = patch(&bytes, b"About", b"Above");
    assert!(matches!(load(&bytes), Err(PackageError::Unreadable(_))));
}

#[test]
fn content_that_has_not_the_stated_size_is_refused() {
    // 10 million bytes that state to be fewer or more, in both headers.
    let size = 10_000_000_u32;
    let bytes = zip(&[("a.sch".to_owned(), vec![b' '; size as usize])]);
    assert!(bytes.len() < 100_000);
    loaded(&bytes);
    for stated in [1_000, size - 1, size + 1, 15_000_000_u32] {
        let bytes = patch(&bytes, &size.to_le_bytes(), &stated.to_le_bytes());
        match load(&bytes) {
            Err(PackageError::Unreadable(reason)) => assert!(reason.contains("a.sch"), "{reason}"),
            other => panic!("{stated}: {other:?}"),
        }
    }
}

#[test]
fn other_input_is_not_an_archive() {
    for bytes in [&b""[..], b"PK", b"<a/>", &[0; 100_000]] {
        assert!(matches!(load(bytes), Err(PackageError::Unreadable(_))));
    }
    let missing = Package::open("does/not/exist", &Limits::default());
    assert!(matches!(missing, Err(PackageError::Io { .. })));
}

#[test]
fn zip64_is_refused() {
    let mut bytes = zip_with("x");
    let end = bytes.split_off(bytes.len() - 22);
    bytes.extend(b"PK\x06\x07");
    bytes.extend([0; 16]);
    bytes.extend(end);
    match load(&bytes) {
        Err(PackageError::Unreadable(reason)) => assert!(reason.contains("ZIP64"), "{reason}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn each_limit_holds_for_archives_and_folders() {
    let files = files();
    let bytes = zip(&files);
    let root = folder("limits");
    extract(&files, &root);
    let total: usize = files.iter().map(|file| file.1.len()).sum();
    let longest = files.iter().map(|file| file.0.len()).max().expect("a path");
    let largest = rules("1.2.3").len();
    let default = Limits::default();
    let in_zip = |limits: &Limits| Package::from_zip(&bytes, limits);
    let in_folder = |limits: &Limits| Package::open(&root, limits);

    let set = |max| Limits {
        max_archive_bytes: max,
        ..default
    };
    assert!(in_zip(&set(bytes.len() as u64)).is_ok());
    assert_limit(
        in_zip(&set(bytes.len() as u64 - 1)),
        LimitKind::ArchiveBytes,
    );
    let path = folder("limits_zip").join("a.zip");
    fs::write(&path, &bytes).expect("write");
    assert!(Package::open(&path, &set(bytes.len() as u64)).is_ok());
    assert_limit(Package::open(&path, &set(1)), LimitKind::ArchiveBytes);

    // The ZIP has no entries for folders. There are seven on disk.
    let set = |max| Limits {
        max_entries: max,
        ..default
    };
    assert!(in_zip(&set(11)).is_ok());
    assert_limit(in_zip(&set(10)), LimitKind::Entries);
    assert!(in_folder(&set(18)).is_ok());
    assert_limit(in_folder(&set(17)), LimitKind::Entries);

    type Set = fn(u64) -> Limits;
    let cases: [(Set, usize, LimitKind); 4] = [
        (
            |max| Limits {
                max_total_bytes: max,
                ..Limits::default()
            },
            total,
            LimitKind::TotalBytes,
        ),
        (
            |max| Limits {
                max_path_depth: max,
                ..Limits::default()
            },
            4,
            LimitKind::PathDepth,
        ),
        (
            |max| Limits {
                max_path_bytes: max,
                ..Limits::default()
            },
            longest,
            LimitKind::PathBytes,
        ),
        (
            |max| Limits {
                max_file_bytes: max,
                ..Limits::default()
            },
            largest,
            LimitKind::FileBytes,
        ),
    ];
    for (set, exact, kind) in cases {
        let exact = exact as u64;
        assert!(in_zip(&set(exact)).is_ok(), "{kind:?}");
        assert!(in_folder(&set(exact)).is_ok(), "{kind:?}");
        assert_limit(in_zip(&set(exact - 1)), kind);
        assert_limit(in_folder(&set(exact - 1)), kind);
    }
}

#[test]
fn damaged_archives_never_panic() {
    let bytes = zip(&files());
    let expected = loaded(&bytes);
    let mut state = 1_u64;
    let mut next = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    let mut refused = 0;
    for _ in 0..20_000 {
        let mut damaged = bytes.clone();
        for _ in 0..=next(3) {
            // Half of the changes are in the list of entries.
            let from = [0, directory(&bytes)][next(2)];
            let at = from + next(damaged.len() - from);
            damaged[at] = [0, 0xFF, damaged[at] ^ (1 << next(8))][next(3)];
        }
        match load(&damaged) {
            // Changed names change the groups. Content is never wrong, because
            // it has a checksum.
            Ok(package) => {
                for resource in package.groups.iter().flat_map(|group| &group.resources) {
                    let mut known = expected.groups.iter().flat_map(|group| &group.resources);
                    assert!(
                        known.any(|it| it.bytes == resource.bytes)
                            || files().iter().any(|file| file.1 == resource.bytes)
                    );
                }
            }
            Err(_) => refused += 1,
        }
    }
    assert!(refused > 10_000, "{refused}");
}
