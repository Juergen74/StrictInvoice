//! Strict validation of electronic invoices.
//!
//! [`StrictInvoice`] loads an official validation package, which is not part of
//! this crate, and checks invoices against its schemas and rules. An invoice is
//! [`Valid`](ValidationStatus::Valid) only if every check has an answer.
//!
//! ```no_run
//! use strictinvoice::{ProfileId, StrictInvoice, ValidationStatus};
//!
//! let validator = StrictInvoice::load_package("ZUGFeRD_2.5.2_DE.zip")?;
//! let xml = std::fs::read("invoice.xml")?;
//! let report = validator.validate(&xml, &ProfileId::EN16931)?;
//! match report.status() {
//!     ValidationStatus::Valid => println!("valid"),
//!     ValidationStatus::Invalid => {
//!         report.failures().iter().for_each(|failure| println!("{failure}"));
//!     }
//!     _ => report.gaps().iter().for_each(|gap| println!("{gap}")),
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod accounting;
mod error;
mod finding;
mod gap;
mod limits;
mod location;
mod profile;
mod provenance;
mod report;
mod validate;

use std::path::Path;
use std::sync::Arc;

use strictinvoice_package::Package;

pub use accounting::{Accounting, CheckCounts, PlacementCounts, RuleAccounting, XsdCounts};
pub use error::{LoadError, LoadErrorKind, ValidateError};
pub use finding::{CheckRef, Finding, FindingKind, RuleRef, Severity, Source};
pub use gap::{DynamicError, Gap, GapReason, GapScope, PlacementRef, UnsupportedFeature};
pub use limits::Limits;
pub use location::{Location, Position};
pub use profile::{
    Availability, InvalidProfileId, ProblemKind, ProfileId, ProfileInfo, ProfileProblem,
};
pub use provenance::{
    PackageProvenance, ProfileProvenance, Provenance, Resource, ResourceRole, VersionInfo,
};
pub use report::{
    NotExecutedReason, Stage, StageOutcome, Stages, ValidationReport, ValidationStatus,
};

/// A loaded validation package. It never changes, can be shared between
/// threads, and is cheap to clone.
#[derive(Debug, Clone)]
pub struct StrictInvoice(Arc<Loaded>);

#[derive(Debug)]
struct Loaded {
    package: Arc<PackageProvenance>,
    profiles: Vec<ProfileInfo>,
    limits: Limits,
}

impl StrictInvoice {
    /// Loads a ZIP file or an extracted folder.
    pub fn load_package(path: impl AsRef<Path>) -> Result<Self, LoadError> {
        Self::load_package_with_limits(path, Limits::default())
    }

    /// Loads a ZIP file from memory.
    pub fn load_package_bytes(zip: &[u8]) -> Result<Self, LoadError> {
        Self::load_package_bytes_with_limits(zip, Limits::default())
    }

    /// Loads like [`load_package`](Self::load_package). The limits hold for
    /// loading and for every validation.
    pub fn load_package_with_limits(
        path: impl AsRef<Path>,
        limits: Limits,
    ) -> Result<Self, LoadError> {
        let package = Package::open(path, &limits.package)?;
        Ok(Self::compile(package, limits))
    }

    /// Loads like [`load_package_bytes`](Self::load_package_bytes). The limits
    /// hold for loading and for every validation.
    pub fn load_package_bytes_with_limits(zip: &[u8], limits: Limits) -> Result<Self, LoadError> {
        let package = Package::from_zip(zip, &limits.package)?;
        Ok(Self::compile(package, limits))
    }

    fn compile(package: Package, limits: Limits) -> Self {
        let provenance = PackageProvenance::new(&package);
        Self(Arc::new(Loaded {
            package: Arc::new(provenance),
            profiles: package
                .groups
                .into_iter()
                .map(ProfileInfo::compile)
                .collect(),
            limits,
        }))
    }

    /// Where the package comes from.
    pub fn package(&self) -> &PackageProvenance {
        &self.0.package
    }

    /// All profiles of the package, also those that cannot be used.
    pub fn profiles(&self) -> &[ProfileInfo] {
        &self.0.profiles
    }

    /// The profile with this identifier or alias. `None` if there is none, or
    /// more than one.
    pub fn profile(&self, id: &ProfileId) -> Option<&ProfileInfo> {
        let mut found = self.profiles().iter().filter(|it| it.has(id));
        found.next().filter(|_| found.next().is_none())
    }

    /// Checks an invoice against the profile that the caller selects. The
    /// identifier in the invoice is checked by the rules of the package, and is
    /// never used to choose another profile.
    ///
    /// XML that cannot be read gives a report, not an error.
    pub fn validate(
        &self,
        xml: &[u8],
        profile: &ProfileId,
    ) -> Result<ValidationReport, ValidateError> {
        let Some(found) = self.profile(profile) else {
            let profile = profile.clone();
            return Err(if self.profiles().iter().any(|it| it.has(&profile)) {
                ValidateError::AmbiguousProfile { profile }
            } else {
                let available = self.profiles().iter().map(|it| it.id().clone()).collect();
                ValidateError::UnknownProfile { profile, available }
            });
        };
        let Some((schema, schematron)) = found.engines() else {
            return Err(ValidateError::ProfileUnavailable {
                profile: profile.clone(),
                problems: found.problems().to_vec(),
            });
        };
        let run = validate::Run::new(found, schema, schematron, &self.0.limits);
        Ok(run.validate(xml, Arc::clone(&self.0.package)))
    }
}
