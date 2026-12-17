use std::fmt;

use strictinvoice_rules::xsd::{Component, ViolationKind};

use crate::{Location, Position, ProfileInfo};

/// Something that is wrong with the invoice, or a warning about it.
#[derive(Debug, Clone)]
pub struct Finding {
    pub(crate) location: Location,
    pub(crate) detail: Detail,
}

#[derive(Debug, Clone)]
pub(crate) enum Detail {
    Xml {
        message: String,
    },
    /// No scenario of a KoSIT configuration, or another one than asked for,
    /// was selected.
    Scenario {
        rule_id: &'static str,
        message: String,
    },
    Xsd {
        rule_id: &'static str,
        message: String,
        /// With the path of its file.
        component: Option<Component>,
    },
    Schematron {
        check: CheckRef,
        /// The text of the check, with what it computes for this failure.
        message: String,
    },
}

/// The stage that made a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FindingKind {
    Xml,
    Scenario,
    Xsd,
    Schematron,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Severity {
    Error,
    Warning,
    /// A Schematron check with the flag `information`.
    Information,
}

impl Finding {
    pub fn kind(&self) -> FindingKind {
        match &self.detail {
            Detail::Xml { .. } => FindingKind::Xml,
            Detail::Scenario { .. } => FindingKind::Scenario,
            Detail::Xsd { .. } => FindingKind::Xsd,
            Detail::Schematron { .. } => FindingKind::Schematron,
        }
    }

    /// The ID in the package, or one that starts with `SI-`.
    pub fn rule_id(&self) -> &str {
        match &self.detail {
            Detail::Xml { .. } => "SI-XML-NOT-WELL-FORMED",
            Detail::Scenario { rule_id, .. } => rule_id,
            Detail::Xsd { rule_id, .. } => rule_id,
            Detail::Schematron { check, .. } => check.rule_id(),
        }
    }

    /// Whether the ID is not from the package.
    pub fn rule_id_is_generated(&self) -> bool {
        match &self.detail {
            Detail::Schematron { check, .. } => check.rule_id_is_generated(),
            _ => true,
        }
    }

    /// The level after the profile's overrides. Only an error makes an
    /// invoice invalid.
    pub fn severity(&self) -> Severity {
        match &self.detail {
            Detail::Schematron { check, .. } => check.severity(),
            _ => Severity::Error,
        }
    }

    /// The level in the rule file. It differs from [`severity`](Self::severity)
    /// only where a profile overrides it, as a KoSIT scenario can.
    pub fn original_severity(&self) -> Severity {
        match &self.detail {
            Detail::Schematron { check, .. } => check.original_severity(),
            _ => Severity::Error,
        }
    }

    /// The text of the package. For XML and XSD it is that of StrictInvoice.
    pub fn message(&self) -> &str {
        match &self.detail {
            Detail::Xml { message }
            | Detail::Scenario { message, .. }
            | Detail::Xsd { message, .. }
            | Detail::Schematron { message, .. } => message,
        }
    }

    pub fn location(&self) -> &Location {
        &self.location
    }

    /// The assertion or schema component in the package. `None` for XML, and
    /// for a root element that the schema does not know.
    pub fn source(&self) -> Option<Source<'_>> {
        match &self.detail {
            Detail::Xml { .. } | Detail::Scenario { .. } => None,
            Detail::Xsd { component, .. } => component.as_ref().map(|component| Source {
                file: &component.file,
                position: component.position.into(),
                text: &component.name,
            }),
            Detail::Schematron { check, .. } => check.source(),
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = match self.severity() {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Information => "information",
        };
        let (place, id, message) = (&self.location, self.rule_id(), self.message());
        write!(f, "{place}: {severity} {id}: {message}")
    }
}

