use strictinvoice_rules::schematron::{CheckCount, PlacementCount};

use crate::profile::RuleFile;
use crate::{ProfileInfo, RuleRef};

/// How much was checked. Each group of numbers has its own unit.
#[derive(Debug, Clone)]
pub struct Accounting {
    /// For each rule file: its assertions and reports, and whether it ran.
    files: Vec<(usize, bool)>,
    rules: Vec<RuleAccounting>,
    xsd: XsdCounts,
}

/// Results of the assertions and reports of rules that fired, once for each
/// element that a rule fired for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckCounts(CheckCount);

impl CheckCounts {
    pub fn passed(&self) -> usize {
        self.0.passed
    }

    pub fn failed(&self) -> usize {
        self.0.failed
    }

    /// Without an answer. Each has a gap with the scope `Check`.
    pub fn gap(&self) -> usize {
        self.0.gaps
    }
}

/// What happened for each pair of a rule and an element.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlacementCounts(PlacementCount);

impl PlacementCounts {
    pub fn fired(&self) -> usize {
        self.0.fired
    }

    pub fn no_match(&self) -> usize {
        self.0.no_match
    }

    /// Not tested, because an earlier rule of the pattern fired.
    pub fn preempted(&self) -> usize {
        self.0.preempted
    }

    /// This rule, or an earlier one of the pattern, has no answer.
    pub fn undecided(&self) -> usize {
        self.0.undecided
    }

    /// A limit stopped the stage before.
    pub fn not_reached(&self) -> usize {
        self.0.not_reached
    }
}

/// The numbers of one rule.
#[derive(Debug, Clone)]
pub struct RuleAccounting {
    rule: RuleRef,
    checks: CheckCounts,
    placements: PlacementCounts,
}

impl RuleAccounting {
    pub fn rule(&self) -> &RuleRef {
        &self.rule
    }

    pub fn checks(&self) -> CheckCounts {
        self.checks
    }

    pub fn placements(&self) -> PlacementCounts {
        self.placements
    }
}

/// Elements and attributes of the invoice. All are zero if the schema was not
/// used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct XsdCounts {
    pub(crate) valid: usize,
    pub(crate) violating: usize,
    pub(crate) undecided: usize,
}

impl XsdCounts {
    pub fn valid(&self) -> usize {
        self.valid
    }

    pub fn violating(&self) -> usize {
        self.violating
    }

    pub fn undecided(&self) -> usize {
        self.undecided
    }
}

impl Accounting {
    /// Before any stage.
    pub(crate) fn new(profile: &ProfileInfo, files: &[RuleFile]) -> Self {
        let mut rules = Vec::new();
        for (file, found) in files.iter().enumerate() {
            rules.extend(
                (0..found.schematron.rules().len()).map(|rule| RuleAccounting {
                    rule: RuleRef {
                        profile: profile.clone(),
                        file,
                        rule,
                    },
                    checks: CheckCounts::default(),
                    placements: PlacementCounts::default(),
                }),
            );
        }
        Self {
            files: files
                .iter()
                .map(|it| (it.schematron.source_checks(), false))
                .collect(),
            rules,
            xsd: XsdCounts::default(),
        }
    }

    pub(crate) fn set_xsd(&mut self, counts: XsdCounts) {
        self.xsd = counts;
    }

    /// The numbers of each rule of one rule file, in the order of its rules.
    pub(crate) fn set_schematron(
        &mut self,
        file: usize,
        checks: &[CheckCount],
        placements: &[PlacementCount],
    ) {
        if let Some(found) = self.files.get_mut(file) {
            found.1 = true;
        }
        let rules = self.rules.iter_mut().filter(|it| it.rule.file == file);
        let counts = checks.iter().zip(placements);
        for (rule, (checks, placements)) in rules.zip(counts) {
            rule.checks = CheckCounts(*checks);
            rule.placements = PlacementCounts(*placements);
        }
    }

    /// The assertions and reports in all rule files, also unsupported ones.
    pub fn source_assertions(&self) -> usize {
        self.files.iter().map(|it| it.0).sum()
    }

    /// Those of the rule files that did not run: all of them if the
    /// Schematron stage did not run.
    pub fn assertions_not_executed(&self) -> usize {
        self.files.iter().filter(|it| !it.1).map(|it| it.0).sum()
    }

    /// The sum for all rules.
    pub fn checks(&self) -> CheckCounts {
        let mut sum = CheckCount::default();
        for CheckCounts(it) in self.rules.iter().map(|rule| rule.checks) {
            sum.passed += it.passed;
            sum.failed += it.failed;
            sum.gaps += it.gaps;
        }
        CheckCounts(sum)
    }

    /// The sum for all rules.
    pub fn placements(&self) -> PlacementCounts {
        let mut sum = PlacementCount::default();
        for PlacementCounts(it) in self.rules.iter().map(|rule| rule.placements) {
            sum.fired += it.fired;
            sum.no_match += it.no_match;
            sum.preempted += it.preempted;
            sum.undecided += it.undecided;
            sum.not_reached += it.not_reached;
        }
        PlacementCounts(sum)
    }

    /// One entry for each rule of the profile, by rule file and then in the
    /// order of the file.
    pub fn rules(&self) -> &[RuleAccounting] {
        &self.rules
    }

    pub fn xsd(&self) -> XsdCounts {
        self.xsd
    }
}
