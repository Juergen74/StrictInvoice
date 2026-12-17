//! Finds the parts of an expression that give the same result every time they
//! are evaluated on one document, so that they are evaluated once.
//!
//! The plan gives the same result as the tree, and the same error. A shared
//! part is still evaluated only where and when the tree would evaluate it, and
//! a lookup falls back to the expression of the tree wherever it could differ.

use std::collections::BTreeSet;

use crate::ast::{Axis, Binder, Comparison, Expr, Function, Predicate, SomeEqual, Start, Step};

/// What a part depends on, apart from the documents.
#[derive(Debug, Clone, Default)]
struct Needs {
    /// The context item itself.
    focus: bool,
    /// Only the root of the tree with the context item.
    root: bool,
    /// Variables that are bound outside the part.
    variables: BTreeSet<usize>,
}

impl Needs {
    fn focus() -> Self {
        Self {
            focus: true,
            ..Self::default()
        }
    }

    fn join(&mut self, other: Self) {
        self.focus |= other.focus;
        self.root |= other.root;
        self.variables.extend(other.variables);
    }

    /// The same for every context item of one document, and for any variable.
    fn is_constant(&self) -> bool {
        !self.focus && self.variables.is_empty()
    }

    /// For a part that is evaluated with its own context item, such as a
    /// predicate: only its variables matter outside.
    fn variables_only(self) -> Self {
        Self {
            variables: self.variables,
            ..Self::default()
        }
    }
}

/// What a tree depends on. Its time grows with the size of the tree.
fn needs(expr: &Expr) -> Needs {
    let mut needs = Needs::default();
    match expr {
        Expr::Integer(_) | Expr::Decimal(_) | Expr::String(_) => {}
        Expr::ContextItem => needs.focus = true,
        Expr::Variable(number) => {
            needs.variables.insert(*number);
        }
        Expr::Sequence(items) | Expr::Or(items) | Expr::And(items) => {
            items.iter().for_each(|item| needs.join(self::needs(item)));
        }
        Expr::Arithmetic(first, rest) => {
            needs = self::needs(first);
            rest.iter()
                .for_each(|(_, operand)| needs.join(self::needs(operand)));
        }
        Expr::General(_, left, right) | Expr::Value(_, left, right) => {
            needs = self::needs(left);
            needs.join(self::needs(right));
        }
        Expr::Bind(_, values, first, body) => {
            values
                .iter()
                .for_each(|value| needs.join(self::needs(value)));
            needs.join(self::needs(body));
            let bound = *first..*first + values.len();
            needs.variables.retain(|variable| !bound.contains(variable));
        }
        Expr::CastAsBoolean(value) => needs = self::needs(value),
        Expr::If(condition, then, otherwise) => {
            needs = self::needs(condition);
            needs.join(self::needs(then));
            needs.join(self::needs(otherwise));
        }
        Expr::Call(function, arguments) => {
            // Without an argument, it reads the context item. A function of
            // the rules reads global variables, which this plan cannot see.
            needs.focus = matches!(
                (function, arguments.as_slice()),
                (
                    Function::NormalizeSpace | Function::Name | Function::String,
                    []
                ) | (Function::User(_), _)
            );
            arguments
                .iter()
                .for_each(|argument| needs.join(self::needs(argument)));
        }
        Expr::Filter(value, predicates) => {
            needs = self::needs(value);
            needs.join(predicate_needs(predicates));
        }
        Expr::Path(start, steps) => {
            match (start, steps.first()) {
                (Start::Root, _) => needs.root = true,
                (Start::Context, Some(Step::Expr(_))) => {}
                (Start::Context, _) => needs.focus = true,
            }
            for (index, step) in steps.iter().enumerate() {
                match step {
                    Step::Axis(_, _, predicates) => needs.join(predicate_needs(predicates)),
                    // A first step without a start has the outer context item.
                    Step::Expr(expr) if index == 0 && *start == Start::Context => {
                        needs.join(self::needs(expr));
                    }
                    Step::Expr(expr) => needs.join(self::needs(expr).variables_only()),
                }
            }
        }
        // Plans are not analysed again.
        Expr::Shared(..) | Expr::Lookup(..) | Expr::SomeEqual(_) => needs.focus = true,
    }
    needs
}

fn predicate_needs(predicates: &[Predicate]) -> Needs {
    let mut needs = Needs::default();
    for predicate in predicates {
        if let Predicate::Condition(condition) | Predicate::Value(condition) = predicate {
            needs.join(self::needs(condition).variables_only());
        }
    }
    needs
}

/// The plan for a compiled tree.
pub(crate) fn plan(tree: &Expr) -> Expr {
    part(tree, &Needs::focus())
}

/// The plan for a part of a whole. A constant part of a whole that is not
/// constant is shared.
fn part(expr: &Expr, whole: &Needs) -> Expr {
    let planned = rewrite(expr);
    if !whole.is_constant() && needs(expr).is_constant() && worth_sharing(&planned) {
        shared(planned)
    } else {
        planned
    }
}

