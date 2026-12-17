use crate::{Accounting, Availability, Finding, Gap, Provenance, ScenarioSelection};

/// The result for one invoice.
#[derive(Debug, Clone)]
pub struct ValidationReport {
    pub(crate) failures: Vec<Finding>,
    pub(crate) warnings: Vec<Finding>,
    pub(crate) gaps: Vec<Gap>,
    pub(crate) stages: Stages,
    pub(crate) accounting: Accounting,
    pub(crate) provenance: Provenance,
    pub(crate) scenario: Option<ScenarioSelection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ValidationStatus {
    /// Every check has an answer, and none failed.
    Valid,
    /// Something is wrong, and more could be: see
    /// [`is_complete`](ValidationReport::is_complete).
    Invalid,
    /// Nothing wrong was found, but not everything has an answer.
    Incomplete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    Xml,
    /// The selection of a KoSIT scenario. It runs after the XML is read and
    /// before the schema, and only for a KoSIT configuration.
    Scenario,
    Xsd,
    Schematron,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StageOutcome {
    Succeeded,
    /// It ran to the end and found errors.
    Failed,
    /// Something has no answer. There can be errors too.
    Incomplete,
    NotExecuted(NotExecutedReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotExecutedReason {
    XmlNotParsed,
    /// The rules are defined only for invoices that fit the schema.
    XsdFailed,
    XsdIncomplete,
    /// No scenario, or more than one, matches the invoice: KoSIT rejects it.
    NoScenario,
    /// The invoice selects another scenario than the one asked for.
    OtherScenario,
    /// A match of a scenario has no answer.
    ScenarioUndecided,
    /// The selected scenario is not for CII invoices.
    ScenarioUnsupported,
}

/// How far the validation came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stages {
    pub(crate) xml: StageOutcome,
    pub(crate) xsd: StageOutcome,
    pub(crate) schematron: StageOutcome,
}

impl Stages {
    pub fn xml(&self) -> StageOutcome {
        self.xml
    }

    pub fn xsd(&self) -> StageOutcome {
        self.xsd
    }

    pub fn schematron(&self) -> StageOutcome {
        self.schematron
    }
}

impl ValidationReport {
    pub fn status(&self) -> ValidationStatus {
        if !self.failures.is_empty() {
            ValidationStatus::Invalid
        } else if self.is_complete() && self.all_stages(&[StageOutcome::Succeeded]) {
            ValidationStatus::Valid
        } else {
            ValidationStatus::Incomplete
        }
    }

    /// Whether every check has an answer. An invalid invoice can be incomplete
    /// too: then there may be more failures than those found.
    pub fn is_complete(&self) -> bool {
        self.gaps.is_empty()
            && self.provenance.profile.availability() == Availability::Ready
            && self.all_stages(&[StageOutcome::Succeeded, StageOutcome::Failed])
    }

    fn all_stages(&self, allowed: &[StageOutcome]) -> bool {
        let Stages {
            xml,
            xsd,
            schematron,
        } = &self.stages;
        [xml, xsd, schematron].iter().all(|it| allowed.contains(it))
    }

    /// What is wrong, by stage, then in document order, then in the order of
    /// the rules.
    pub fn failures(&self) -> &[Finding] {
        &self.failures
    }

    /// Warnings and information, in the same order. They do not change the
    /// status; [`Finding::severity`] tells them apart.
    pub fn warnings(&self) -> &[Finding] {
        &self.warnings
    }

    /// What has no answer. Profile and stages come first.
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    pub fn stages(&self) -> &Stages {
        &self.stages
    }

    pub fn accounting(&self) -> &Accounting {
        &self.accounting
    }

    pub fn provenance(&self) -> &Provenance {
        &self.provenance
    }

    /// For a KoSIT configuration, the scenarios that match the invoice and
    /// the one selected. `None` for a package, and if the XML cannot be read.
    pub fn scenario(&self) -> Option<&ScenarioSelection> {
        self.scenario.as_ref()
    }
}
