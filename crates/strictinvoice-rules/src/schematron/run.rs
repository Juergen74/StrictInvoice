use std::collections::{BTreeMap, BTreeSet};

use strictinvoice_xml::{Document, Name, Node, NodeKind};
use strictinvoice_xpath::{Budget, Cache, DynamicContext, EvaluationError, Functions, Value};

use super::compile::collapse;
use super::{Check, Part, Rule, Schematron, Severity};

/// Failures and gaps that are kept. At this number, the run stops after the
/// current rule.
const MAX_FINDINGS: usize = 1_000_000;

/// What the rules say about one document.
#[derive(Debug)]
pub struct Outcome<'a> {
    /// By pattern, and then in document order.
    pub failures: Vec<Failure<'a>>,
    /// Checks of fired rules that have no answer.
    pub check_gaps: Vec<CheckGap<'a>>,
    /// Elements for which a pattern could not find its rule.
    pub placement_gaps: Vec<PlacementGap<'a>>,
    /// Why the run did not reach its end.
    pub stage_gap: Option<StageGap>,
    /// The elements of the document. Each is offered to every pattern.
    pub elements: usize,
    /// For each rule in file order.
    pub placements: Vec<PlacementCount>,
    /// For each rule in file order.
    pub checks: Vec<CheckCount>,
    /// Evaluation steps used, so that several rule files can share one limit.
    pub steps: u64,
    schematron: &'a Schematron,
}

/// A check with a negative result.
#[derive(Debug, Clone)]
pub struct Failure<'a> {
    pub node: Node<'a, 'a>,
    pub rule: &'a Rule,
    pub check: &'a Check,
    /// The text of the check with its computed parts, white space collapsed.
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct CheckGap<'a> {
    pub node: Node<'a, 'a>,
    pub rule: &'a Rule,
    pub check: &'a Check,
    pub reason: GapReason,
}

