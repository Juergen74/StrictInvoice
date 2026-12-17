use std::sync::Arc;

use strictinvoice_package::{Package, ResourceGroup, Role, Sha256};

use crate::{KositProvenance, ProfileInfo};

/// A version or date that the package states about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum VersionInfo {
    /// All evidence agrees. Each entry says where the value was found.
    #[non_exhaustive]
    Known {
        value: String,
        evidence: Vec<String>,
    },
    /// There is no evidence, or it disagrees. Then these are the values.
    #[non_exhaustive]
    Unknown { candidates: Vec<String> },
}

impl From<strictinvoice_package::VersionInfo> for VersionInfo {
    fn from(version: strictinvoice_package::VersionInfo) -> Self {
        match version {
            strictinvoice_package::VersionInfo::Known { value, evidence } => {
                Self::Known { value, evidence }
            }
            strictinvoice_package::VersionInfo::Unknown { candidates } => {
                Self::Unknown { candidates }
            }
        }
    }
}

/// Where the package comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageProvenance {
    release: VersionInfo,
    archive_sha256: Option<String>,
    unused_folders: Vec<String>,
    kosit: Option<KositProvenance>,
}

impl PackageProvenance {
    pub(crate) fn new(package: &Package) -> Self {
        Self {
            release: package.release.clone().into(),
            archive_sha256: package.archive_sha256.map(|hash| hash.to_string()),
            unused_folders: package.unused_folders.clone(),
            kosit: None,
        }
    }

    pub(crate) fn of_kosit(
        release: VersionInfo,
        archive_sha256: Option<String>,
        kosit: KositProvenance,
    ) -> Self {
        Self {
            release,
            archive_sha256,
            unused_folders: Vec::new(),
            kosit: Some(kosit),
        }
    }

    /// The three sources of a KoSIT configuration. `None` for a package.
    pub fn kosit(&self) -> Option<&KositProvenance> {
        self.kosit.as_ref()
    }

    /// The release of the package, such as 2.5.2 for ZUGFeRD. For a KoSIT
    /// configuration, that of the configuration, such as 2026-08-31.
    pub fn release(&self) -> &VersionInfo {
        &self.release
    }

    /// The hash of the ZIP file. A folder has none. For a KoSIT
    /// configuration, that of the configuration.
    pub fn archive_sha256(&self) -> Option<&str> {
        self.archive_sha256.as_deref()
    }

    /// Folders with schemas, but without rules. They make no profile.
    pub fn unused_folders(&self) -> &[String] {
        &self.unused_folders
    }
}

/// Where the files of a profile come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileProvenance {
    schema_version: VersionInfo,
    release_date: VersionInfo,
    effective_date: VersionInfo,
    resource_set_sha256: String,
    resources: Vec<Resource>,
}

impl ProfileProvenance {
    pub(crate) fn new(group: &ResourceGroup) -> Self {
        let resources = group.resources.iter().map(|resource| Resource {
            path: match group.folder.as_str() {
                "" => resource.name.clone(),
                folder => format!("{folder}/{}", resource.name),
            },
            name: resource.name.clone(),
            role: match resource.role {
                Role::Schematron => ResourceRole::Schematron,
                Role::Schema => ResourceRole::Schema,
                Role::CodeList => ResourceRole::CodeList,
            },
            sha256: resource.sha256.to_string(),
        });
        Self {
            schema_version: group.schema_version.clone().into(),
            release_date: group.release_date.clone().into(),
            effective_date: group.effective_date.clone().into(),
            resource_set_sha256: group.sha256.to_string(),
            resources: resources.collect(),
        }
    }

    /// The files are given with path, name, role and SHA-256, in any order.
    pub(crate) fn of_files(
        schema_version: VersionInfo,
        mut files: Vec<(String, String, ResourceRole, String)>,
    ) -> Self {
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut list = String::new();
        for (path, _, _, sha256) in &files {
            list.push_str(&format!("{sha256}  {path}\n"));
        }
        let none = || VersionInfo::Unknown {
            candidates: Vec::new(),
        };
        let resources = files
            .into_iter()
            .map(|(path, name, role, sha256)| Resource {
                path,
                name,
                role,
                sha256,
            });
        Self {
            schema_version,
            release_date: none(),
            effective_date: none(),
            resource_set_sha256: Sha256::of(list.as_bytes()).to_string(),
            resources: resources.collect(),
        }
    }

    /// The version of the rules and schemas, such as 1.09.2 for Factur-X.
    pub fn schema_version(&self) -> &VersionInfo {
        &self.schema_version
    }

    pub fn release_date(&self) -> &VersionInfo {
        &self.release_date
    }

    pub fn effective_date(&self) -> &VersionInfo {
        &self.effective_date
    }

    /// The same for a ZIP file and its extracted folder. It is the hash of what
    /// `shasum -a 256` prints for the files in the order of their paths.
    pub fn resource_set_sha256(&self) -> &str {
        &self.resource_set_sha256
    }

    /// All files in the folder of the profile that were read.
    pub fn resources(&self) -> &[Resource] {
        &self.resources
    }

    /// The path of the file with this name.
    pub(crate) fn path<'a>(&'a self, name: &'a str) -> &'a str {
        let found = self.resources.iter().find(|it| it.name == name);
        found.map_or(name, |it| &it.path)
    }
}

/// One file of a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    path: String,
    name: String,
    role: ResourceRole,
    sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResourceRole {
    Schematron,
    Schema,
    /// Any other XML file.
    CodeList,
}

impl Resource {
    /// The path from the folder that holds the schema tree.
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn role(&self) -> ResourceRole {
        self.role
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

/// What a report was made with.
#[derive(Debug, Clone)]
pub struct Provenance {
    pub(crate) package: Arc<PackageProvenance>,
    pub(crate) profile: ProfileInfo,
}

impl Provenance {
    pub fn package(&self) -> &PackageProvenance {
        &self.package
    }

    pub fn profile(&self) -> &ProfileProvenance {
        self.profile.provenance()
    }

    /// The version of StrictInvoice.
    pub fn engine_version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }
}
