//! Finds the resource groups among the entries and reads their files.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use strictinvoice_xml::{Document, Node, NodeKind};

use crate::entries::{Source, split};
use crate::version::{Evidence, labelled, versions_after};
use crate::{Package, PackageError, Sha256, VersionInfo};

const SCHEMATRON: &str = "http://purl.oclc.org/dsdl/schematron";
const XSD: &str = "http://www.w3.org/2001/XMLSchema";

/// The files of one profile: those of one folder that has a Schematron file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceGroup {
    /// The path from the folder that holds the schema tree. It is empty if the
    /// package itself is the folder.
    pub folder: String,
    /// The title in the first Schematron file that has one.
    pub title: Option<String>,
    /// In the order of the names.
    pub resources: Vec<Resource>,
    /// The hash of a text with one line for each file, in the order of the
    /// paths: its SHA-256, two spaces, its path, and a line feed. The paths
    /// start at the folder that holds the schema tree.
    pub sha256: Sha256,
    pub schema_version: VersionInfo,
    pub release_date: VersionInfo,
    pub effective_date: VersionInfo,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Resource {
    /// The name in the folder of the group. Other files refer to it.
    pub name: String,
    pub role: Role,
    pub sha256: Sha256,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (name, role, size) = (&self.name, self.role, self.bytes.len());
        write!(f, "{name} ({role:?}, {size} bytes, {})", self.sha256)
    }
}

/// What a file is for. This is not a check: the file can still be unusable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Schematron,
    Schema,
    /// Any other XML file.
    CodeList,
}

/// Whether macOS made the file to store attributes of another one. Nothing about
/// it counts: it is no resource, and its path is no evidence for a version.
fn is_ignored(name: &str) -> bool {
    name.starts_with("._")
}

/// The kind of file by the end of its name. Other files are not needed.
fn role_by_name(name: &str) -> Option<Role> {
    if is_ignored(name) {
        return None;
    }
    let (_, ending) = name.rsplit_once('.')?;
    match ending.to_ascii_lowercase().as_str() {
        "sch" => Some(Role::Schematron),
        "xsd" => Some(Role::Schema),
        "xml" => Some(Role::CodeList),
        _ => None,
    }
}

/// The name is that of the ZIP file or folder.
pub(crate) fn discover(
    mut source: impl Source,
    name: Option<&str>,
    archive_sha256: Option<Sha256>,
) -> Result<Package, PackageError> {
    let release = release(&source, name);

    // Folder, name of the file, and number of the entry.
    let mut folders: BTreeMap<String, BTreeMap<String, (usize, Role)>> = BTreeMap::new();
    for (number, entry) in source.entries().iter().enumerate() {
        let (folder, name) = split(&entry.path);
        if let (false, Some(role)) = (entry.is_folder, role_by_name(name)) {
            let files = folders.entry(folder.to_owned()).or_default();
            files.insert(name.to_owned(), (number, role));
        }
    }
    let has = |files: &BTreeMap<String, (usize, Role)>, role| files.values().any(|it| it.1 == role);
    let (used, others): (BTreeMap<_, _>, BTreeMap<_, _>) = folders
        .into_iter()
        .partition(|(_, files)| has(files, Role::Schematron));
    if used.is_empty() {
        return Err(PackageError::NoResources);
    }

    let tree = tree(used.keys());
    let mut groups = Vec::new();
    for (folder, files) in used {
        let folder = folder[tree.len()..].trim_start_matches('/').to_owned();
        let mut resources = Vec::new();
        for (name, (number, role)) in files {
            let bytes = source.read(number)?;
            resources.push((name, role, bytes));
        }
        groups.push(group(folder, resources));
    }
    let unused = others.into_iter().filter(|(_, it)| has(it, Role::Schema));
    Ok(Package {
        release,
        archive_sha256,
        groups,
        unused_folders: unused.map(|(folder, _)| folder).collect(),
    })
}

