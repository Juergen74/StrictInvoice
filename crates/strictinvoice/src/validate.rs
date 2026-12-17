//! Runs the stages in order and turns their results into a report.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use strictinvoice_rules::schematron::{self, Check, Rule, Schematron, StageGap};
use strictinvoice_rules::xsd::{self, Schema, UndecidedReason};
use strictinvoice_xml::{Document, LimitKind, ParseError, Unsupported};

use crate::finding::{Detail, xsd_rule_id};
use crate::gap::Feature;
use crate::location::{key, locate};
use crate::{
    Accounting, Availability, CheckRef, DynamicError, Finding, Gap, GapReason, GapScope, Limits,
    Location, NotExecutedReason, PackageProvenance, PlacementRef, ProfileInfo, Provenance, RuleRef,
    Severity, Stage, StageOutcome, Stages, UnsupportedFeature, ValidationReport, XsdCounts,
};

/// One validation.
pub(crate) struct Run<'v> {
    profile: &'v ProfileInfo,
    schema: &'v Schema,
    schematron: &'v Schematron,
    limits: &'v Limits,
    failures: Vec<Finding>,
    warnings: Vec<Finding>,
    /// Those of the profile and the stages.
    wide_gaps: Vec<Gap>,
    /// Those of single nodes.
    gaps: Vec<Gap>,
    accounting: Accounting,
}

impl<'v> Run<'v> {
    pub(crate) fn new(
        profile: &'v ProfileInfo,
        schema: &'v Schema,
        schematron: &'v Schematron,
        limits: &'v Limits,
    ) -> Self {
        Self {
            profile,
            schema,
            schematron,
            limits,
            failures: Vec::new(),
            warnings: Vec::new(),
            wide_gaps: Vec::new(),
            gaps: Vec::new(),
            accounting: Accounting::new(profile, schematron),
        }
    }

    pub(crate) fn validate(
        mut self,
        xml: &[u8],
        package: Arc<PackageProvenance>,
    ) -> ValidationReport {
        if self.profile.availability() != Availability::Ready {
            self.wide_gaps.push(Gap {
                scope: GapScope::Profile,
                reason: GapReason::ProfilePartial,
            });
        }
        let stages = match Document::parse(xml, &self.limits.xml) {
            Ok(document) => {
                let xsd = self.xsd(&document);
                Stages {
                    xml: StageOutcome::Succeeded,
                    xsd,
                    schematron: self.schematron(&document, xsd),
                }
            }
            Err(error) => Stages {
                xml: self.unread(error),
                xsd: self.skip(Stage::Xsd, NotExecutedReason::XmlNotParsed),
                schematron: self.skip(Stage::Schematron, NotExecutedReason::XmlNotParsed),
            },
        };
        self.wide_gaps.append(&mut self.gaps);
        ValidationReport {
            failures: self.failures,
            warnings: self.warnings,
            gaps: self.wide_gaps,
            stages,
            accounting: self.accounting,
            provenance: Provenance {
                package,
                profile: self.profile.clone(),
            },
        }
    }

    /// The first one for a stage counts.
    fn stage_gap(&mut self, stage: Stage, reason: GapReason) {
        if !self.has_stage_gap(stage) {
            self.wide_gaps.push(Gap {
                scope: GapScope::Stage(stage),
                reason,
            });
        }
    }

    fn has_stage_gap(&self, stage: Stage) -> bool {
        let mut gaps = self.wide_gaps.iter();
        gaps.any(|gap| matches!(gap.scope, GapScope::Stage(it) if it == stage))
    }

    fn skip(&mut self, stage: Stage, reason: NotExecutedReason) -> StageOutcome {
        self.stage_gap(stage, GapReason::NotExecuted(reason));
        StageOutcome::NotExecuted(reason)
    }

    /// Only XML that is not well-formed is a fault of the invoice.
    fn unread(&mut self, error: ParseError) -> StageOutcome {
        let location = Location::of_error(&error);
        let reason = match error {
            ParseError::NotWellFormed { message, .. } => {
                let message = format!("the XML is not well-formed: {message}");
                let detail = Detail::Xml { message };
                self.failures.push(Finding { location, detail });
                return StageOutcome::Failed;
            }
            ParseError::Unsupported { feature, .. } => unsupported(match feature {
                Unsupported::Dtd => "document type declaration".into(),
                Unsupported::Encoding(name) => format!("encoding {name}"),
                Unsupported::Construct(what) => what.into(),
                Unsupported::Version(version) => format!("XML version {version}"),
            }),
            ParseError::LimitReached { limit, .. } => GapReason::LimitReached(match limit {
                LimitKind::Bytes => "bytes of the invoice",
                LimitKind::Nodes => "nodes of the invoice",
                LimitKind::Depth => "depth of elements",
                LimitKind::Attributes => "attributes of one element",
                LimitKind::Namespaces => "namespace declarations in scope",
            }),
        };
        self.stage_gap(Stage::Xml, reason);
        StageOutcome::Incomplete
    }

