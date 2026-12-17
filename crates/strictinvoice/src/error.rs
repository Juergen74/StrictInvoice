use std::fmt;

use strictinvoice_package::PackageError;

use crate::{ProfileId, ProfileProblem};

/// Why a package could not be loaded. A construct that is not supported is not
/// such an error: it makes one profile partial.
#[derive(Debug)]
pub struct LoadError(Inner);

#[derive(Debug)]
enum Inner {
    Package(PackageError),
    /// A KoSIT configuration, or a release it needs, cannot be used as it is.
    Kosit(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadErrorKind {
    Io,
    /// Not a ZIP file, or a damaged one, or one that uses something that is not
    /// supported.
    NotReadable,
    /// The archive or folder could harm, or could be read in two ways.
    Unsafe,
    LimitReached,
    /// There are no validation rules in the package.
    NoResources,
    /// A KoSIT configuration cannot be used with the supplied releases: it
    /// is not one, it names other versions, a release lacks a file that it
    /// needs, or a file differs from the configuration's copy.
    KositMismatch,
}

impl LoadError {
    pub fn kind(&self) -> LoadErrorKind {
        match &self.0 {
            Inner::Package(PackageError::Io { .. }) => LoadErrorKind::Io,
            Inner::Package(PackageError::Unreadable(_)) => LoadErrorKind::NotReadable,
            Inner::Package(PackageError::Unsafe { .. }) => LoadErrorKind::Unsafe,
            Inner::Package(PackageError::Limit { .. }) => LoadErrorKind::LimitReached,
            Inner::Package(PackageError::NoResources) => LoadErrorKind::NoResources,
            Inner::Kosit(_) => LoadErrorKind::KositMismatch,
        }
    }

    pub(crate) fn kosit(message: String) -> Self {
        Self(Inner::Kosit(message))
    }
}

impl From<PackageError> for LoadError {
    fn from(error: PackageError) -> Self {
        Self(Inner::Package(error))
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Inner::Package(error) => error.fmt(f),
            Inner::Kosit(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.0 {
            Inner::Package(error) => error.source(),
            Inner::Kosit(_) => None,
        }
    }
}

/// Why there is no report.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ValidateError {
    /// The package has no such profile.
    #[non_exhaustive]
    UnknownProfile {
        profile: ProfileId,
        available: Vec<ProfileId>,
    },
    /// More than one profile of the package has this identifier.
    #[non_exhaustive]
    AmbiguousProfile { profile: ProfileId },
    /// Only a KoSIT configuration has scenarios to select from.
    NoScenarios,
    /// The package has the profile, but its files cannot be used at all.
    #[non_exhaustive]
    ProfileUnavailable {
        profile: ProfileId,
        problems: Vec<ProfileProblem>,
    },
}

impl fmt::Display for ValidateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownProfile { profile, available } => {
                let available: Vec<_> = available.iter().map(ProfileId::as_str).collect();
                let available = available.join(", ");
                write!(f, "the package has no profile {profile}, but {available}")
            }
            Self::NoScenarios => f.write_str("only a KoSIT configuration has scenarios"),
            Self::AmbiguousProfile { profile } => {
                write!(f, "the package has more than one profile {profile}")
            }
            Self::ProfileUnavailable { profile, problems } => {
                write!(f, "the profile {profile} cannot be used")?;
                match problems.first() {
                    Some(problem) => write!(f, ": {problem}"),
                    None => Ok(()),
                }
            }
        }
    }
}

impl std::error::Error for ValidateError {}