#[derive(Debug, Clone)]
pub struct PlacementGap<'a> {
    pub node: Node<'a, 'a>,
    /// The first rule of the pattern that is undecided.
    pub rule: &'a Rule,
    pub reason: GapReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GapReason {
    /// The rules have a problem at this place.
    Unsupported,
    /// The text names a code list that is missing or unreadable.
    MissingResource(String),
    /// An error of XPath, with its code and detail.
    DynamicError(&'static str, String),
    LimitReached(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageGap {
    LimitReached(&'static str),
    /// The numbers do not add up, which is a fault of this crate.
    Internal(String),
}

/// How often each result of trying a rule on an element occurred.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlacementCount {
    pub fired: usize,
    pub no_match: usize,
    /// An earlier rule of the pattern fired.
    pub preempted: usize,
    /// This rule, or an earlier one of the pattern, has no answer.
    pub undecided: usize,
    /// The run stopped before.
    pub not_reached: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckCount {
    pub passed: usize,
    pub failed: usize,
    pub gaps: usize,
}

impl Outcome<'_> {
    /// Whether every rule and every check has an answer, and the profile has no
    /// problem.
    pub fn is_complete(&self) -> bool {
        self.schematron.problems.is_empty()
            && self.stage_gap.is_none()
            && self.placement_gaps.is_empty()
            && self.check_gaps.is_empty()
    }

    /// Whether the document is valid: complete, and without an error. Warnings
    /// and information are allowed.
    pub fn is_valid(&self) -> bool {
        let mut failures = self.failures.iter();
        self.is_complete() && !failures.any(|it| it.check.severity == Severity::Error)
    }

    /// The invariants of ARCHITECTURE.md, section 8.
    fn check_numbers(&self) -> Result<(), String> {
        self.schematron.check_source()?;
        let in_source = &self.schematron.source.rules;
        let counts = self.placements.iter().zip(&self.checks);
        let mut gaps = 0;
        for (index, (placement, checks)) in counts.enumerate() {
            let placed = placement.fired
                + placement.no_match
                + placement.preempted
                + placement.undecided
                + placement.not_reached;
            if placed != self.elements {
                return Err(format!(
                    "rule {index} has {placed} placements for {} elements",
                    self.elements
                ));
            }
            // Only without skipped rules do the numbers belong together.
            let expected = match in_source.get(index) {
                Some(checks) if self.schematron.skipped.rules == 0 => *checks,
                _ => self
                    .schematron
                    .rules
                    .get(index)
                    .map_or(0, |rule| rule.checks.len()),
            };
            let answered = checks.passed + checks.failed + checks.gaps;
            if answered != placement.fired * expected {
                return Err(format!(
                    "rule {index} fired {} times with {expected} checks, but has {answered} results",
                    placement.fired
                ));
            }
            if placement.not_reached > 0 && self.stage_gap.is_none() {
                return Err(format!(
                    "rule {index} was not reached for an unknown reason"
                ));
            }
            gaps += checks.gaps;
        }
        if self.placements.len() != self.schematron.rules.len()
            || self.checks.len() != self.placements.len()
        {
            return Err("not every rule has a result".into());
        }
        let failed: usize = self.checks.iter().map(|it| it.failed).sum();
        if (failed, gaps) != (self.failures.len(), self.check_gaps.len()) {
            return Err(format!(
                "{failed} failed checks and {gaps} gaps, but {} and {} reported",
                self.failures.len(),
                self.check_gaps.len()
            ));
        }
        Ok(())
    }

    pub(super) fn finish(mut self) -> Self {
        if let Err(message) = self.check_numbers() {
            self.stage_gap = Some(StageGap::Internal(message));
        }
        self
    }
}

pub(super) fn run<'a>(
    schematron: &'a Schematron,
    document: &'a Document<'a>,
    steps: u64,
) -> Outcome<'a> {
    run_within(schematron, document, steps, MAX_FINDINGS)
}

/// Tests use a smaller limit of findings.
pub(super) fn run_within<'a>(
    schematron: &'a Schematron,
    document: &'a Document<'a>,
    steps: u64,
    max_findings: usize,
) -> Outcome<'a> {
    // Each name gets a number, so that a pattern looks up its rules only once
    // for all elements of one name.
    let mut names: BTreeMap<(Option<&str>, &str), usize> = BTreeMap::new();
    let mut elements = Vec::new();
    let root: Node<'a, 'a> = document.root();
    for node in root.descendants_or_self() {
        if let Some(name) = node.name().filter(|_| node.kind() == NodeKind::Element) {
            let next = names.len();
            let number = *names.entry((name.namespace, name.local)).or_insert(next);
            elements.push((node, number));
        }
    }
    let lists = schematron.lists.iter();
    // Reading them worked when compiling. Without one, its checks are gaps.
    let lists = lists.filter_map(|(name, bytes)| {
        let document = Document::parse(bytes, &super::compile::limits()).ok()?;
        Some((name.clone(), document))
    });
    let lists = lists.collect();
    let budget = Budget::new(steps);
    let cache = Cache::new();

    let mut runner = Runner {
        lists: &lists,
        functions: &schematron.functions,
        budget: &budget,
        cache: &cache,
        globals: Vec::new(),
        failed: BTreeMap::new(),
        max_findings,
        outcome: Outcome {
            failures: Vec::new(),
            check_gaps: Vec::new(),
            placement_gaps: Vec::new(),
            stage_gap: None,
            elements: elements.len(),
            steps: 0,
            placements: vec![PlacementCount::default(); schematron.rules.len()],
            checks: vec![CheckCount::default(); schematron.rules.len()],
            schematron,
        },
    };
    runner.globals(schematron, root);
    let mut first = 0;
    for rules in schematron.rules.chunk_by(|a, b| a.pattern == b.pattern) {
        let mut candidates = vec![Vec::new(); names.len()];
        for ((namespace, local), number) in &names {
            let name = Name {
                namespace: *namespace,
                local,
            };
            let possible = rules.iter().enumerate().filter(|(_, rule)| {
                let selector = rule.selector.as_ref();
                selector.is_none_or(|selector| selector.may_match(&name))
            });
            if let Some(place) = candidates.get_mut(*number) {
                *place = possible.map(|(index, _)| index).collect();
            }
        }
        for (node, name) in &elements {
            let candidates = candidates.get(*name).map_or(&[][..], Vec::as_slice);
            runner.pattern(*node, first, rules, candidates);
        }
        first += rules.len();
    }
    runner.outcome.steps = steps.saturating_sub(budget.remaining());
    runner.outcome.finish()
}