    fn xsd<'a>(&mut self, document: &'a Document<'a>) -> StageOutcome
    where
        'v: 'a,
    {
        let schema: &'a Schema = self.schema;
        let mut outcome: xsd::Outcome<'a> = schema.validate(document);
        let counts = XsdCounts {
            valid: outcome.valid_count,
            violating: outcome.violating_count,
            undecided: outcome.undecided_count,
        };
        self.accounting.set_xsd(counts);

        let nodes = outcome.violations.iter().map(|it| &it.node);
        let nodes = nodes.chain(outcome.undecided.iter().map(|it| &it.0));
        let places = locate(document, &nodes.map(key).collect());
        outcome.violations.sort_by_key(|it| key(&it.node));
        for violation in &outcome.violations {
            let Some(location) = places.get(&key(&violation.node)).cloned() else {
                self.lost(Stage::Xsd);
                continue;
            };
            let provenance = self.profile.provenance();
            let component = violation.component.map(|it| xsd::Component {
                file: provenance.path(&it.file).to_owned(),
                position: it.position,
                name: it.name.clone(),
            });
            let detail = Detail::Xsd {
                rule_id: xsd_rule_id(&violation.kind),
                message: violation.to_string(),
                component,
            };
            self.failures.push(Finding { location, detail });
        }
        for (node, reason) in &outcome.undecided {
            let Some(location) = places.get(&key(node)).cloned() else {
                self.lost(Stage::Xsd);
                continue;
            };
            let feature = match reason {
                UndecidedReason::SchemaProblem => "something in the schema of this element",
                UndecidedReason::InstanceType => "xsi:type",
                UndecidedReason::Value => "a value outside the decided forms of its type",
            };
            self.gaps.push(Gap {
                scope: GapScope::XsdNode(location),
                reason: unsupported(feature.into()),
            });
        }
        let counted = counts.valid + counts.violating + counts.undecided;
        let explained = !outcome.violations.is_empty() || !outcome.undecided.is_empty();
        if counted != outcome.nodes || (counts.valid != outcome.nodes && !explained) {
            let message = format!("{counts:?} for {} nodes", outcome.nodes);
            self.stage_gap(Stage::Xsd, GapReason::Internal(message));
        }
        if self.has_stage_gap(Stage::Xsd) {
            StageOutcome::Incomplete
        } else if outcome.is_valid() {
            StageOutcome::Succeeded
        } else if outcome.undecided.is_empty() && schema.problems().is_empty() {
            StageOutcome::Failed
        } else {
            StageOutcome::Incomplete
        }
    }

    fn schematron<'a>(&mut self, document: &'a Document<'a>, xsd: StageOutcome) -> StageOutcome
    where
        'v: 'a,
    {
        if !self.failures.is_empty() {
            return self.skip(Stage::Schematron, NotExecutedReason::XsdFailed);
        }
        if xsd != StageOutcome::Succeeded {
            return self.skip(Stage::Schematron, NotExecutedReason::XsdIncomplete);
        }
        let rules: &'a Schematron = self.schematron;
        let outcome: schematron::Outcome<'a> = rules.run(document, self.limits.steps);
        self.accounting
            .set_schematron(&outcome.checks, &outcome.placements);
        match &outcome.stage_gap {
            Some(StageGap::LimitReached(limit)) => {
                self.stage_gap(Stage::Schematron, GapReason::LimitReached(limit));
            }
            Some(StageGap::Internal(message)) => {
                self.stage_gap(Stage::Schematron, GapReason::Internal(message.clone()));
            }
            None => {}
        }

        let nodes = outcome.failures.iter().map(|it| &it.node);
        let nodes = nodes.chain(outcome.check_gaps.iter().map(|it| &it.node));
        let nodes = nodes.chain(outcome.placement_gaps.iter().map(|it| &it.node));
        let keys: BTreeSet<usize> = nodes.map(key).collect();
        let places = locate(document, &keys);
        let mut reasons = Reasons {
            profile: self.profile,
            rules: rules.rules(),
            known: BTreeMap::new(),
        };

        // All three lists are sorted by node, rule and check.
        let mut failures = Vec::with_capacity(outcome.failures.len());
        for it in &outcome.failures {
            let check = self.check(rules, it.rule, it.check);
            failures.push((key(&it.node), check, it.message.clone()));
        }
        failures.sort_by_key(|(node, check, _)| (*node, order(check)));
        for (node, check, message) in failures {
            let (Some(check), Some(location)) = (check, places.get(&node).cloned()) else {
                self.lost(Stage::Schematron);
                continue;
            };
            let findings = match check.severity() {
                Severity::Error => &mut self.failures,
                Severity::Warning | Severity::Information => &mut self.warnings,
            };
            let detail = Detail::Schematron { check, message };
            findings.push(Finding { location, detail });
        }

        let mut placements = Vec::with_capacity(outcome.placement_gaps.len());
        for it in &outcome.placement_gaps {
            placements.push((key(&it.node), number(rules.rules(), it.rule), &it.reason));
        }
        placements.sort_by_key(|(node, rule, _)| (*node, *rule));
        for (node, rule, reason) in placements {
            let (Some(rule), Some(location)) = (rule, places.get(&node).cloned()) else {
                self.lost(Stage::Schematron);
                continue;
            };
            let reason = reasons.public(reason, rule, None);
            let rule = self.rule(rule);
            let scope = GapScope::Placement(PlacementRef { rule, location });
            self.gaps.push(Gap { scope, reason });
        }

        let mut checks = Vec::with_capacity(outcome.check_gaps.len());
        for it in &outcome.check_gaps {
            let check = self.check(rules, it.rule, it.check);
            checks.push((key(&it.node), check, &it.reason));
        }
        checks.sort_by_key(|(node, check, _)| (*node, order(check)));
        for (node, check, reason) in checks {
            let (Some(check), Some(location)) = (check, places.get(&node).cloned()) else {
                self.lost(Stage::Schematron);
                continue;
            };
            let reason = reasons.public(reason, check.rule.rule, Some(check.check));
            let scope = GapScope::Check(check, location);
            self.gaps.push(Gap { scope, reason });
        }

        let has_gaps = self.has_stage_gap(Stage::Schematron)
            || !outcome.check_gaps.is_empty()
            || !outcome.placement_gaps.is_empty();
        if has_gaps {
            StageOutcome::Incomplete
        } else if self.failures.is_empty() {
            StageOutcome::Succeeded
        } else {
            StageOutcome::Failed
        }
    }

