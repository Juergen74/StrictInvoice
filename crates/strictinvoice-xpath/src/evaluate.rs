//! Evaluation from left to right, the same on every run.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::rc::Rc;

use bigdecimal::{BigDecimal, ToPrimitive};
use strictinvoice_xml::{Document, Name, Node, NodeKind};

use crate::ast::{
    Axis, Binder, Comparison, Expr, Function, NodeTest, Predicate, SomeEqual, Start, Step, UserCall,
};
use crate::function::{self, Instruction, VariableValue};
use crate::pattern::Pattern;
use crate::value::{self, Item, Value};
use crate::{EvaluationError, Functions, MAX_CALLS, MAX_ITEMS};

type Result<T> = std::result::Result<T, EvaluationError>;

/// What an expression can see while it is evaluated. The result can refer to
/// the documents, but not to the list of variables.
#[derive(Debug, Clone, Copy)]
pub struct DynamicContext<'v, 'a> {
    pub node: Option<Node<'a, 'a>>,
    /// Values in the order of [`StaticContext::variables`](crate::StaticContext).
    pub variables: &'v [Value<'a>],
    /// What `document()` returns, by file name.
    pub documents: &'a BTreeMap<String, Document<'a>>,
    pub budget: &'v Budget,
    /// Results that are the same for all evaluations on the same documents.
    /// Without it, everything is evaluated each time.
    pub cache: Option<&'v Cache<'a>>,
    /// The functions that were known when compiling. Their bodies see the
    /// first variables as their globals.
    pub functions: Option<&'a Functions>,
}

/// Results of the parts of expressions that do not depend on the context item
/// or on variables, for evaluations on the same documents. Such a part is still
/// evaluated where it would be without the cache, and only the first time.
/// Errors are kept as well, except reached limits.
#[derive(Default)]
pub struct Cache<'a> {
    values: RefCell<HashMap<Key<'a>, Shared<'a>>>,
    /// For each lookup: the positions of the items by the text of their path.
    /// `None` if the value cannot be indexed.
    indexes: RefCell<HashMap<Key<'a>, Option<Rc<Index>>>>,
    /// Regular expressions that were computed, by their text.
    patterns: RefCell<HashMap<String, Rc<Pattern>>>,
    /// Whether an element passes the conditions of a step of a rule context
    /// above its last step, for conditions without variables or functions of
    /// the rules: by the address of the step and the element.
    pub(crate) conditions: RefCell<HashMap<(usize, usize, usize), bool>>,
    /// Items and index entries kept, which are limited like one sequence.
    size: Cell<usize>,
}

/// The text of the part of the plan, and the address of the document of the
/// context item, or 0.
type Key<'a> = (&'a str, usize);
type Shared<'a> = std::result::Result<Rc<Vec<Item<'a>>>, EvaluationError>;
type Index = HashMap<String, Vec<usize>>;

impl Cache<'_> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `more` items still fit. Otherwise nothing more is kept.
    pub(crate) fn reserve(&self, more: usize) -> bool {
        let size = self.size.get().saturating_add(more);
        let fits = size <= MAX_ITEMS;
        if fits {
            self.size.set(size);
        }
        fits
    }
}

impl fmt::Debug for Cache<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cache")
            .field("values", &self.values.borrow().len())
            .field("indexes", &self.indexes.borrow().len())
            .field("size", &self.size.get())
            .finish()
    }
}

/// The work that is left for all evaluations that share it.
///
/// A step is about one node, one item, or one byte of text.
#[derive(Debug)]
pub struct Budget {
    remaining: Cell<u64>,
}

impl Budget {
    pub fn new(steps: u64) -> Self {
        Self {
            remaining: Cell::new(steps),
        }
    }

    pub fn remaining(&self) -> u64 {
        self.remaining.get()
    }

    pub(crate) fn spend(&self, steps: usize) -> Result<()> {
        let steps = u64::try_from(steps).unwrap_or(u64::MAX);
        let left = self.remaining.get().checked_sub(steps);
        // Afterwards, nothing else runs either.
        self.remaining.set(left.unwrap_or(0));
        left.map(|_| ())
            .ok_or(EvaluationError::LimitReached("evaluation steps"))
    }
}

pub(crate) fn evaluate<'a>(expr: &'a Expr, context: &DynamicContext<'_, 'a>) -> Result<Value<'a>> {
    evaluate_within(expr, context, MAX_ITEMS)
}

/// The value of a predicate for one node.
pub(crate) fn holds<'a>(expr: &'a Expr, context: &DynamicContext<'_, 'a>) -> Result<bool> {
    evaluate(expr, context)?.effective_boolean()
}

fn evaluate_within<'a>(
    expr: &'a Expr,
    context: &DynamicContext<'_, 'a>,
    max_items: usize,
) -> Result<Value<'a>> {
    let mut evaluator = Evaluator {
        variables: context.variables.iter().map(Cow::Borrowed).collect(),
        outer: context.variables,
        documents: context.documents,
        budget: context.budget,
        cache: context.cache,
        functions: context.functions,
        calls: 0,
        max_items,
    };
    let items = evaluator.expr(expr, context.node.map(Item::Node).as_ref())?;
    Ok(Value { items })
}

struct Evaluator<'v, 'a> {
    variables: Vec<Cow<'v, Value<'a>>>,
    /// The variables of the context, which start with the globals of the
    /// functions.
    outer: &'v [Value<'a>],
    documents: &'a BTreeMap<String, Document<'a>>,
    budget: &'v Budget,
    cache: Option<&'v Cache<'a>>,
    functions: Option<&'a Functions>,
    /// Calls of functions that have not returned.
    calls: usize,
    /// Items of one sequence. Tests use a smaller value.
    max_items: usize,
}

