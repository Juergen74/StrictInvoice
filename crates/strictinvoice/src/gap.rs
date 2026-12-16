use std::fmt;

use crate::{CheckRef, Location, NotExecutedReason, ProfileInfo, ProfileProblem, RuleRef, Stage};

/// A question about the invoice that has no answer. With any gap, the invoice
/// is not valid.
#[derive(Debug, Clone)]
pub struct Gap {
    pub(crate) scope: GapScope,
    pub(crate) reason: GapReason,
}

impl Gap {
    /// Where an answer is missing. Gaps of different scopes have different
    /// units and must not be added up.
    pub fn scope(&self) -> &GapScope {
        &self.scope
    }

    /// Why it is missing.
    pub fn reason(&self) -> &GapReason {
        &self.reason
    }
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum GapScope {
    /// The profile has problems. At most one gap.
    Profile,
    /// The stage did not run, or not to its end. At most one for each stage.
    Stage(Stage),
    /// It is not known which rule of a pattern applies to an element.
    Placement(PlacementRef),
    /// An assertion or report has no result for an element.
    Check(CheckRef, Location),
    /// The schema could not decide about an element or attribute.
    XsdNode(Location),
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum GapReason {
    /// See [`ProfileInfo::problems`].
    ProfilePartial,
    NotExecuted(NotExecutedReason),
    Unsupported(UnsupportedFeature),
    /// The name of a code list that is missing or cannot be read.
    MissingResource(String),
    DynamicError(DynamicError),
    /// The text names the limit.
    LimitReached(&'static str),
    /// A fault of StrictInvoice, found by its own checks.
    Internal(String),
}

/// A pattern that has no answer for an element.
#[derive(Debug, Clone)]
pub struct PlacementRef {
    pub(crate) rule: RuleRef,
    pub(crate) location: Location,
}

impl PlacementRef {
    /// The first rule of the pattern without an answer.
    pub fn rule(&self) -> &RuleRef {
        &self.rule
    }

    pub fn location(&self) -> &Location {
        &self.location
    }
}

/// Something that StrictInvoice does not support.
#[derive(Debug, Clone)]
pub struct UnsupportedFeature(pub(crate) Feature);

#[derive(Debug, Clone)]
pub(crate) enum Feature {
    Named(String),
    /// The number of a problem of the profile.
    Problem(ProfileInfo, usize),
}

impl UnsupportedFeature {
    /// Names the feature.
    pub fn name(&self) -> &str {
        match &self.0 {
            Feature::Named(name) => name,
            Feature::Problem(..) => self.problem().map_or("", ProfileProblem::message),
        }
    }

    /// The problem of the profile that is the reason, if it is known.
    pub fn problem(&self) -> Option<&ProfileProblem> {
        match &self.0 {
            Feature::Named(_) => None,
            Feature::Problem(profile, number) => profile.problems().get(*number),
        }
    }
}

/// An error of XPath during the evaluation of a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DynamicError {
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

impl DynamicError {
    /// The code of the standard, such as `FORG0001`.
    pub fn code(&self) -> &str {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.scope {
            GapScope::Profile => f.write_str("profile")?,
            GapScope::Stage(stage) => write!(f, "stage {stage:?}")?,
            GapScope::Placement(place) => {
                let context = place.rule.source().map_or("", |source| source.text());
                write!(f, "{}: rule {context}", place.location)?;
            }
            GapScope::Check(check, location) => write!(f, "{location}: {}", check.rule_id())?,
            GapScope::XsdNode(location) => write!(f, "{location}: schema")?,
        }
        match &self.reason {
            GapReason::ProfilePartial => f.write_str(": the profile has problems"),
            GapReason::NotExecuted(reason) => write!(f, ": not executed, {reason:?}"),
            GapReason::Unsupported(feature) => write!(f, ": not supported: {}", feature.name()),
            GapReason::MissingResource(name) => write!(f, ": {name} is missing"),
            GapReason::DynamicError(error) => write!(f, ": {}: {}", error.code, error.message),
            GapReason::LimitReached(limit) => write!(f, ": limit reached: {limit}"),
            GapReason::Internal(message) => write!(f, ": internal error: {message}"),
        }
    }
}