    fn rule(&self, rule: usize) -> RuleRef {
        RuleRef {
            profile: self.profile.clone(),
            rule,
        }
    }

    fn check(&self, rules: &Schematron, rule: &Rule, check: &Check) -> Option<CheckRef> {
        let number = number(rules.rules(), rule)?;
        let byte = check.position.byte;
        let check = rule
            .checks
            .binary_search_by_key(&byte, |it| it.position.byte);
        Some(CheckRef {
            rule: self.rule(number),
            check: check.ok()?,
        })
    }

    /// A result of an engine that cannot be shown. It must not vanish.
    fn lost(&mut self, stage: Stage) {
        let message = "a result has no place in the invoice or the package";
        self.stage_gap(stage, GapReason::Internal(message.into()));
    }
}

/// The rules and checks stand in the order of the file.
fn number(rules: &[Rule], rule: &Rule) -> Option<usize> {
    let byte = rule.position.byte;
    rules
        .binary_search_by_key(&byte, |it| it.position.byte)
        .ok()
}

fn order(check: &Option<CheckRef>) -> Option<(usize, usize)> {
    check.as_ref().map(|it| (it.rule.rule, it.check))
}

fn unsupported(name: String) -> GapReason {
    GapReason::Unsupported(UnsupportedFeature(Feature::Named(name)))
}

/// Finds the problem of the profile behind a gap.
struct Reasons<'a> {
    profile: &'a ProfileInfo,
    rules: &'a [Rule],
    /// By rule and check, because many gaps can have the same reason.
    known: BTreeMap<(usize, Option<usize>), Option<usize>>,
}

impl Reasons<'_> {
    fn public(
        &mut self,
        reason: &schematron::GapReason,
        rule: usize,
        check: Option<usize>,
    ) -> GapReason {
        match reason {
            schematron::GapReason::Unsupported => {
                let known = self.known.get(&(rule, check)).copied();
                let problem = known.unwrap_or_else(|| {
                    let problem = self.problem(rule, check);
                    self.known.insert((rule, check), problem);
                    problem
                });
                match problem {
                    Some(number) => {
                        let feature = Feature::Problem(self.profile.clone(), number);
                        GapReason::Unsupported(UnsupportedFeature(feature))
                    }
                    None => unsupported("something in the rule file".into()),
                }
            }
            schematron::GapReason::MissingResource(name) => {
                GapReason::MissingResource(name.clone())
            }
            schematron::GapReason::DynamicError(code, message) => {
                GapReason::DynamicError(DynamicError {
                    code,
                    message: message.clone(),
                })
            }
            schematron::GapReason::LimitReached(limit) => GapReason::LimitReached(limit),
        }
    }

    /// The problem of the check itself, or else of an earlier variable of the
    /// rule, or else of something inside the check.
    fn problem(&self, rule: usize, check: Option<usize>) -> Option<usize> {
        let found = self.rules.get(rule)?;
        let start = |check: usize| found.checks.get(check).map(|it| it.position.byte);
        let next_rule = self.rules.get(rule + 1).map(|it| it.position.byte);
        let end = next_rule.unwrap_or(usize::MAX);
        let within = |from: usize, to: usize| {
            self.profile.problems().iter().position(|problem| {
                let position = problem.position();
                problem.file() == Some(self.profile.rule_file())
                    && position.is_some_and(|it| (from..to).contains(&it.byte()))
            })
        };
        match check.and_then(start) {
            Some(from) => {
                let to = check.and_then(|check| start(check + 1)).unwrap_or(end);
                within(from, from + 1)
                    .or_else(|| within(found.position.byte, from))
                    .or_else(|| within(from, to))
            }
            None => within(found.position.byte, end),
        }
    }
}