fn rewrite(expr: &Expr) -> Expr {
    let whole = needs(expr);
    let parts = |items: &[Expr]| items.iter().map(|item| part(item, &whole)).collect();
    match expr {
        Expr::Integer(_)
        | Expr::Decimal(_)
        | Expr::String(_)
        | Expr::ContextItem
        | Expr::Variable(_)
        | Expr::Shared(..)
        | Expr::Lookup(..)
        | Expr::SomeEqual(_) => expr.clone(),
        Expr::Sequence(items) => Expr::Sequence(parts(items)),
        Expr::Or(items) => Expr::Or(parts(items)),
        Expr::And(items) => Expr::And(parts(items)),
        Expr::Arithmetic(first, rest) => {
            let rest = rest
                .iter()
                .map(|(operator, operand)| (*operator, part(operand, &whole)))
                .collect();
            Expr::Arithmetic(Box::new(part(first, &whole)), rest)
        }
        Expr::General(comparison, left, right) => Expr::General(
            *comparison,
            Box::new(part(left, &whole)),
            Box::new(part(right, &whole)),
        ),
        Expr::Value(comparison, left, right) => Expr::Value(
            *comparison,
            Box::new(part(left, &whole)),
            Box::new(part(right, &whole)),
        ),
        Expr::Bind(binder, values, first, body) => {
            let planned = Expr::Bind(*binder, parts(values), *first, Box::new(part(body, &whole)));
            some_equal(expr, planned)
        }
        Expr::CastAsBoolean(value) => Expr::CastAsBoolean(Box::new(part(value, &whole))),
        Expr::If(condition, then, otherwise) => Expr::If(
            Box::new(part(condition, &whole)),
            Box::new(part(then, &whole)),
            Box::new(part(otherwise, &whole)),
        ),
        Expr::Call(function, arguments) => Expr::Call(function.clone(), parts(arguments)),
        Expr::Filter(value, predicates) => {
            let planned = part(value, &whole);
            lookup(value, planned, predicates)
        }
        Expr::Path(start, steps) => path(*start, steps, &whole),
    }
}

/// Conditions are evaluated for each item, so they share what is constant.
fn conditions(predicates: &[Predicate]) -> Vec<Predicate> {
    let each = Needs::focus();
    let condition = |predicate: &Predicate| match predicate {
        Predicate::Position(position) => Predicate::Position(*position),
        Predicate::Last => Predicate::Last,
        Predicate::Condition(condition) => Predicate::Condition(part(condition, &each)),
        Predicate::Value(value) => Predicate::Value(part(value, &each)),
    };
    predicates.iter().map(condition).collect()
}

fn path(start: Start, steps: &[Step], whole: &Needs) -> Expr {
    let each = Needs::focus();
    let mut planned = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        planned.push(match step {
            Step::Axis(axis, test, predicates) => {
                Step::Axis(*axis, test.clone(), conditions(predicates))
            }
            Step::Expr(expr) if index == 0 && start == Start::Context => {
                Step::Expr(part(expr, whole))
            }
            Step::Expr(expr) => Step::Expr(part(expr, &each)),
        });
    }
    // `document('a')/list/entry[@code = $v]`: without the conditions of the
    // last step, the path is constant. Conditions count no positions, so they
    // can filter the whole path, and the first one can use an index.
    if let (Some(Step::Axis(axis, test, predicates)), Some(Step::Axis(.., planned_last))) =
        (steps.last(), planned.last_mut())
    {
        let base: Vec<Step> = steps
            .iter()
            .take(steps.len() - 1)
            .cloned()
            .chain([Step::Axis(*axis, test.clone(), Vec::new())])
            .collect();
        let base = Expr::Path(start, base);
        let all_conditions = predicates
            .iter()
            .all(|predicate| matches!(predicate, Predicate::Condition(_)));
        let key = predicates.first().and_then(key_of);
        if all_conditions && key.is_some() && needs(&base).is_constant() {
            let planned_predicates = std::mem::take(planned_last);
            let shared = shared(Expr::Path(start, planned));
            return lookup_with(shared, key, planned_predicates);
        }
    }
    Expr::Path(start, planned)
}

/// A filter on a constant value whose first condition compares a relative path
/// with a value from outside becomes a lookup.
fn lookup(value: &Expr, planned: Expr, predicates: &[Predicate]) -> Expr {
    let planned_predicates = conditions(predicates);
    let key = predicates.first().and_then(key_of);
    match planned {
        Expr::Shared(..) if needs(value).is_constant() => {
            lookup_with(planned, key, planned_predicates)
        }
        planned => Expr::Filter(Box::new(planned), planned_predicates),
    }
}

fn lookup_with(shared: Expr, key: Option<bool>, mut predicates: Vec<Predicate>) -> Expr {
    let first = match (key, predicates.first()) {
        (Some(path_is_left), Some(Predicate::Condition(condition))) => {
            Some((condition.clone(), path_is_left))
        }
        _ => None,
    };
    let Some((condition, path_is_left)) = first else {
        return Expr::Filter(Box::new(shared), predicates);
    };
    let rest = predicates.split_off(1);
    let text = format!("{shared}[{condition}] {path_is_left}").into();
    let lookup = Expr::Lookup(Box::new(shared), Box::new(condition), path_is_left, text);
    if rest.is_empty() {
        lookup
    } else {
        Expr::Filter(Box::new(lookup), rest)
    }
}

