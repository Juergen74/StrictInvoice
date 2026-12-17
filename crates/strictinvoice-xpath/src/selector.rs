//! The contexts of rules, which are tested for one element at a time.

use strictinvoice_xml::{Name, Node};

use std::collections::BTreeSet;

use crate::ast::{Axis, Expr, NodeTest, Predicate, Start, Step};
use crate::evaluate::{accepts, evaluate, holds, is_position, selects};
use crate::lexer::{self, Token};
use crate::{CompileError, DynamicContext, EvaluationError, StaticContext, parser};

/// A compiled rule context, read as an XSLT pattern. It can only select
/// elements.
///
/// Supported is a union, with `|`, of paths of child steps, separated by `/`
/// or `//`, with predicates. A path may be absolute or relative; a relative
/// path matches wherever it ends, as if it began with `//`. A predicate that
/// is a number, written or computed, is a position among the siblings that
/// pass the step before it, as in XSLT; `last()` is not supported.
#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    /// One for each member of the union, in the order written.
    paths: Vec<Vec<ElementStep>>,
}

#[derive(Debug, Clone, PartialEq)]
struct ElementStep {
    /// Written as `//`: any number of elements may be in between.
    descendant: bool,
    test: NodeTest,
    /// No `[last()]`.
    predicates: Vec<Predicate>,
    /// Whether the predicates use neither variables nor functions of the
    /// rules, so that they give the same answer for an element every time.
    fixed: bool,
}

impl Selector {
    /// Variables in conditions are those of the context, such as the global
    /// variables of a rule file.
    pub fn compile(source: &str, context: &StaticContext<'_>) -> Result<Self, CompileError> {
        let mut paths = Vec::new();
        for (start, member) in members(source)? {
            let tree = parser::parse(member, context).map_err(|mut error| {
                error.offset += start;
                error
            })?;
            let path = path(tree).map_err(|mut error| {
                error.offset = start;
                error
            })?;
            paths.push(path);
        }
        Ok(Self { paths })
    }

    /// Whether an element with this name can match at all.
    pub fn may_match(&self, name: &Name<'_>) -> bool {
        self.paths.iter().any(|steps| {
            steps.last().is_some_and(|step| match &step.test {
                NodeTest::AnyNode | NodeTest::AnyName => true,
                NodeTest::AnyLocal(namespace) => namespace.as_deref() == name.namespace,
                NodeTest::Text => false,
                NodeTest::Name { namespace, local } => {
                    local == name.local && namespace.as_deref() == name.namespace
                }
            })
        })
    }

    /// The local names of the path, starting with the last one. `None` stands
    /// for `*`. Nothing for a union.
    pub fn names_from_the_end(&self) -> impl Iterator<Item = Option<&str>> {
        let single = match self.paths.as_slice() {
            [steps] => steps.as_slice(),
            _ => &[],
        };
        single.iter().rev().map(|step| match &step.test {
            NodeTest::AnyNode | NodeTest::AnyName | NodeTest::AnyLocal(_) | NodeTest::Text => None,
            NodeTest::Name { local, .. } => Some(local.as_str()),
        })
    }

    /// The file names in the calls of `document()`.
    pub fn documents(&self) -> Vec<&str> {
        let mut names = Vec::new();
        for condition in self.conditions() {
            condition.visit(&mut |expr| {
                if let Expr::Call(crate::ast::Function::Document(name), _) = expr {
                    names.push(name.as_str());
                }
            });
        }
        names
    }

    /// The numbers of the variables in scope that the conditions refer to.
    pub fn variables(&self, in_scope: usize) -> BTreeSet<usize> {
        let mut numbers = BTreeSet::new();
        for condition in self.conditions() {
            condition.visit(&mut |expr| {
                if let Expr::Variable(number) = expr
                    && *number < in_scope
                {
                    numbers.insert(*number);
                }
            });
        }
        numbers
    }

