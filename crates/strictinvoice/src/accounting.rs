use strictinvoice_rules::schematron::{CheckCount, PlacementCount, Schematron};

use crate::{ProfileInfo, RuleRef};

/// How much was checked. Each group of numbers has its own unit.
#[derive(Debug, Clone)]
pub struct Accounting {
    source_assertions: usize,
    was_executed: bool,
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
    pub(crate) fn new(profile: &ProfileInfo, schematron: &Schematron) -> Self {
        let rules = (0..schematron.rules().len()).map(|rule| RuleAccounting {
            rule: RuleRef {
                profile: profile.clone(),
                rule,
            },
            checks: CheckCounts::default(),
            placements: PlacementCounts::default(),
        });
        Self {
            source_assertions: schematron.source_checks(),
            was_executed: false,
            rules: rules.collect(),
            xsd: XsdCounts::default(),
        }
    }

    pub(crate) fn set_xsd(&mut self, counts: XsdCounts) {
        self.xsd = counts;
    }

    /// The numbers of each rule, in the order of the rules.
    pub(crate) fn set_schematron(&mut self, checks: &[CheckCount], placements: &[PlacementCount]) {
        self.was_executed = true;
        let counts = checks.iter().zip(placements);
        for (rule, (checks, placements)) in self.rules.iter_mut().zip(counts) {
            rule.checks = CheckCounts(*checks);
            rule.placements = PlacementCounts(*placements);
        }
    }

    /// The assertions and reports in the rule file, also unsupported ones.
    pub fn source_assertions(&self) -> usize {
        self.source_assertions
    }

    /// All of them if the Schematron stage did not run, and otherwise none.
    pub fn assertions_not_executed(&self) -> usize {
        if self.was_executed {
            0
        } else {
            self.source_assertions
        }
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

    /// One entry for each rule of the profile, in the order of the file.
    pub fn rules(&self) -> &[RuleAccounting] {
        &self.rules
    }

    pub fn xsd(&self) -> XsdCounts {
        self.xsd
    }
}