/// For `[path = value]`, where the path has only children and attributes
/// without conditions, and the value needs no context item: whether the path is
/// on the left.
fn key_of(predicate: &Predicate) -> Option<bool> {
    let Predicate::Condition(Expr::General(Comparison::Equal, left, right)) = predicate else {
        return None;
    };
    let simple = |expr: &Expr| match expr {
        Expr::Path(Start::Context, steps) => {
            !steps.is_empty()
                && steps.iter().all(|step| {
                    matches!(step, Step::Axis(Axis::Child | Axis::Attribute, _, predicates)
                        if predicates.is_empty())
                })
        }
        _ => false,
    };
    let outside = |expr: &Expr| {
        let needs = needs(expr);
        !needs.focus && !needs.root
    };
    if simple(left) && outside(right) {
        Some(true)
    } else if simple(right) && outside(left) {
        Some(false)
    } else {
        None
    }
}

/// `some $p in values satisfies key = other`, where the values are constant,
/// the key needs only the variable, and the other side does not need it.
fn some_equal(tree: &Expr, planned: Expr) -> Expr {
    let Expr::Bind(Binder::Some, values, variable, body) = tree else {
        return planned;
    };
    let ([value], Expr::General(Comparison::Equal, left, right)) = (values.as_slice(), &**body)
    else {
        return planned;
    };
    let only_variable = |expr: &Expr| {
        let needs = needs(expr);
        !needs.focus && !needs.root && needs.variables.iter().all(|used| used == variable)
    };
    let without_variable = |expr: &Expr| !needs(expr).variables.contains(variable);
    let key_is_left = if only_variable(left) && without_variable(right) {
        true
    } else if only_variable(right) && without_variable(left) {
        false
    } else {
        return planned;
    };
    if !needs(value).is_constant() {
        return planned;
    }
    let (key, other) = if key_is_left {
        (left, right)
    } else {
        (right, left)
    };
    let each = Needs::focus();
    Expr::SomeEqual(Box::new(SomeEqual {
        values: shared(rewrite(value)),
        variable: *variable,
        key: rewrite(key),
        other: part(other, &each),
        text: planned.to_string().into(),
        fallback: planned,
    }))
}

fn shared(planned: Expr) -> Expr {
    let text = planned.to_string().into();
    Expr::Shared(Box::new(planned), text)
}

/// Only what visits nodes or builds sequences. A call of `document()` alone
/// only finds the document.
fn worth_sharing(planned: &Expr) -> bool {
    let mut worth = false;
    planned.visit(&mut |expr| {
        worth |= matches!(
            expr,
            Expr::Path(..) | Expr::Filter(..) | Expr::Bind(..) | Expr::Lookup(..)
        );
    });
    worth
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::{Expression, StaticContext};

    fn plan(source: &str) -> String {
        let context = StaticContext {
            namespaces: &BTreeMap::new(),
            variables: &["x"],
            functions: None,
        };
        match Expression::compile(source, &context) {
            Ok(expression) => expression.plan.to_string(),
            Err(error) => format!("{error}"),
        }
    }

    #[test]
    fn constant_parts_are_shared() {
        let both =
            "(shared(count((/descendant-or-self::node()/child::Q{}a))) = count((child::Q{}b)))";
        assert_eq!(plan("count(//a) = count(b)"), both);
        let whole = "shared((count((/descendant-or-self::node()/child::Q{}a)) = 1))";
        assert_eq!(plan("count(//a) = 1"), whole);
        // The predicate has its own context item.
        let own = "shared(((document('a'))/child::Q{}l/child::Q{}e[((attribute::Q{}v) = .)]))";
        assert_eq!(plan("document('a')/l/e[@v = .]"), own);
        // What depends on the context item or a variable is not.
        assert_eq!(plan("count(b) = $x"), "(count((child::Q{}b)) = $v0)");
    }

    #[test]
    fn comparisons_with_constant_values_are_indexed() {
        let lookup =
            "lookup(shared(((document('a'))/child::Q{}l/child::Q{}e))[((attribute::Q{}v) = $v0)])";
        assert_eq!(plan("document('a')/l/e[@v = $x]"), lookup);
        let some = plan("some $p in //a/b satisfies normalize-space($p) = normalize-space(c)");
        assert!(some.starts_with("indexed(some $v1 in shared("), "{some}");
        // Positions count per step, so no index is used.
        let position = plan("document('a')/l/e[@v = $x][2]");
        assert!(!position.contains("lookup"), "{position}");
        // Nor where the key is not a plain path, or a binding is not `some`.
        let context = plan("document('a')/l/e[. = $x]");
        assert!(!context.contains("lookup"), "{context}");
        let every = plan("every $p in //a/b satisfies $p = c");
        assert!(!every.contains("indexed"), "{every}");
    }
}
