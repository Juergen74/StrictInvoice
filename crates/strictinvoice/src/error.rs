use std::fmt;

use strictinvoice_package::PackageError;

use crate::{ProfileId, ProfileProblem};

/// Why a package could not be loaded. A construct that is not supported is not
/// such an error: it makes one profile partial.
#[derive(Debug)]
pub struct LoadError(PackageError);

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
}

impl LoadError {
    pub fn kind(&self) -> LoadErrorKind {
        match &self.0 {
            PackageError::Io { .. } => LoadErrorKind::Io,
            PackageError::Unreadable(_) => LoadErrorKind::NotReadable,
            PackageError::Unsafe { .. } => LoadErrorKind::Unsafe,
            PackageError::Limit { .. } => LoadErrorKind::LimitReached,
            PackageError::NoResources => LoadErrorKind::NoResources,
        }
    }
}

impl From<PackageError> for LoadError {
    fn from(error: PackageError) -> Self {
        Self(error)
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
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