pub(crate) fn xsd_rule_id(kind: &ViolationKind<'_>) -> &'static str {
    match kind {
        ViolationKind::UnknownRoot => "SI-XSD-UNKNOWN-ROOT",
        ViolationKind::UnexpectedElement => "SI-XSD-UNEXPECTED-ELEMENT",
        ViolationKind::MissingElements(_) => "SI-XSD-MISSING-ELEMENTS",
        ViolationKind::MissingChoice(_) => "SI-XSD-MISSING-CHOICE",
        ViolationKind::UnexpectedText => "SI-XSD-UNEXPECTED-TEXT",
        ViolationKind::UnexpectedAttribute => "SI-XSD-UNEXPECTED-ATTRIBUTE",
        ViolationKind::MissingAttribute(_) => "SI-XSD-MISSING-ATTRIBUTE",
        ViolationKind::InvalidValue(_) => "SI-XSD-INVALID-VALUE",
        ViolationKind::NotFixedValue(_) => "SI-XSD-NOT-FIXED-VALUE",
    }
}

/// A place in the files of the package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source<'a> {
    file: &'a str,
    position: Position,
    text: &'a str,
}

impl<'a> Source<'a> {
    /// The path from the folder that holds the schema tree.
    pub fn file(&self) -> &'a str {
        self.file
    }

    pub fn position(&self) -> Position {
        self.position
    }

    /// The expression as written, or the name of the schema component.
    pub fn text(&self) -> &'a str {
        self.text
    }
}

/// A Schematron rule of the package.
#[derive(Debug, Clone)]
pub struct RuleRef {
    pub(crate) profile: ProfileInfo,
    /// The number of the rule file in the profile.
    pub(crate) file: usize,
    pub(crate) rule: usize,
}

impl RuleRef {
    /// The path of the rule file, as [`Source::file`] gives it. A profile can
    /// have several, which run in order.
    pub fn rule_file(&self) -> &str {
        self.profile.rule_file(self.file)
    }

    /// The number of the pattern in its file, starting at 0.
    pub fn pattern(&self) -> usize {
        self.get().map_or(0, |rule| rule.pattern)
    }

    fn get(&self) -> Option<&strictinvoice_rules::schematron::Rule> {
        self.profile.rule(self.file, self.rule)
    }

    /// The context with its place.
    pub fn source(&self) -> Option<Source<'_>> {
        let rule = self.get()?;
        Some(Source {
            file: self.profile.provenance().path(&rule.file),
            position: rule.position.into(),
            text: &rule.context,
        })
    }
}

/// An assertion or report of the package.
#[derive(Debug, Clone)]
pub struct CheckRef {
    pub(crate) rule: RuleRef,
    pub(crate) check: usize,
}

impl CheckRef {
    fn get(&self) -> Option<&strictinvoice_rules::schematron::Check> {
        let rule = &self.rule;
        rule.profile.check(rule.file, rule.rule, self.check)
    }

    pub fn rule(&self) -> &RuleRef {
        &self.rule
    }

    /// The ID in the package, or one that starts with `SI-`.
    pub fn rule_id(&self) -> &str {
        self.get().map_or("", |check| &check.id)
    }

    /// Whether the ID is not from the package.
    pub fn rule_id_is_generated(&self) -> bool {
        self.get().is_some_and(|check| check.id_is_generated)
    }

    /// The level after the profile's overrides.
    pub fn severity(&self) -> Severity {
        self.rule
            .profile
            .level(self.rule_id(), self.original_severity())
    }

    /// The level in the rule file.
    pub fn original_severity(&self) -> Severity {
        use strictinvoice_rules::schematron::Severity as Known;
        match self.get().map(|check| check.severity) {
            Some(Known::Warning) => Severity::Warning,
            Some(Known::Information) => Severity::Information,
            Some(Known::Error) | None => Severity::Error,
        }
    }

    /// The text of the package, without what it computes for a failure;
    /// [`Finding::message`] has that.
    pub fn message(&self) -> &str {
        self.get().map_or("", |check| &check.message)
    }

    /// The test with its place.
    pub fn source(&self) -> Option<Source<'_>> {
        let check = self.get()?;
        let rule = self.rule.get()?;
        Some(Source {
            file: self.rule.profile.provenance().path(&rule.file),
            position: check.position.into(),
            text: &check.test,
        })
    }
}