    /// The numbers of the [`Functions`](crate::Functions) that the
    /// conditions call.
    pub fn functions(&self) -> BTreeSet<usize> {
        let mut numbers = BTreeSet::new();
        for condition in self.conditions() {
            condition.visit(&mut |expr| {
                if let Expr::Call(crate::ast::Function::User(call), _) = expr {
                    numbers.insert(call.index);
                }
            });
        }
        numbers
    }

    fn conditions(&self) -> impl Iterator<Item = &Expr> {
        let steps = self.paths.iter().flatten();
        let predicates = steps.flat_map(|step| &step.predicates);
        predicates.filter_map(|predicate| match predicate {
            Predicate::Condition(expr) | Predicate::Value(expr) => Some(expr),
            Predicate::Position(_) | Predicate::Last => None,
        })
    }

    /// Whether the pattern selects the context node.
    ///
    /// For each member of the union, conditions are evaluated only if the
    /// names on the way from the root fit, and then from the root downwards.
    /// The members are tried in order, and the first that selects the node
    /// ends the search.
    pub fn matches<'a>(
        &'a self,
        context: &DynamicContext<'_, 'a>,
    ) -> Result<bool, EvaluationError> {
        let Some(node) = context.node else {
            return Ok(false);
        };
        // The document node comes first, and the node itself last.
        let mut way: Vec<_> = std::iter::successors(Some(node), Node::parent).collect();
        way.reverse();
        for steps in &self.paths {
            // Each step looks at each node on the way, twice.
            let work = way.len().saturating_mul(2 * steps.len() + 1);
            context.budget.spend(work)?;
            if follow(steps, &way, None)? && follow(steps, &way, Some(context))? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// The members of a union, each with its offset. `|` counts only outside
/// brackets, parentheses and string literals.
fn members(source: &str) -> Result<Vec<(usize, &str)>, CompileError> {
    let mut members = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0;
    for (token, offset) in lexer::tokens(source)? {
        match token {
            Token::Symbol("(" | "[") => depth += 1,
            Token::Symbol(")" | "]") => depth = depth.saturating_sub(1),
            Token::Symbol("|") if depth == 0 => {
                members.push((start, &source[start..offset]));
                start = offset + 1;
            }
            Token::End => members.push((start, &source[start..])),
            _ => {}
        }
    }
    Ok(members)
}

/// The steps of one member of a union.
fn path(tree: Expr) -> Result<Vec<ElementStep>, CompileError> {
    let unsupported = |construct: &str| Err(CompileError::unsupported(construct, 0));
    let (start, path) = match tree {
        Expr::Path(start @ (Start::Root | Start::Context), path) => (start, path),
        _ => return unsupported("context that is not a path"),
    };
    let mut steps = Vec::new();
    // A relative pattern matches below any ancestor, as if it began with `//`.
    let mut descendant = start == Start::Context;
    for step in path {
        match step {
            Step::Axis(Axis::DescendantOrSelf, NodeTest::AnyNode, predicates)
                if predicates.is_empty() =>
            {
                descendant = true;
            }
            Step::Axis(Axis::Child, test, predicates)
                if !matches!(test, NodeTest::AnyNode | NodeTest::Text) =>
            {
                if predicates.contains(&Predicate::Last) {
                    return unsupported("last() in the path of a context");
                }
                let mut fixed = true;
                for predicate in &predicates {
                    if let Predicate::Condition(expr) | Predicate::Value(expr) = predicate {
                        expr.visit(&mut |expr| {
                            fixed &= !matches!(
                                expr,
                                Expr::Variable(_) | Expr::Call(crate::ast::Function::User(_), _)
                            );
                        });
                    }
                }
                steps.push(ElementStep {
                    descendant,
                    test,
                    predicates,
                    fixed,
                });
                descendant = false;
            }
            Step::Axis(Axis::Attribute, ..) => {
                return unsupported("context that selects attributes");
            }
            _ => return unsupported("context with a step that is not a child element"),
        }
    }
    if steps.is_empty() || descendant {
        return unsupported("context that selects the document node");
    }
    Ok(steps)
}

/// Whether the steps lead along the way to its end. Conditions count only if
/// there is a context.
fn follow<'a>(
    steps: &'a [ElementStep],
    way: &[Node<'a, 'a>],
    context: Option<&DynamicContext<'_, 'a>>,
) -> Result<bool, EvaluationError> {
    let mut reached = vec![false; way.len()];
    if let Some(root) = reached.first_mut() {
        *root = true;
    }
    let last = way.len().saturating_sub(1);
    for (number, step) in steps.iter().enumerate() {
        let is_last = number + 1 == steps.len();
        let mut next = vec![false; way.len()];
        let mut above = false;
        for (place, ((before, node), after)) in reached
            .iter()
            .zip(way.iter().skip(1))
            .zip(next.iter_mut().skip(1))
            .enumerate()
        {
            above = *before || (above && step.descendant);
            // The last step must reach the end of the way, and nothing else
            // counts. Its conditions are not evaluated anywhere else.
            if !above || (is_last && place + 1 != last) {
                continue;
            }
            if !accepts(&step.test, node, Axis::Child) {
                continue;
            }
            *after = match context {
                Some(context) if is_last => step.holds(*node, context)?,
                Some(context) => step.holds_above(*node, context)?,
                None => true,
            };
        }
        reached = next;
    }
    Ok(reached.last().copied().unwrap_or(false))
}

impl ElementStep {
    /// As [`Self::holds`], for a step above the last one. Such an element is
    /// on the way of many others, such as all lines of an invoice, so the
    /// answer is kept for the document if it cannot change.
    fn holds_above<'a>(
        &'a self,
        node: Node<'a, 'a>,
        context: &DynamicContext<'_, 'a>,
    ) -> Result<bool, EvaluationError> {
        let cache = match context.cache {
            Some(cache) if self.fixed && !self.predicates.is_empty() => cache,
            _ => return self.holds(node, context),
        };
        let key = (
            std::ptr::from_ref(self) as usize,
            std::ptr::from_ref(node.document()) as usize,
            node.span().start,
        );
        let kept = cache.conditions.borrow().get(&key).copied();
        if let Some(kept) = kept {
            context.budget.spend(1)?;
            return Ok(kept);
        }
        let holds = self.holds(node, context)?;
        if cache.reserve(1) {
            cache.conditions.borrow_mut().insert(key, holds);
        }
        Ok(holds)
    }

    /// Whether the node, which passes the test, passes the predicates.
    fn holds<'a>(
        &'a self,
        node: Node<'a, 'a>,
        context: &DynamicContext<'_, 'a>,
    ) -> Result<bool, EvaluationError> {
        self.holds_first(self.predicates.len(), node, context)
    }

    /// Whether the node passes the first `count` predicates.
    fn holds_first<'a>(
        &'a self,
        count: usize,
        node: Node<'a, 'a>,
        context: &DynamicContext<'_, 'a>,
    ) -> Result<bool, EvaluationError> {
        let at = DynamicContext {
            node: Some(node),
            ..*context
        };
        for (number, predicate) in self.predicates.iter().take(count).enumerate() {
            let passes = match predicate {
                Predicate::Condition(condition) => holds(condition, &at)?,
                Predicate::Position(position) => self.position(number, node, context)? == *position,
                Predicate::Value(value) => {
                    let value = evaluate(value, &at)?;
                    if is_position(&value) {
                        let position = self.position(number, node, context)?;
                        selects(value.items, position)?
                    } else {
                        value.effective_boolean()?
                    }
                }
                // Refused when compiling.
                Predicate::Last => false,
            };
            if !passes {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The position of the node among its siblings that pass the test and the
    /// first `count` predicates.
    fn position<'a>(
        &'a self,
        count: usize,
        node: Node<'a, 'a>,
        context: &DynamicContext<'_, 'a>,
    ) -> Result<usize, EvaluationError> {
        let siblings = node
            .parent()
            .into_iter()
            .flat_map(|parent| parent.children());
        let mut position = 0;
        for sibling in siblings {
            context.budget.spend(1)?;
            if accepts(&self.test, &sibling, Axis::Child)
                && self.holds_first(count, sibling, context)?
            {
                position += 1;
            }
            if sibling == node {
                break;
            }
        }
        Ok(position)
    }
}