struct Runner<'a, 'r> {
    lists: &'r BTreeMap<String, Document<'r>>,
    functions: &'r Functions,
    budget: &'r Budget,
    /// Parts of tests that are the same for every element of this invoice.
    cache: &'r Cache<'r>,
    /// The values of the global variables, in file order. One without a value
    /// is empty here, and in `failed`.
    globals: Vec<Value<'r>>,
    failed: BTreeMap<usize, GapReason>,
    max_findings: usize,
    outcome: Outcome<'a>,
}

/// Where the search for the rule of an element ended.
enum End {
    Fired(usize),
    Undecided(usize, GapReason),
    Stopped(usize),
    NoMatch,
}

impl<'a: 'r, 'r> Runner<'a, 'r> {
    /// Evaluates the global variables for the document node, each after
    /// those it refers to. A variable that refers to one without a value has
    /// none either.
    fn globals(&mut self, schematron: &'a Schematron, root: Node<'a, 'a>) {
        self.globals = vec![Value::default(); schematron.globals.len()];
        for index in &schematron.order {
            let Some(global) = schematron.globals.get(*index) else {
                continue;
            };
            let earlier = global.references.iter().find_map(|it| self.failed.get(it));
            let result = match (&global.value, earlier) {
                (Err(reason), _) | (_, Some(reason)) => Err(reason.clone()),
                (Ok(value), None) => {
                    let value = value.evaluate(&self.context(root, &self.globals));
                    value.map_err(GapReason::from)
                }
            };
            match result {
                Ok(value) => {
                    if let Some(place) = self.globals.get_mut(*index) {
                        *place = value;
                    }
                }
                Err(reason) => {
                    if let GapReason::LimitReached(limit) = &reason {
                        self.stop(limit);
                    }
                    self.failed.insert(*index, reason);
                }
            }
        }
    }

    /// Why one of these global variables has no value.
    fn missing(&self, globals: &BTreeSet<usize>) -> Option<GapReason> {
        globals.iter().find_map(|it| self.failed.get(it)).cloned()
    }

    /// Offers one element to the rules of a pattern. `first` is the number of
    /// the first rule, and `candidates` are those that its name allows.
    fn pattern(
        &mut self,
        node: Node<'a, 'a>,
        first: usize,
        rules: &'a [Rule],
        candidates: &[usize],
    ) {
        let end = if self.outcome.stage_gap.is_some() {
            End::Stopped(0)
        } else {
            self.search(node, rules, candidates)
        };
        let places = self.outcome.placements.iter_mut().skip(first);
        for (index, place) in places.take(rules.len()).enumerate() {
            match &end {
                End::Fired(at) if index == *at => place.fired += 1,
                End::Fired(at) if index > *at => place.preempted += 1,
                End::Undecided(at, _) if index >= *at => place.undecided += 1,
                End::Stopped(at) if index >= *at => place.not_reached += 1,
                _ => place.no_match += 1,
            }
        }
        match end {
            End::Fired(at) => {
                if let Some(rule) = rules.get(at) {
                    self.checks(node, rule, first + at);
                }
            }
            End::Undecided(at, reason) => {
                if let Some(rule) = rules.get(at) {
                    let gap = PlacementGap { node, rule, reason };
                    self.outcome.placement_gaps.push(gap);
                }
            }
            End::Stopped(_) | End::NoMatch => {}
        }
        let outcome = &self.outcome;
        let findings =
            outcome.failures.len() + outcome.check_gaps.len() + outcome.placement_gaps.len();
        if findings >= self.max_findings {
            self.stop("findings");
        }
    }

    fn stop(&mut self, limit: &'static str) {
        let gap = StageGap::LimitReached(limit);
        self.outcome.stage_gap.get_or_insert(gap);
    }

    fn search(&mut self, node: Node<'a, 'a>, rules: &'a [Rule], candidates: &[usize]) -> End {
        for index in candidates {
            let rule = rules.get(*index);
            let Some((rule, selector)) = rule.and_then(|it| Some((it, it.selector.as_ref()?)))
            else {
                return End::Undecided(*index, GapReason::Unsupported);
            };
            if let Some(reason) = self.missing(&rule.selector_globals) {
                return End::Undecided(*index, reason);
            }
            match selector.matches(&self.context(node, &self.globals)) {
                Ok(true) => return End::Fired(*index),
                Ok(false) => {}
                Err(EvaluationError::LimitReached(limit)) => {
                    self.stop(limit);
                    return End::Stopped(*index);
                }
                Err(error) => return End::Undecided(*index, error.into()),
            }
        }
        End::NoMatch
    }

    fn context<'v>(
        &'v self,
        node: Node<'r, 'r>,
        variables: &'v [Value<'r>],
    ) -> DynamicContext<'v, 'r> {
        DynamicContext {
            node: Some(node),
            variables,
            documents: self.lists,
            budget: self.budget,
            cache: Some(self.cache),
            functions: Some(self.functions),
        }
    }

    fn checks(&mut self, node: Node<'a, 'a>, rule: &'a Rule, number: usize) {
        let mut variables: Vec<Value<'r>> = self.globals.clone();
        // Once a variable has no value, no test has an answer.
        let mut broken = None;
        for variable in &rule.variables {
            if let Some(reason) = self.missing(&variable.globals) {
                broken = Some(reason);
                break;
            }
            match variable.value.evaluate(&self.context(node, &variables)) {
                Ok(value) => variables.push(value),
                Err(error) => {
                    broken = Some(GapReason::from(error));
                    break;
                }
            }
        }
        for check in &rule.checks {
            let missing = self.missing(&check.globals);
            let result = match (&self.outcome.stage_gap, &broken, &check.expression, missing) {
                (Some(StageGap::LimitReached(limit)), ..) => Err(GapReason::LimitReached(limit)),
                (_, _, Err(reason), _) | (_, Some(reason), ..) => Err(reason.clone()),
                (_, _, _, Some(reason)) => Err(reason),
                (_, None, Ok(expression), None) => {
                    let value = expression.evaluate(&self.context(node, &variables));
                    let value = value.and_then(|value| value.effective_boolean());
                    value.map_err(GapReason::from)
                }
            };
            // The text is made only for a failure, as in XSLT. If it cannot
            // be made, the check has no answer.
            let result = match result {
                Ok(value) if value == check.fails_if => {
                    self.message(node, check, &variables).map(Some)
                }
                Ok(_) => Ok(None),
                Err(reason) => Err(reason),
            };
            if let Err(GapReason::LimitReached(limit)) = &result {
                self.stop(limit);
            }
            let Some(count) = self.outcome.checks.get_mut(number) else {
                continue;
            };
            match result {
                Ok(Some(message)) => {
                    count.failed += 1;
                    let failure = Failure {
                        node,
                        rule,
                        check,
                        message,
                    };
                    self.outcome.failures.push(failure);
                }
                Ok(None) => count.passed += 1,
                Err(reason) => {
                    count.gaps += 1;
                    self.outcome.check_gaps.push(CheckGap {
                        node,
                        rule,
                        check,
                        reason,
                    });
                }
            }
        }
    }
}