const ITEMS: &str = "items in a sequence";

type Focus<'f, 'a> = Option<&'f Item<'a>>;

impl<'a> Evaluator<'_, 'a> {
    fn expr(&mut self, expr: &'a Expr, focus: Focus<'_, 'a>) -> Result<Vec<Item<'a>>> {
        self.budget.spend(1)?;
        let item = match expr {
            Expr::Integer(digits) => Item::Integer(value::parse_decimal(digits)?),
            Expr::Decimal(digits) => Item::Decimal(value::parse_decimal(digits)?),
            Expr::String(text) => Item::String(Cow::Borrowed(text)),
            Expr::ContextItem => required(focus)?.clone(),
            Expr::Variable(number) => {
                let variable = self.variables.get(*number).ok_or_else(|| {
                    EvaluationError::dynamic("XPDY0002", "a variable has no value")
                })?;
                self.budget.spend(variable.items.len())?;
                return Ok(variable.items.clone());
            }
            Expr::Sequence(members) => {
                let mut items = Vec::new();
                for member in members {
                    let more = self.expr(member, focus)?;
                    self.append(&mut items, more)?;
                }
                return Ok(items);
            }
            Expr::Or(operands) => Item::Boolean(self.any(operands, focus, true)?),
            Expr::And(operands) => Item::Boolean(!self.any(operands, focus, false)?),
            Expr::Arithmetic(first, rest) => return self.arithmetic(first, rest, focus),
            Expr::General(comparison, left, right) => {
                let left = self.atoms(left, focus)?;
                let right = self.atoms(right, focus)?;
                Item::Boolean(self.general(*comparison, &left, &right)?)
            }
            Expr::Value(comparison, left, right) => {
                let Some(left) = self.optional(left, focus)? else {
                    return Ok(Vec::new());
                };
                let Some(right) = self.optional(right, focus)? else {
                    return Ok(Vec::new());
                };
                Item::Boolean(value::value_pair(*comparison, &left, &right)?)
            }
            Expr::Bind(binder, values, _, body) => return self.bind(*binder, values, body, focus),
            Expr::If(condition, then, otherwise) => {
                let branch = if self.condition(condition, focus)? {
                    then
                } else {
                    otherwise
                };
                return self.expr(branch, focus);
            }
            Expr::CastAsBoolean(operand) => {
                let operand = self.optional(operand, focus)?.ok_or_else(no_item)?;
                Item::Boolean(operand.to_boolean()?)
            }
            Expr::Call(function, arguments) => return self.call(function, arguments, focus),
            Expr::Filter(value, predicates) => {
                let mut items = self.expr(value, focus)?;
                for predicate in predicates {
                    items = self.filter(items, predicate)?;
                }
                return Ok(items);
            }
            Expr::Path(start, steps) => return self.path(*start, steps, focus),
            Expr::Shared(part, text) => {
                let items = self.shared(part, text, focus)?;
                // Copying the items is work as well.
                self.budget.spend(items.len())?;
                return Ok(Rc::try_unwrap(items).unwrap_or_else(|items| (*items).clone()));
            }
            Expr::SomeEqual(some) => Item::Boolean(self.some_equal(some, focus)?),
            Expr::Lookup(value, condition, path_is_left, text) => {
                return self.lookup(value, condition, *path_is_left, text, focus);
            }
        };
        Ok(vec![item])
    }

    /// The result of a part that is the same for all context items of one
    /// document. A result that is kept costs one step when it is used again.
    fn shared(
        &mut self,
        part: &'a Expr,
        text: &'a str,
        focus: Focus<'_, 'a>,
    ) -> Result<Rc<Vec<Item<'a>>>> {
        let Some(cache) = self.cache else {
            return self.expr(part, focus).map(Rc::new);
        };
        let key = key(text, focus);
        let kept = cache.values.borrow().get(&key).cloned();
        if let Some(kept) = kept {
            self.budget.spend(1)?;
            return kept;
        }
        let result = self.expr(part, focus).map(Rc::new);
        let size = result.as_ref().map_or(1, |items| items.len().max(1));
        let keep = !matches!(result, Err(EvaluationError::LimitReached(_)));
        if keep && cache.reserve(size) {
            cache.values.borrow_mut().insert(key, result.clone());
        }
        result
    }

    /// `value[condition]`, where the condition compares a path with a value
    /// that needs no context item. With an index, that value is evaluated once,
    /// and only the matching items are visited. Otherwise, or if the value has
    /// items other than strings and text, it is an ordinary filter.
    fn lookup(
        &mut self,
        value: &'a Expr,
        condition: &'a Expr,
        path_is_left: bool,
        text: &'a str,
        focus: Focus<'_, 'a>,
    ) -> Result<Vec<Item<'a>>> {
        let (Expr::Shared(part, part_text), Expr::General(_, left, right), Some(cache)) =
            (value, condition, self.cache)
        else {
            let items = self.expr(value, focus)?;
            return self.filter_by(items, condition);
        };
        let items = self.shared(part, part_text, focus)?;
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let (path, other) = if path_is_left {
            (left, right)
        } else {
            (right, left)
        };
        let index = self.index(cache, key(text, focus), &items, |this, item| {
            this.atoms(path, Some(item))
        })?;
        let wanted = match &index {
            Some(_) => self.atoms(other, focus)?,
            None => Vec::new(),
        };
        let texts: Option<Vec<&str>> = wanted
            .iter()
            .map(|item| match item {
                Item::String(text) | Item::Untyped(text) => Some(&**text),
                _ => None,
            })
            .collect();
        let (Some(index), Some(texts)) = (index, texts) else {
            let items = Rc::try_unwrap(items).unwrap_or_else(|items| (*items).clone());
            return self.filter_by(items, condition);
        };
        let mut positions: Vec<usize> = texts
            .iter()
            .filter_map(|text| index.get(*text))
            .flatten()
            .copied()
            .collect();
        positions.sort_unstable();
        positions.dedup();
        self.budget.spend(1 + wanted.len() + positions.len())?;
        Ok(positions
            .into_iter()
            .filter_map(|position| items.get(position).cloned())
            .collect())
    }

    /// `some $v in values satisfies key = other` with an index of the keys of
    /// all values. Where that could differ from the expression, because a key
    /// has an error or a value that is not text, the expression is evaluated.
    fn some_equal(&mut self, some: &'a SomeEqual, focus: Focus<'_, 'a>) -> Result<bool> {
        let (Expr::Shared(part, part_text), Some(cache)) = (&some.values, self.cache) else {
            return self.condition(&some.fallback, focus);
        };
        let items = self.shared(part, part_text, focus)?;
        if items.is_empty() {
            return Ok(false);
        }
        let index = self.index(cache, key(&some.text, focus), &items, |this, item| {
            this.variables.push(Cow::Owned(item.clone().into()));
            let keys = this.atoms(&some.key, focus);
            this.variables.pop();
            keys
        })?;
        let Some(index) = index else {
            return self.condition(&some.fallback, focus);
        };
        let others = self.atoms(&some.other, focus)?;
        self.budget.spend(1 + others.len())?;
        let mut found = false;
        for other in &others {
            match other {
                Item::String(text) | Item::Untyped(text) => found |= index.contains_key(&**text),
                _ => return self.condition(&some.fallback, focus),
            }
        }
        Ok(found)
    }

    /// The positions of the items by the texts that `keys` gives for each,
    /// built once. `None` if an item is not a node, or a key is not text, or
    /// `keys` has an error other than a limit.
    fn index(
        &mut self,
        cache: &Cache<'a>,
        key: Key<'a>,
        items: &[Item<'a>],
        keys: impl Fn(&mut Self, &Item<'a>) -> Result<Vec<Item<'a>>>,
    ) -> Result<Option<Rc<Index>>> {
        if let Some(kept) = cache.indexes.borrow().get(&key) {
            self.budget.spend(1)?;
            return Ok(kept.clone());
        }
        let mut index = Index::new();
        let mut entries = 0;
        let mut complete = true;
        'items: for (position, item) in items.iter().enumerate() {
            if !matches!(item, Item::Node(_)) {
                complete = false;
                break;
            }
            let found = match keys(self, item) {
                Ok(found) => found,
                Err(EvaluationError::LimitReached(limit)) => {
                    return Err(EvaluationError::LimitReached(limit));
                }
                Err(EvaluationError::Dynamic { .. } | EvaluationError::Unsupported(_)) => {
                    complete = false;
                    break;
                }
            };
            for text in found {
                let (Item::String(text) | Item::Untyped(text)) = text else {
                    complete = false;
                    break 'items;
                };
                entries += 1;
                index.entry(text.into_owned()).or_default().push(position);
            }
        }
        let index = complete.then(|| Rc::new(index));
        if cache.reserve(entries.max(1)) {
            cache.indexes.borrow_mut().insert(key, index.clone());
        }
        Ok(index)
    }

    fn filter_by(&mut self, items: Vec<Item<'a>>, condition: &'a Expr) -> Result<Vec<Item<'a>>> {
        let mut kept = Vec::new();
        for item in items {
            if self.condition(condition, Some(&item))? {
                kept.push(item);
            }
        }
        Ok(kept)
    }

    /// Every sequence that can be longer than its parts is built here or with
    /// `push`. The limit is checked before the items are added.
    fn append(&self, items: &mut Vec<Item<'a>>, more: Vec<Item<'a>>) -> Result<()> {
        if items.len() + more.len() > self.max_items {
            return Err(EvaluationError::LimitReached(ITEMS));
        }
        if items.is_empty() {
            *items = more;
        } else {
            items.extend(more);
        }
        Ok(())
    }

    /// Adds a string. The work is paid before the text is copied.
    fn push(&self, items: &mut Vec<Item<'a>>, text: &str) -> Result<()> {
        if items.len() >= self.max_items {
            return Err(EvaluationError::LimitReached(ITEMS));
        }
        self.budget.spend(1 + text.len())?;
        items.push(Item::String(text.to_owned().into()));
        Ok(())
    }

    fn condition(&mut self, expr: &'a Expr, focus: Focus<'_, 'a>) -> Result<bool> {
        // A kept sequence that starts with a node is true without a copy.
        if let Expr::Shared(part, text) = expr {
            let items = self.shared(part, text, focus)?;
            match items.first() {
                None => return Ok(false),
                Some(Item::Node(_)) => return Ok(true),
                Some(_) => {}
            }
            self.budget.spend(items.len())?;
            let items = items.as_ref().clone();
            return Value { items }.effective_boolean();
        }
        let items = self.expr(expr, focus)?;
        Value { items }.effective_boolean()
    }

    /// The number of items, without a copy of a kept sequence.
    fn count(&mut self, expr: &'a Expr, focus: Focus<'_, 'a>) -> Result<usize> {
        match expr {
            Expr::Shared(part, text) => Ok(self.shared(part, text, focus)?.len()),
            _ => Ok(self.expr(expr, focus)?.len()),
        }
    }

    /// Whether any operand has this value. Stops at the first one.
    fn any(&mut self, operands: &'a [Expr], focus: Focus<'_, 'a>, wanted: bool) -> Result<bool> {
        for operand in operands {
            if self.condition(operand, focus)? == wanted {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The items with the text of nodes in their place.
    fn atoms(&mut self, expr: &'a Expr, focus: Focus<'_, 'a>) -> Result<Vec<Item<'a>>> {
        let items = self.expr(expr, focus)?;
        items.into_iter().map(|item| self.atom(item)).collect()
    }

    fn atom(&self, item: Item<'a>) -> Result<Item<'a>> {
        if let Item::Node(node) = &item {
            // Not more than the work to collect the text.
            self.budget.spend(match node.kind() {
                NodeKind::Document | NodeKind::Element => node.span().len(),
                NodeKind::Attribute | NodeKind::Text => 1,
            })?;
        }
        Ok(item.atomize())
    }

    /// At most one atomic value.
    fn optional(&mut self, expr: &'a Expr, focus: Focus<'_, 'a>) -> Result<Option<Item<'a>>> {
        let mut items = self.expr(expr, focus)?;
        if items.len() > 1 {
            let message = format!("expected one item, found {}", items.len());
            return Err(EvaluationError::dynamic("XPTY0004", message));
        }
        items.pop().map(|item| self.atom(item)).transpose()
    }

    /// An optional string argument. Nothing is the empty string.
    fn text(&mut self, expr: &'a Expr, focus: Focus<'_, 'a>) -> Result<Cow<'a, str>> {
        let text = match self.optional(expr, focus)? {
            Some(item) => item.expect_text()?,
            None => Cow::Borrowed(""),
        };
        self.budget.spend(text.len())?;
        Ok(text)
    }

    fn number(&mut self, expr: &'a Expr, focus: Focus<'_, 'a>) -> Result<Option<Item<'a>>> {
        let item = self.optional(expr, focus)?;
        item.map(Item::expect_number).transpose()
    }

    fn general(
        &self,
        comparison: Comparison,
        left: &[Item<'a>],
        right: &[Item<'a>],
    ) -> Result<bool> {
        for a in left {
            self.budget.spend(right.len())?;
            for b in right {
                if value::general_pair(comparison, a, b)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn arithmetic(
        &mut self,
        first: &'a Expr,
        rest: &'a [(crate::ast::Arithmetic, Expr)],
        focus: Focus<'_, 'a>,
    ) -> Result<Vec<Item<'a>>> {
        let Some(mut result) = self.number(first, focus)? else {
            return Ok(Vec::new());
        };
        for (operator, operand) in rest {
            let Some(operand) = self.number(operand, focus)? else {
                return Ok(Vec::new());
            };
            result = value::arithmetic(*operator, &result, &operand)?;
        }
        Ok(vec![result])
    }

    fn bind(
        &mut self,
        binder: Binder,
        values: &'a [Expr],
        body: &'a Expr,
        focus: Focus<'_, 'a>,
    ) -> Result<Vec<Item<'a>>> {
        let mut results = Vec::new();
        let decided = self.bind_next(binder, values, body, focus, &mut results)?;
        Ok(match binder {
            Binder::For => results,
            Binder::Some => vec![Item::Boolean(decided)],
            Binder::Every => vec![Item::Boolean(!decided)],
        })
    }

    /// Returns true if the rest cannot change the result any more.
    fn bind_next(
        &mut self,
        binder: Binder,
        values: &'a [Expr],
        body: &'a Expr,
        focus: Focus<'_, 'a>,
        results: &mut Vec<Item<'a>>,
    ) -> Result<bool> {
        let Some((value, values)) = values.split_first() else {
            return Ok(match binder {
                Binder::For => {
                    let items = self.expr(body, focus)?;
                    self.append(results, items)?;
                    false
                }
                Binder::Some => self.condition(body, focus)?,
                Binder::Every => !self.condition(body, focus)?,
            });
        };
        for item in self.expr(value, focus)? {
            self.variables.push(Cow::Owned(item.into()));
            let decided = self.bind_next(binder, values, body, focus, results)?;
            self.variables.pop();
            if decided {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn filter(&mut self, items: Vec<Item<'a>>, predicate: &'a Predicate) -> Result<Vec<Item<'a>>> {
        match predicate {
            Predicate::Position(position) => {
                let index = position.checked_sub(1);
                let item = index.and_then(|index| items.into_iter().nth(index));
                Ok(item.into_iter().collect())
            }
            Predicate::Last => Ok(items.into_iter().last().into_iter().collect()),
            Predicate::Condition(condition) => self.filter_by(items, condition),
            Predicate::Value(value) => {
                let mut kept = Vec::new();
                for (index, item) in items.into_iter().enumerate() {
                    let result = self.expr(value, Some(&item))?;
                    if selects(result, index + 1)? {
                        kept.push(item);
                    }
                }
                Ok(kept)
            }
        }
    }

    fn path(
        &mut self,
        start: Start,
        steps: &'a [Step],
        focus: Focus<'_, 'a>,
    ) -> Result<Vec<Item<'a>>> {
        let (mut current, steps) = match (start, steps) {
            (Start::Root, _) => {
                let root = context_node(required(focus)?)?.document().root();
                (vec![Item::Node(root)], steps)
            }
            // Such a first step may not need a context item.
            (Start::Context, [Step::Expr(expr), steps @ ..]) => {
                let items = self.expr(expr, focus)?;
                // A path returns its nodes in order, also if it has one step.
                (document_order(items)?, steps)
            }
            (Start::Context, _) => (vec![required(focus)?.clone()], steps),
        };
        for step in steps {
            let mut next = Vec::new();
            for item in &current {
                let found = match step {
                    Step::Axis(axis, test, predicates) => {
                        let node = context_node(item)?;
                        let mut found = self.axis(node, *axis, test)?;
                        for predicate in predicates {
                            found = self.filter(found, predicate)?;
                        }
                        found
                    }
                    Step::Expr(expr) => self.expr(expr, Some(item))?,
                };
                self.append(&mut next, found)?;
            }
            // The result of one forward step is in order already.
            let ordered = match step {
                Step::Axis(Axis::Ancestor | Axis::PrecedingSibling, ..) | Step::Expr(_) => false,
                Step::Axis(..) => current.len() == 1,
            };
            if !ordered {
                self.budget.spend(next.len())?;
                next = document_order(next)?;
            }
            current = next;
        }
        Ok(current)
    }

    /// The nodes on an axis, counted away from the node.
    fn axis(&self, node: Node<'a, 'a>, axis: Axis, test: &NodeTest) -> Result<Vec<Item<'a>>> {
        let mut found = Vec::new();
        let mut visit = |node: Node<'a, 'a>| {
            self.budget.spend(1)?;
            if accepts(test, &node, axis) {
                found.push(Item::Node(node));
            }
            Ok::<(), EvaluationError>(())
        };
        match axis {
            Axis::Child => node.children().try_for_each(visit)?,
            Axis::Attribute => node.attributes().try_for_each(visit)?,
            Axis::Parent => node.parent().into_iter().try_for_each(visit)?,
            Axis::Ancestor => {
                std::iter::successors(node.parent(), Node::parent).try_for_each(visit)?;
            }
            Axis::DescendantOrSelf => node.descendants_or_self().try_for_each(&mut visit)?,
            Axis::Itself => visit(node)?,
            Axis::PrecedingSibling => {
                // An attribute has no siblings.
                let parent = node.parent().filter(|_| node.kind() != NodeKind::Attribute);
                let siblings = parent.into_iter().flat_map(|parent| parent.children());
                let before: Vec<_> = siblings.take_while(|sibling| *sibling != node).collect();
                before.into_iter().rev().try_for_each(visit)?;
            }
        }
        Ok(found)
    }

    fn call(
        &mut self,
        function: &'a Function,
        arguments: &'a [Expr],
        focus: Focus<'_, 'a>,
    ) -> Result<Vec<Item<'a>>> {
        let item = match (function, arguments) {
            (Function::Boolean, [value]) => Item::Boolean(self.condition(value, focus)?),
            (Function::DistinctValues, [items]) => return self.distinct(items, focus),
            (Function::EndsWith, [text, part]) => {
                let text = self.text(text, focus)?;
                let part = self.text(part, focus)?;
                Item::Boolean(text.ends_with(&*part))
            }
            (Function::StartsWith, [text, part]) => {
                let text = self.text(text, focus)?;
                let part = self.text(part, focus)?;
                Item::Boolean(text.starts_with(&*part))
            }
            (Function::Integer, [value]) => {
                let Some(item) = self.optional(value, focus)? else {
                    return Ok(Vec::new());
                };
                Item::Integer(item.to_integer()?)
            }
            (Function::MatchesComputed, [text, pattern]) => {
                let text = self.text(text, focus)?;
                let pattern = self.text(pattern, focus)?;
                let pattern = self.pattern(&pattern)?;
                self.budget.spend(pattern.running_steps(text.len()))?;
                Item::Boolean(pattern.is_match(&text))
            }
            (Function::Name, arguments) => {
                let item = match arguments {
                    [] => Some(required(focus)?.clone()),
                    _ => {
                        let mut items = Vec::new();
                        for argument in arguments {
                            items = self.expr(argument, focus)?;
                        }
                        if items.len() > 1 {
                            let message = format!("expected one node, found {}", items.len());
                            return Err(EvaluationError::dynamic("XPTY0004", message));
                        }
                        items.pop()
                    }
                };
                let name = match &item {
                    None => "",
                    Some(Item::Node(node)) => node.written_name().unwrap_or_default(),
                    Some(_) => {
                        let message = "name() needs a node";
                        return Err(EvaluationError::dynamic("XPTY0004", message));
                    }
                };
                Item::String(Cow::Borrowed(name))
            }
            (Function::Replace(pattern, replacement), [text]) => {
                let text = self.text(text, focus)?;
                if pattern.is_match("") {
                    let message = "the pattern of replace matches the empty string";
                    return Err(EvaluationError::dynamic("FORX0003", message));
                }
                self.budget.spend(pattern.running_steps(text.len()))?;
                let replaced = pattern.replace_all(&text, replacement).into_owned();
                self.budget.spend(replaced.len())?;
                Item::String(replaced.into())
            }
            (Function::String, arguments) => {
                let item = match arguments {
                    [] => Some(self.atom(required(focus)?.clone())?),
                    _ => {
                        let mut item = None;
                        for argument in arguments {
                            item = self.optional(argument, focus)?;
                        }
                        item
                    }
                };
                let text = item.map_or(Cow::Borrowed(""), Item::into_text);
                self.budget.spend(text.len())?;
                Item::String(text)
            }
            (Function::StringJoin, [items, separator]) => {
                let items = self.atoms(items, focus)?;
                let separator = self.text(separator, focus)?;
                let mut joined = String::new();
                for (index, item) in items.into_iter().enumerate() {
                    let text = item.expect_text()?;
                    self.budget.spend(text.len() + separator.len())?;
                    if index > 0 {
                        joined.push_str(&separator);
                    }
                    joined.push_str(&text);
                }
                Item::String(joined.into())
            }
            (Function::StringToCodepoints, [text]) => {
                let text = self.text(text, focus)?;
                let mut codes = Vec::new();
                for c in text.chars() {
                    let code = Item::Integer(BigDecimal::from(u32::from(c)));
                    self.append(&mut codes, vec![code])?;
                }
                return Ok(codes);
            }
            (Function::User(call), arguments) => return self.user(call, arguments, focus),
            (Function::Abs, [number]) => {
                let number = self.number(number, focus)?;
                return Ok(number.map(Item::abs).into_iter().collect());
            }
            (Function::Round, [number]) => {
                let number = self.number(number, focus)?;
                return Ok(number.map(Item::round).into_iter().collect());
            }
            (Function::Concat, arguments) => {
                let mut joined = String::new();
                for argument in arguments {
                    if let Some(item) = self.optional(argument, focus)? {
                        let text = item.into_text();
                        self.budget.spend(text.len())?;
                        joined.push_str(&text);
                    }
                }
                Item::String(joined.into())
            }
            (Function::Contains, [text, part]) => {
                let text = self.text(text, focus)?;
                let part = self.text(part, focus)?;
                Item::Boolean(text.contains(&*part))
            }
            (Function::Count, [items]) => {
                let count = self.count(items, focus)?;
                Item::Integer(BigDecimal::from(count as u64))
            }
            (Function::Decimal, [number]) => {
                let Some(number) = self.optional(number, focus)? else {
                    return Ok(Vec::new());
                };
                Item::Decimal(number.to_decimal()?)
            }
            (Function::Document(name), _) => {
                let document = self.documents.get(name).ok_or_else(|| {
                    EvaluationError::dynamic("FODC0002", format!("{name} is not available"))
                })?;
                Item::Node(document.root())
            }
            (Function::Exists, [items]) => Item::Boolean(self.count(items, focus)? > 0),
            (Function::False, _) => Item::Boolean(false),
            (Function::Matches(pattern), [text]) => {
                let text = self.text(text, focus)?;
                self.budget.spend(pattern.running_steps(text.len()))?;
                Item::Boolean(pattern.is_match(&text))
            }
            (Function::NormalizeSpace, arguments) => {
                let text = match arguments {
                    [text] => self.text(text, focus)?,
                    _ => {
                        let text = self.atom(required(focus)?.clone())?.into_text();
                        self.budget.spend(text.len())?;
                        text
                    }
                };
                let words = text.split([' ', '\t', '\r', '\n']);
                let mut normal = String::new();
                for word in words.filter(|word| !word.is_empty()) {
                    if !normal.is_empty() {
                        normal.push(' ');
                    }
                    normal.push_str(word);
                }
                Item::String(normal.into())
            }
            (Function::Not, [condition]) => Item::Boolean(!self.condition(condition, focus)?),
            (Function::Number, [value]) => {
                let value = self.optional(value, focus)?;
                // What is not a number is NaN, and not an error.
                let number = value.and_then(|value| value.to_double().ok());
                Item::Double(number.unwrap_or(f64::NAN))
            }
            (Function::StringLength, [text]) => {
                let length = self.text(text, focus)?.chars().count();
                Item::Integer(BigDecimal::from(length as u64))
            }
            (Function::Substring, [text, start, length @ ..]) => {
                let text = self.text(text, focus)?;
                let start = self.number(start, focus)?.ok_or_else(no_item)?;
                let start = rounded(start)?;
                let end = match length {
                    [length] => {
                        let length = self.number(length, focus)?.ok_or_else(no_item)?;
                        start + rounded(length)?
                    }
                    _ => f64::INFINITY,
                };
                let characters = (1..).map(f64::from as fn(u32) -> f64).zip(text.chars());
                let kept = characters.filter(|(place, _)| *place >= start && *place < end);
                Item::String(kept.map(|(_, c)| c).collect::<String>().into())
            }
            (Function::SubstringAfter, [text, part]) => {
                let text = self.text(text, focus)?;
                let part = self.text(part, focus)?;
                let rest = text.split_once(&*part).map_or("", |(_, rest)| rest);
                Item::String(rest.to_owned().into())
            }
            (Function::Sum, [numbers]) => {
                let mut numbers = self.atoms(numbers, focus)?.into_iter().map(|item| {
                    item.expect_number().map_err(|error| match error {
                        EvaluationError::Dynamic {
                            code: "XPTY0004",
                            message,
                        } => EvaluationError::dynamic("FORG0006", message),
                        other => other,
                    })
                });
                let first = numbers.next();
                let mut sum = first.unwrap_or(Ok(Item::Integer(BigDecimal::from(0))))?;
                for number in numbers {
                    sum = value::arithmetic(crate::ast::Arithmetic::Add, &sum, &number?)?;
                }
                sum
            }
            (Function::Tokenize(pattern), [text]) => {
                let text = self.text(text, focus)?;
                if pattern.is_match("") {
                    let message = "the pattern of tokenize matches the empty string";
                    return Err(EvaluationError::dynamic("FORX0003", message));
                }
                if text.is_empty() {
                    return Ok(Vec::new());
                }
                self.budget.spend(pattern.running_steps(text.len()))?;
                let mut tokens = Vec::new();
                for token in pattern.split(&text) {
                    self.push(&mut tokens, token)?;
                }
                return Ok(tokens);
            }
            (Function::True, _) => Item::Boolean(true),
            (Function::UpperCase, [text]) => {
                Item::String(self.text(text, focus)?.to_uppercase().into())
            }
            // The parser has checked the number of arguments.
            _ => return Err(EvaluationError::dynamic("XPST0017", "wrong arguments")),
        };
        Ok(vec![item])
    }
}

impl<'v, 'a> Evaluator<'v, 'a> {
    /// `distinct-values`: the atomized items without those equal to an
    /// earlier one, in order. Untyped text counts as a string, NaN equals NaN,
    /// and values that cannot be compared are different.
    fn distinct(&mut self, items: &'a Expr, focus: Focus<'_, 'a>) -> Result<Vec<Item<'a>>> {
        let mut kept: Vec<Item<'a>> = Vec::new();
        for item in self.atoms(items, focus)? {
            self.budget.spend(kept.len())?;
            let same = |other: &Item<'a>| match (&item, other) {
                (Item::Double(a), Item::Double(b)) if a.is_nan() && b.is_nan() => true,
                _ => value::value_pair(Comparison::Equal, &item, other).unwrap_or(false),
            };
            if !kept.iter().any(same) {
                kept.push(item);
            }
        }
        Ok(kept)
    }

    /// A regular expression that is known only now. It is compiled once for
    /// each cache.
    fn pattern(&self, source: &str) -> Result<Rc<Pattern>> {
        if let Some(cache) = self.cache
            && let Some(kept) = cache.patterns.borrow().get(source)
        {
            self.budget.spend(1)?;
            return Ok(Rc::clone(kept));
        }
        self.budget.spend(source.len())?;
        // Charged before the automaton is built, which can take long.
        let steps = Pattern::building_steps(source).map_err(EvaluationError::from)?;
        self.budget.spend(steps)?;
        let pattern = Rc::new(Pattern::compile(source, 0).map_err(EvaluationError::from)?);
        if let Some(cache) = self.cache
            && cache.reserve(1)
        {
            let mut patterns = cache.patterns.borrow_mut();
            patterns.insert(source.to_owned(), Rc::clone(&pattern));
        }
        Ok(pattern)
    }

    /// Calls a function of the rules. Its body sees the globals and the
    /// arguments, but no context item.
    fn user(
        &mut self,
        call: &'a UserCall,
        arguments: &'a [Expr],
        focus: Focus<'_, 'a>,
    ) -> Result<Vec<Item<'a>>> {
        let unknown = || {
            let message = format!("the function {} has no compiled body", call.name);
            EvaluationError::dynamic("XPST0017", message)
        };
        let functions = self.functions.ok_or_else(unknown)?;
        let (params, result, body) = functions.get(call.index).ok_or_else(unknown)?;
        let globals = self.outer.get(..functions.globals()).ok_or_else(|| {
            EvaluationError::dynamic("XPDY0002", "a global variable has no value")
        })?;
        let mut frame: Vec<Cow<'v, Value<'a>>> = globals.iter().map(Cow::Borrowed).collect();
        for (argument, param) in arguments.iter().zip(params) {
            let items = self.expr(argument, focus)?;
            let items = self.declared(param, items)?;
            frame.push(Cow::Owned(Value { items }));
        }
        if self.calls >= MAX_CALLS {
            return Err(EvaluationError::LimitReached("nesting of function calls"));
        }
        let outside = std::mem::replace(&mut self.variables, frame);
        self.calls += 1;
        let items = self.instructions(body);
        self.calls -= 1;
        self.variables = outside;
        self.declared(&result, items?)
    }

    /// The items converted to a declared type. Atomizing is paid for.
    fn declared(
        &self,
        declared: &function::SequenceType,
        items: Vec<Item<'a>>,
    ) -> Result<Vec<Item<'a>>> {
        let items = if declared.atomizes() {
            let atoms: Result<Vec<_>> = items.into_iter().map(|item| self.atom(item)).collect();
            atoms?
        } else {
            items
        };
        declared.convert(items)
    }

    /// The items that the instructions give. Their variables are gone
    /// afterwards.
    fn instructions(&mut self, list: &'a [Instruction]) -> Result<Vec<Item<'a>>> {
        let start = self.variables.len();
        let result = self.run(list);
        self.variables.truncate(start);
        result
    }

    fn run(&mut self, list: &'a [Instruction]) -> Result<Vec<Item<'a>>> {
        let mut items = Vec::new();
        for instruction in list {
            self.budget.spend(1)?;
            match instruction {
                Instruction::Variable(value, declared) => {
                    let value = match value {
                        VariableValue::Select(select) => self.expr(&select.plan, None)?,
                        VariableValue::Content(content) => self.instructions(content)?,
                        VariableValue::Text(text) => vec![function::text_item(text)],
                    };
                    let value = match declared {
                        Some(declared) => self.declared(declared, value)?,
                        None => value,
                    };
                    self.variables.push(Cow::Owned(Value { items: value }));
                }
                Instruction::Sequence(select) => {
                    let more = self.expr(&select.plan, None)?;
                    self.append(&mut items, more)?;
                }
                Instruction::Choose(branches, otherwise) => {
                    let mut chosen = otherwise;
                    for (test, content) in branches {
                        if self.condition(&test.plan, None)? {
                            chosen = content;
                            break;
                        }
                    }
                    let more = self.instructions(chosen)?;
                    self.append(&mut items, more)?;
                }
            }
        }
        Ok(items)
    }
}

/// Whether the value of a predicate selects the item at this position: a
/// single number is compared with the position, anything else is a condition.
pub(crate) fn selects(items: Vec<Item<'_>>, position: usize) -> Result<bool> {
    match items.as_slice() {
        [Item::Integer(number) | Item::Decimal(number)] => {
            Ok(number.is_integer() && number.to_u64() == Some(position as u64))
        }
        [Item::Double(number)] => Ok(*number == position as f64),
        _ => Value { items }.effective_boolean(),
    }
}

/// Whether the value of a predicate is a position.
pub(crate) fn is_position(value: &Value<'_>) -> bool {
    matches!(
        value.items.as_slice(),
        [Item::Integer(_) | Item::Decimal(_) | Item::Double(_)]
    )
}

/// A shared part may depend on the document of the context item.
fn key<'a>(text: &'a str, focus: Focus<'_, '_>) -> Key<'a> {
    let document = match focus {
        Some(Item::Node(node)) => std::ptr::from_ref(node.document()) as usize,
        _ => 0,
    };
    (text, document)
}

fn required<'f, 'a>(focus: Focus<'f, 'a>) -> Result<&'f Item<'a>> {
    focus.ok_or_else(|| EvaluationError::dynamic("XPDY0002", "there is no context item"))
}

fn context_node<'a>(item: &Item<'a>) -> Result<Node<'a, 'a>> {
    match item {
        Item::Node(node) => Ok(*node),
        _ => Err(EvaluationError::dynamic(
            "XPTY0020",
            "a path step needs a node",
        )),
    }
}

fn no_item() -> EvaluationError {
    EvaluationError::dynamic("XPTY0004", "expected one item, found none")
}

/// An argument of `substring`.
fn rounded(number: Item<'_>) -> Result<f64> {
    Item::Double(number.to_double()?).round().to_double()
}

/// Nodes without duplicates and in document order, or atomic values as they
/// are. Documents follow each other in the order in which they appear.
fn document_order(items: Vec<Item<'_>>) -> Result<Vec<Item<'_>>> {
    let mut groups: Vec<Vec<Node<'_, '_>>> = Vec::new();
    let mut nodes = 0;
    for item in &items {
        if let Item::Node(node) = item {
            nodes += 1;
            let same = |group: &&mut Vec<Node<'_, '_>>| {
                let first = group.first();
                first.is_some_and(|first| std::ptr::eq(first.document(), node.document()))
            };
            match groups.iter_mut().find(same) {
                Some(group) => group.push(*node),
                None => groups.push(vec![*node]),
            }
        }
    }
    if nodes == 0 {
        return Ok(items);
    }
    if nodes < items.len() {
        let message = "a path gives nodes and other values";
        return Err(EvaluationError::dynamic("XPTY0018", message));
    }
    for group in &mut groups {
        group.sort_by(Node::document_order);
        group.dedup();
    }
    Ok(groups.into_iter().flatten().map(Item::Node).collect())
}

pub(crate) fn accepts(test: &NodeTest, node: &Node<'_, '_>, axis: Axis) -> bool {
    let kind = match axis {
        Axis::Attribute => NodeKind::Attribute,
        _ => NodeKind::Element,
    };
    match test {
        NodeTest::AnyNode => true,
        NodeTest::AnyName => node.kind() == kind,
        NodeTest::AnyLocal(namespace) => {
            let name = node.name();
            node.kind() == kind && name.is_some_and(|name| name.namespace == namespace.as_deref())
        }
        NodeTest::Text => node.kind() == NodeKind::Text,
        NodeTest::Name { namespace, local } => {
            let name = Name {
                namespace: namespace.as_deref(),
                local,
            };
            node.kind() == kind && node.name() == Some(name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Expression, StaticContext};

    /// Evaluates without a node. Returns the number of items, the steps used,
    /// and the limit that was reached.
    fn run(source: &str, max_items: usize, steps: u64) -> (Result<usize>, u64) {
        let context = StaticContext {
            namespaces: &BTreeMap::new(),
            variables: &[],
            functions: None,
        };
        let expression = Expression::compile(source, &context).unwrap();
        let documents = BTreeMap::new();
        let budget = Budget::new(steps);
        let context = DynamicContext {
            node: None,
            variables: &[],
            documents: &documents,
            budget: &budget,
            cache: None,
            functions: None,
        };
        let result = evaluate_within(&expression.tree, &context, max_items);
        let count = result.map(|value| value.items.len());
        (count, steps - budget.remaining())
    }

    const TOO_MANY: Result<usize> = Err(EvaluationError::LimitReached(ITEMS));
    const TOO_MUCH: Result<usize> = Err(EvaluationError::LimitReached("evaluation steps"));

    #[test]
    fn tokenize_stops_at_the_item_limit() {
        assert_eq!(run(r"tokenize('a b c', '\s')", 3, 1000).0, Ok(3));
        assert_eq!(run(r"tokenize('a b c d', '\s')", 3, 1000).0, TOO_MANY);
        // Empty tokens count as well.
        assert_eq!(run(r"tokenize('    ', '\s')", 3, 1000).0, TOO_MANY);

        // It stops while it reads, and not after the last token: the budget
        // would not be enough for the tokens behind the limit.
        let long = format!(r"tokenize('{}', '\s')", "a ".repeat(1000));
        let (result, steps) = run(&long, 3, 100_000);
        assert_eq!(result, TOO_MANY);
        let before = 2 + 2000;
        assert_eq!(steps, before + 3 * 2);
    }

    #[test]
    fn tokenize_pays_for_its_tokens() {
        // Two expressions and 5 bytes are read. Each token costs 1 and its text.
        let source = r"tokenize('ab cd', '\s')";
        assert_eq!(run(source, 10, 1000), (Ok(2), 2 + 5 + 3 + 3));
        assert_eq!(run(source, 10, 13).0, Ok(2));
        assert_eq!(run(source, 10, 12).0, TOO_MUCH);
    }

    #[test]
    fn other_sequences_stop_at_the_item_limit() {
        assert_eq!(run("(1, 2, 3)", 3, 1000).0, Ok(3));
        assert_eq!(run("(1, 2, 3, 4)", 3, 1000).0, TOO_MANY);
        assert_eq!(run("((1, 2), (3, 4))", 3, 1000).0, TOO_MANY);
        let product = "for $a in (1, 2), $b in (1, 2) return $a";
        assert_eq!(run(product, 4, 1000).0, Ok(4));
        assert_eq!(run(product, 3, 1000).0, TOO_MANY);
        assert_eq!(run("count((1, 2, 3, 4))", 3, 1000).0, TOO_MANY);
    }
}
