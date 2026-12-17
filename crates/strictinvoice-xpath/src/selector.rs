//! The contexts of rules, which are tested for one element at a time.

use strictinvoice_xml::{Name, Node};

use crate::ast::{Axis, Expr, NodeTest, Predicate, Start, Step};
use crate::evaluate::{accepts, holds};
use crate::{CompileError, DynamicContext, EvaluationError, StaticContext, parser};

/// A compiled rule context. It can only select elements.
///
/// Supported is one absolute path of child steps, separated by `/` or `//`,
/// with conditions. All official contexts have this form.
#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    steps: Vec<ElementStep>,
}

#[derive(Debug, Clone, PartialEq)]
struct ElementStep {
    /// Written as `//`: any number of elements may be in between.
    descendant: bool,
    test: NodeTest,
    conditions: Vec<Expr>,
}

impl Selector {
    /// The context of a rule has no variables.
    pub fn compile(source: &str, context: &StaticContext<'_>) -> Result<Self, CompileError> {
        let tree = parser::parse(source, context)?;
        let unsupported = |construct: &str| Err(CompileError::unsupported(construct, 0));
        let path = match tree {
            Expr::Path(Start::Root, path) => path,
            Expr::Path(Start::Context, _) => return unsupported("relative path as context"),
            _ => return unsupported("context that is not a path"),
        };
        let mut steps = Vec::new();
        let mut descendant = false;
        for step in path {
            match step {
                Step::Axis(Axis::DescendantOrSelf, NodeTest::AnyNode, predicates)
                    if predicates.is_empty() =>
                {
                    descendant = true;
                }
                Step::Axis(Axis::Child, test, predicates) if test != NodeTest::AnyNode => {
                    let mut conditions = Vec::new();
                    for predicate in predicates {
                        match predicate {
                            Predicate::Condition(condition) => conditions.push(condition),
                            Predicate::Position(_) => {
                                return unsupported("position in the path of a context");
                            }
                        }
                    }
                    steps.push(ElementStep {
                        descendant,
                        test,
                        conditions,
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
        Ok(Self { steps })
    }

    /// Whether an element with this name can match at all.
    pub fn may_match(&self, name: &Name<'_>) -> bool {
        self.steps.last().is_some_and(|step| match &step.test {
            NodeTest::AnyNode | NodeTest::AnyName => true,
            NodeTest::Name { namespace, local } => {
                local == name.local && namespace.as_deref() == name.namespace
            }
        })
    }

    /// The local names of the path, starting with the last one. `None` stands
    /// for `*`.
    pub fn names_from_the_end(&self) -> impl Iterator<Item = Option<&str>> {
        self.steps.iter().rev().map(|step| match &step.test {
            NodeTest::AnyNode | NodeTest::AnyName => None,
            NodeTest::Name { local, .. } => Some(local.as_str()),
        })
    }

    /// The file names in the calls of `document()`.
    pub fn documents(&self) -> Vec<&str> {
        let mut names = Vec::new();
        for condition in self.steps.iter().flat_map(|step| &step.conditions) {
            condition.visit(&mut |expr| {
                if let Expr::Call(crate::ast::Function::Document(name), _) = expr {
                    names.push(name.as_str());
                }
            });
        }
        names
    }

    /// Whether the path selects the context node.
    ///
    /// Conditions are evaluated only if the names on the way from the root fit,
    /// and then from the root downwards.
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
        // Each step looks at each node on the way, twice.
        let work = way.len().saturating_mul(2 * self.steps.len() + 1);
        context.budget.spend(work)?;
        Ok(self.follow(&way, None)? && self.follow(&way, Some(context))?)
    }

    /// Whether the steps lead along the way to its end. Conditions count only
    /// if there is a context.
    fn follow<'a>(
        &'a self,
        way: &[Node<'a, 'a>],
        context: Option<&DynamicContext<'_, 'a>>,
    ) -> Result<bool, EvaluationError> {
        let mut reached = vec![false; way.len()];
        if let Some(root) = reached.first_mut() {
            *root = true;
        }
        let last = way.len().saturating_sub(1);
        for (number, step) in self.steps.iter().enumerate() {
            let is_last = number + 1 == self.steps.len();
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
                    Some(context) => step.holds(*node, context)?,
                    None => true,
                };
            }
            reached = next;
        }
        Ok(reached.last().copied().unwrap_or(false))
    }
}

impl ElementStep {
    fn holds<'a>(
        &'a self,
        node: Node<'a, 'a>,
        context: &DynamicContext<'_, 'a>,
    ) -> Result<bool, EvaluationError> {
        let context = DynamicContext {
            node: Some(node),
            ..*context
        };
        for condition in &self.conditions {
            if !holds(condition, &context)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