impl<'a: 'r, 'r> Runner<'a, 'r> {
    /// The text of a failed check, with `value-of` and `name` evaluated.
    fn message(
        &self,
        node: Node<'a, 'a>,
        check: &'a Check,
        variables: &[Value<'r>],
    ) -> Result<String, GapReason> {
        let mut text = String::new();
        for part in &check.parts {
            match part {
                Part::Text(piece) => text.push_str(piece),
                Part::Value(select) => {
                    let value = select.evaluate(&self.context(node, variables))?;
                    text.push_str(&value.joined_text());
                }
                Part::Name => text.push_str(node.written_name().unwrap_or_default()),
                Part::NameOf(path) => {
                    let value = path.evaluate(&self.context(node, variables))?;
                    let nodes = value.nodes().unwrap_or_default();
                    match (value.nodes(), nodes.as_slice()) {
                        (Some(_), []) => {}
                        (Some(_), [one]) => text.push_str(one.written_name().unwrap_or_default()),
                        _ => {
                            let message = "the path of name gives more than one node, or no node";
                            return Err(GapReason::DynamicError("XPTY0004", message.into()));
                        }
                    }
                }
            }
        }
        Ok(collapse(&text))
    }
}

impl From<EvaluationError> for GapReason {
    fn from(error: EvaluationError) -> Self {
        match error {
            EvaluationError::Dynamic { code, message } => Self::DynamicError(code, message),
            EvaluationError::LimitReached(limit) => Self::LimitReached(limit),
            EvaluationError::Unsupported(_) => Self::Unsupported,
        }
    }
}