/// The release of the package from the names of its files and folders.
fn release(source: &impl Source, name: Option<&str>) -> VersionInfo {
    let mut places = BTreeSet::new();
    for entry in source.entries() {
        let path = entry.path.as_str();
        // A folder counts through its files. One that has only ignored files
        // can have an entry of its own.
        if entry.is_folder || is_ignored(split(path).1) {
            continue;
        }
        places.extend(path.match_indices('/').map(|(end, _)| &path[..end]));
        places.insert(path);
    }
    let mut evidence = Evidence::default();
    places.retain(|place| !is_ignored(split(place).1));
    for place in name.into_iter().chain(places) {
        for version in versions_after(split(place).1, "zugferd") {
            evidence.add(version, format!("name of {place}"));
        }
    }
    evidence.conclude()
}

/// The folder that holds the schema tree: the deepest one above all groups.
fn tree<'a>(folders: impl Iterator<Item = &'a String>) -> String {
    let mut parents = folders.map(|folder| split(folder).0);
    let mut common: Vec<&str> = parents.next().unwrap_or("").split('/').collect();
    for parent in parents {
        let same = common.iter().zip(parent.split('/'));
        common.truncate(same.take_while(|(a, b)| **a == *b).count());
    }
    common.join("/")
}

fn group(folder: String, files: Vec<(String, Role, Vec<u8>)>) -> ResourceGroup {
    let mut schema_version = Evidence::default();
    let mut release_date = Evidence::default();
    let mut effective_date = Evidence::default();
    for version in versions_after(split(&folder).1, "factur-x") {
        schema_version.add(version, format!("name of {folder}"));
    }
    let mut title = None;
    let mut resources = Vec::new();
    let mut list = String::new();
    for (name, by_name, bytes) in files {
        for version in versions_after(&name, "factur-x") {
            schema_version.add(version, format!("name of {name}"));
        }
        // A file that cannot be read keeps its role, so that the problem is
        // found when it is compiled.
        let document = Document::parse(&bytes, &Default::default());
        let root = document.as_ref().ok().map(Document::root_element);
        let role = root.map_or(by_name, |root| role(&root, by_name));
        if let Some(root) = root {
            let before = bytes.get(..root.span().start).unwrap_or_default();
            let before = std::str::from_utf8(before).unwrap_or_default();
            for (evidence, label) in [
                (&mut schema_version, "Version"),
                (&mut release_date, "Release date"),
                (&mut effective_date, "Effective date"),
            ] {
                for value in labelled(before, label) {
                    evidence.add(value, format!("comment in {name}"));
                }
            }
            if role == Role::Schematron {
                for node in root.children().filter(|it| is(it, SCHEMATRON, "title")) {
                    let text = node.string_value();
                    for version in versions_after(&text, "factur-x") {
                        schema_version.add(version, format!("title in {name}"));
                    }
                    title.get_or_insert_with(|| text.trim().to_owned());
                }
            }
        }
        let sha256 = Sha256::of(&bytes);
        let path = match folder.as_str() {
            "" => name.clone(),
            folder => format!("{folder}/{name}"),
        };
        list.push_str(&format!("{sha256}  {path}\n"));
        resources.push(Resource {
            name,
            role,
            sha256,
            bytes,
        });
    }
    ResourceGroup {
        folder,
        title,
        resources,
        sha256: Sha256::of(list.as_bytes()),
        schema_version: schema_version.conclude(),
        release_date: release_date.conclude(),
        effective_date: effective_date.conclude(),
    }
}

/// Only an `.xml` file is judged by its content. The others say what they are,
/// and a wrong root element is a problem of the profile.
fn role(root: &Node<'_, '_>, by_name: Role) -> Role {
    match by_name {
        Role::CodeList if is(root, SCHEMATRON, "schema") => Role::Schematron,
        Role::CodeList if is(root, XSD, "schema") => Role::Schema,
        _ => by_name,
    }
}

fn is(node: &Node<'_, '_>, namespace: &str, local: &str) -> bool {
    let name = node.name();
    node.kind() == NodeKind::Element
        && name.is_some_and(|it| it.namespace == Some(namespace) && it.local == local)
}
