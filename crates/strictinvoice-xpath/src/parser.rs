use crate::ast::{
    Arithmetic, Axis, Binder, Comparison, Expr, Function, Kind, NodeTest, Predicate, Start, Step,
    UserCall,
};
use crate::lexer::{self, Token};
use crate::pattern::Pattern;
use crate::{CompileError, MAX_NESTING, StaticContext};

const XML_SCHEMA: &str = "http://www.w3.org/2001/XMLSchema";

type Result<T> = std::result::Result<T, CompileError>;

pub(crate) fn parse(source: &str, context: &StaticContext<'_>) -> Result<Expr> {
    let variables = context.variables.iter();
    let mut parser = Parser {
        tokens: lexer::tokens(source)?,
        at: 0,
        context,
        scope: variables
            .map(|name| ((*name).to_owned(), Kind::Unknown))
            .collect(),
        nesting: 0,
    };
    let expr = parser.sequence()?;
    if *parser.token() != Token::End {
        return Err(parser.unexpected("an operator or the end"));
    }
    Ok(expr)
}

struct Parser<'a> {
    tokens: Vec<(Token, usize)>,
    at: usize,
    context: &'a StaticContext<'a>,
    scope: Vec<(String, Kind)>,
    nesting: usize,
}

impl Parser<'_> {
    fn token(&self) -> &Token {
        self.ahead(0)
    }

    fn ahead(&self, count: usize) -> &Token {
        self.tokens
            .get(self.at + count)
            .map_or(&Token::End, |(token, _)| token)
    }

    /// Offset of the current token.
    fn offset(&self) -> usize {
        // The last token is `End` and is never passed.
        self.tokens.get(self.at).map_or(0, |(_, offset)| *offset)
    }

    fn advance(&mut self) {
        self.at = (self.at + 1).min(self.tokens.len() - 1);
    }

    fn is(&self, symbol: &str) -> bool {
        is_symbol(self.token(), symbol)
    }

    fn skip(&mut self, symbol: &str) -> bool {
        let found = self.is(symbol);
        if found {
            self.advance();
        }
        found
    }

    fn expect(&mut self, symbol: &str) -> Result<()> {
        if self.skip(symbol) {
            Ok(())
        } else {
            Err(self.unexpected(symbol))
        }
    }

    /// The current token as a name without a prefix.
    fn word(&self) -> Option<&str> {
        as_word(self.token())
    }

    fn skip_word(&mut self, word: &str) -> bool {
        let found = self.word() == Some(word);
        if found {
            self.advance();
        }
        found
    }

    fn expect_word(&mut self, word: &str) -> Result<()> {
        if self.skip_word(word) {
            Ok(())
        } else {
            Err(self.unexpected(word))
        }
    }

    fn unexpected(&self, expected: &str) -> CompileError {
        let found = match self.token() {
            Token::Integer(text) | Token::Decimal(text) => text.clone(),
            Token::String(_) => "a string".into(),
            Token::Name { prefix, local } => qualified(prefix.as_deref(), local),
            Token::Wildcard(prefix) => format!("{prefix}:*"),
            Token::Symbol(symbol) => (*symbol).into(),
            Token::End => "the end".into(),
        };
        let message = format!("expected {expected}, found {found}");
        CompileError::invalid(message, self.offset())
    }

    /// `a, b, c`
    fn sequence(&mut self) -> Result<Expr> {
        let mut items = vec![self.single()?];
        while self.skip(",") {
            items.push(self.single()?);
        }
        Ok(one_or(items, Expr::Sequence))
    }

    /// One item of a sequence. All nesting goes through this function.
    fn single(&mut self) -> Result<Expr> {
        self.nesting += 1;
        if self.nesting > MAX_NESTING {
            let name = "nesting of an expression";
            return Err(CompileError::limit(name, self.offset()));
        }
        let binds = is_symbol(self.ahead(1), "$");
        let expr = match self.word() {
            Some("for") if binds => self.binding(Binder::For),
            Some("some") if binds => self.binding(Binder::Some),
            Some("every") if binds => self.binding(Binder::Every),
            Some("if") if is_symbol(self.ahead(1), "(") => self.conditional(),
            _ => self.or(),
        };
        self.nesting -= 1;
        expr
    }

    fn binding(&mut self, binder: Binder) -> Result<Expr> {
        self.advance();
        let first = self.scope.len();
        let mut values = Vec::new();
        loop {
            self.expect("$")?;
            let name = self.variable_name()?;
            self.expect_word("in")?;
            let value = self.single()?;
            // The variable is known to the next value, but not to its own.
            self.scope.push((name, value.kind(&self.scope)));
            values.push(value);
            if !self.skip(",") {
                break;
            }
        }
        self.expect_word(match binder {
            Binder::For => "return",
            Binder::Some | Binder::Every => "satisfies",
        })?;
        let body = self.single()?;
        self.scope.truncate(first);
        Ok(Expr::Bind(binder, values, first, Box::new(body)))
    }

    /// `if (condition) then a else b`
    fn conditional(&mut self) -> Result<Expr> {
        self.advance();
        self.expect("(")?;
        let condition = self.sequence()?;
        self.expect(")")?;
        self.expect_word("then")?;
        let then = self.single()?;
        self.expect_word("else")?;
        let otherwise = self.single()?;
        Ok(Expr::If(
            Box::new(condition),
            Box::new(then),
            Box::new(otherwise),
        ))
    }

    fn variable_name(&mut self) -> Result<String> {
        match self.token().clone() {
            Token::Name {
                prefix: None,
                local,
            } => {
                self.advance();
                Ok(local)
            }
            Token::Name { prefix, local } => {
                let name = qualified(prefix.as_deref(), &local);
                let construct = format!("variable name with a prefix, ${name},");
                Err(CompileError::unsupported(construct, self.offset()))
            }
            _ => Err(self.unexpected("a variable name")),
        }
    }

    fn or(&mut self) -> Result<Expr> {
        let mut items = vec![self.and()?];
        while self.skip_word("or") {
            items.push(self.and()?);
        }
        Ok(one_or(items, Expr::Or))
    }

    fn and(&mut self) -> Result<Expr> {
        let mut items = vec![self.comparison()?];
        while self.skip_word("and") {
            items.push(self.comparison()?);
        }
        Ok(one_or(items, Expr::And))
    }

    fn comparison(&mut self) -> Result<Expr> {
        let left = self.additive()?;
        let (general, comparison) = match self.token() {
            Token::Symbol("=") => (true, Comparison::Equal),
            Token::Symbol("!=") => (true, Comparison::NotEqual),
            Token::Symbol("<") => (true, Comparison::Less),
            Token::Symbol("<=") => (true, Comparison::LessOrEqual),
            Token::Symbol(">") => (true, Comparison::Greater),
            Token::Symbol(">=") => (true, Comparison::GreaterOrEqual),
            token => match as_word(token) {
                Some("eq") => (false, Comparison::Equal),
                Some("ne") => (false, Comparison::NotEqual),
                Some("lt") => (false, Comparison::Less),
                Some("le") => (false, Comparison::LessOrEqual),
                Some("gt") => (false, Comparison::Greater),
                Some("ge") => (false, Comparison::GreaterOrEqual),
                _ => return Ok(left),
            },
        };
        self.advance();
        let (left, right) = (Box::new(left), Box::new(self.additive()?));
        Ok(if general {
            Expr::General(comparison, left, right)
        } else {
            Expr::Value(comparison, left, right)
        })
    }

    fn additive(&mut self) -> Result<Expr> {
        let first = self.multiplicative()?;
        let mut rest = Vec::new();
        loop {
            let operator = match self.token() {
                Token::Symbol("+") => Arithmetic::Add,
                Token::Symbol("-") => Arithmetic::Subtract,
                _ => return Ok(chain(first, rest)),
            };
            self.advance();
            rest.push((operator, self.multiplicative()?));
        }
    }

    fn multiplicative(&mut self) -> Result<Expr> {
        let first = self.cast()?;
        let mut rest = Vec::new();
        loop {
            let operator = match self.token() {
                Token::Symbol("*") => Arithmetic::Multiply,
                token if as_word(token) == Some("div") => Arithmetic::Divide,
                token if as_word(token) == Some("mod") => Arithmetic::Modulo,
                _ => return Ok(chain(first, rest)),
            };
            self.advance();
            rest.push((operator, self.cast()?));
        }
    }

    /// An operand, with `cast as` behind it.
    fn cast(&mut self) -> Result<Expr> {
        if let Token::Symbol(sign @ ("-" | "+")) = self.token() {
            let construct = format!("unary {sign}");
            return Err(CompileError::unsupported(construct, self.offset()));
        }
        let mut operand = self.path()?;
        if self.word() == Some("cast") && as_word(self.ahead(1)) == Some("as") {
            let offset = self.offset();
            self.advance();
            self.advance();
            let Token::Name { prefix, local } = self.token().clone() else {
                return Err(self.unexpected("a type name"));
            };
            let namespace = self.namespace(prefix.as_deref())?;
            self.advance();
            let optional = if self.skip("?") { "?" } else { "" };
            if namespace.as_deref() != Some(XML_SCHEMA)
                || local != "boolean"
                || !optional.is_empty()
            {
                let name = qualified(prefix.as_deref(), &local);
                let construct = format!("cast as {name}{optional}");
                return Err(CompileError::unsupported(construct, offset));
            }
            operand = Expr::CastAsBoolean(Box::new(operand));
        }
        // Behind an operand, a name can only be an operator.
        let operator = match self.token() {
            Token::Symbol(symbol @ ("|" | "<<" | ">>")) => symbol,
            token => match as_word(token) {
                Some(
                    word @ ("to" | "idiv" | "union" | "intersect" | "except" | "instance" | "treat"
                    | "castable" | "is"),
                ) => word,
                _ => return Ok(operand),
            },
        };
        let construct = format!("operator {operator}");
        Err(CompileError::unsupported(construct, self.offset()))
    }

    fn path(&mut self) -> Result<Expr> {
        let mut steps = Vec::new();
        let start = if self.skip("//") {
            steps.push(any_descendant());
            Start::Root
        } else if self.skip("/") {
            let alone = match self.token() {
                Token::End => true,
                Token::Symbol(symbol) => !matches!(*symbol, "@" | "*" | "." | ".." | "(" | "$"),
                _ => false,
            };
            if alone {
                return Ok(Expr::Path(Start::Root, steps));
            }
            Start::Root
        } else {
            Start::Context
        };
        loop {
            let offset = self.offset();
            let step = self.step()?;
            // It would also start from comments, which are not in the node model.
            if matches!(step, Step::Expr(_)) && steps.last() == Some(&any_descendant()) {
                let construct = "a step behind // that is not a name";
                return Err(CompileError::unsupported(construct, offset));
            }
            let descend = self.is("//");
            if !descend && !self.is("/") {
                return Ok(match step {
                    // Not a path, but a single value.
                    Step::Expr(expr) if steps.is_empty() && start == Start::Context => expr,
                    step => {
                        steps.push(step);
                        Expr::Path(start, steps)
                    }
                });
            }
            if let Step::Expr(expr) = &step
                && matches!(expr.kind(&self.scope), Kind::Number | Kind::OtherAtomic)
            {
                let construct = "a step before / that does not select nodes";
                return Err(CompileError::unsupported(construct, offset));
            }
            steps.push(step);
            self.advance();
            if descend {
                steps.push(any_descendant());
            }
        }
    }

    fn step(&mut self) -> Result<Step> {
        let (axis, test) = match self.token().clone() {
            Token::Symbol("@") => {
                self.advance();
                if self.is("*") {
                    return Err(CompileError::unsupported("wildcard @*", self.offset()));
                }
                (Axis::Attribute, self.node_test()?)
            }
            Token::Symbol("..") => {
                self.advance();
                (Axis::Parent, NodeTest::AnyNode)
            }
            Token::Symbol("*") | Token::Wildcard(_) => (Axis::Child, self.node_test()?),
            Token::Name { prefix, local } if is_symbol(self.ahead(1), "::") => {
                let name = qualified(prefix.as_deref(), &local);
                let axis = match name.as_str() {
                    "ancestor" => Axis::Ancestor,
                    "self" => Axis::Itself,
                    "preceding-sibling" => Axis::PrecedingSibling,
                    _ => {
                        let construct = format!("axis {name}::");
                        return Err(CompileError::unsupported(construct, self.offset()));
                    }
                };
                self.advance();
                self.advance();
                (axis, self.node_test()?)
            }
            Token::Name {
                prefix: None,
                local,
            } if local == "text" && is_symbol(self.ahead(1), "(") => {
                (Axis::Child, self.node_test()?)
            }
            Token::Name { prefix, local } if is_symbol(self.ahead(1), "(") => {
                let function = self.call(prefix.as_deref(), &local)?;
                return self.filter(function);
            }
            Token::Name { .. } => (Axis::Child, self.node_test()?),
            _ => {
                let value = self.primary()?;
                return self.filter(value);
            }
        };
        Ok(Step::Axis(axis, test, self.predicates()?))
    }

    fn filter(&mut self, value: Expr) -> Result<Step> {
        let predicates = self.predicates()?;
        Ok(Step::Expr(if predicates.is_empty() {
            value
        } else {
            Expr::Filter(Box::new(value), predicates)
        }))
    }

    /// A name, `*`, `prefix:*` or `text()`.
    fn node_test(&mut self) -> Result<NodeTest> {
        if self.skip("*") {
            return Ok(NodeTest::AnyName);
        }
        if let Token::Wildcard(prefix) = self.token().clone() {
            let namespace = self.namespace(Some(&prefix))?;
            self.advance();
            return Ok(NodeTest::AnyLocal(namespace));
        }
        let Token::Name { prefix, local } = self.token().clone() else {
            return Err(self.unexpected("a name"));
        };
        if prefix.is_none() && local == "text" && is_symbol(self.ahead(1), "(") {
            self.advance();
            self.advance();
            self.expect(")")?;
            return Ok(NodeTest::Text);
        }
        if is_symbol(self.ahead(1), "(") {
            let construct = format!("kind test {}()", qualified(prefix.as_deref(), &local));
            return Err(CompileError::unsupported(construct, self.offset()));
        }
        // Without a prefix, the name is in no namespace.
        let namespace = self.namespace(prefix.as_deref())?;
        self.advance();
        Ok(NodeTest::Name { namespace, local })
    }

    fn namespace(&self, prefix: Option<&str>) -> Result<Option<String>> {
        let Some(prefix) = prefix else {
            return Ok(None);
        };
        match self.context.namespaces.get(prefix) {
            Some(namespace) => Ok(Some(namespace.clone())),
            None if prefix == "xs" => Ok(Some(XML_SCHEMA.into())),
            None => {
                let message = format!("the prefix {prefix} is not declared");
                Err(CompileError::invalid(message, self.offset()))
            }
        }
    }

    fn predicates(&mut self) -> Result<Vec<Predicate>> {
        let mut predicates = Vec::new();
        while self.skip("[") {
            if let Token::Integer(digits) = self.token()
                && is_symbol(self.ahead(1), "]")
            {
                // A larger number than `usize` can hold selects nothing either.
                let position = digits.parse().unwrap_or(usize::MAX);
                predicates.push(Predicate::Position(position));
                self.advance();
            } else if as_word(self.token()) == Some("last")
                && is_symbol(self.ahead(1), "(")
                && is_symbol(self.ahead(2), ")")
                && is_symbol(self.ahead(3), "]")
            {
                predicates.push(Predicate::Last);
                self.advance();
                self.advance();
                self.advance();
            } else {
                let condition = self.sequence()?;
                let numeric = matches!(condition.kind(&self.scope), Kind::Number | Kind::Unknown);
                predicates.push(if numeric {
                    Predicate::Value(condition)
                } else {
                    Predicate::Condition(condition)
                });
            }
            self.expect("]")?;
        }
        Ok(predicates)
    }

    /// A value that does not start with a name.
    fn primary(&mut self) -> Result<Expr> {
        let expr = match self.token().clone() {
            Token::Integer(digits) => Expr::Integer(digits),
            Token::Decimal(digits) => Expr::Decimal(digits),
            Token::String(text) => Expr::String(text),
            Token::Symbol(".") => Expr::ContextItem,
            Token::Symbol("$") => {
                self.advance();
                let offset = self.offset();
                let name = self.variable_name()?;
                let number = self.scope.iter().rposition(|(known, _)| *known == name);
                return number.map(Expr::Variable).ok_or_else(|| {
                    CompileError::invalid(format!("the variable ${name} is not known"), offset)
                });
            }
            Token::Symbol("(") => {
                self.advance();
                if self.skip(")") {
                    return Ok(Expr::Sequence(Vec::new()));
                }
                let expr = self.sequence()?;
                self.expect(")")?;
                return Ok(expr);
            }
            _ => return Err(self.unexpected("an expression")),
        };
        self.advance();
        Ok(expr)
    }

    fn call(&mut self, prefix: Option<&str>, local: &str) -> Result<Expr> {
        let offset = self.offset();
        let name = qualified(prefix, local);
        match name.as_str() {
            "if" | "typeswitch" => {
                return Err(CompileError::unsupported(
                    format!("{name} expression"),
                    offset,
                ));
            }
            "attribute"
            | "comment"
            | "document-node"
            | "element"
            | "empty-sequence"
            | "item"
            | "node"
            | "processing-instruction"
            | "schema-attribute"
            | "schema-element"
            | "text" => {
                let construct = format!("kind test {name}()");
                return Err(CompileError::unsupported(construct, offset));
            }
            _ => {}
        }
        let namespace = self.namespace(prefix)?;
        let schema_type = namespace.as_deref() == Some(XML_SCHEMA);
        self.advance();
        self.advance();
        let mut arguments = Vec::new();
        let mut offsets = Vec::new();
        if !self.is(")") {
            loop {
                offsets.push(self.offset());
                arguments.push(self.single()?);
                if !self.skip(",") {
                    break;
                }
            }
        }
        self.expect(")")?;

        let count = arguments.len();
        // The argument that must be known when compiling.
        // Takes the last argument, which must be known when compiling.
        let literal = |arguments: &mut Vec<Expr>| {
            let number = arguments.len();
            match arguments.pop() {
                Some(Expr::String(text)) => {
                    Ok((text, offsets.get(number - 1).copied().unwrap_or(offset)))
                }
                _ => {
                    let construct =
                        format!("function {name}#{count} with a computed argument {number}");
                    Err(CompileError::unsupported(construct, offset))
                }
            }
        };
        let user = self.context.functions.and_then(|functions| {
            let index = functions.find(namespace.as_deref(), local, count)?;
            Some((index, functions.kind(index)))
        });
        let function = match (local, count) {
            ("decimal", 1) if schema_type => Function::Decimal,
            ("integer", 1) if schema_type => Function::Integer,
            _ if prefix.is_some() => match user {
                Some((index, kind)) => {
                    let name = name.clone();
                    Function::User(Box::new(UserCall { index, name, kind }))
                }
                None => {
                    let construct = format!("function {name}#{count}");
                    return Err(CompileError::unsupported(construct, offset));
                }
            },
            ("abs", 1) => Function::Abs,
            ("boolean", 1) => Function::Boolean,
            ("concat", 2..) => Function::Concat,
            ("contains", 2) => Function::Contains,
            ("count", 1) => Function::Count,
            ("distinct-values", 1) => Function::DistinctValues,
            ("document", 1) => Function::Document(literal(&mut arguments)?.0),
            ("ends-with", 2) => Function::EndsWith,
            ("exists", 1) => Function::Exists,
            ("false", 0) => Function::False,
            ("matches", 2) => match arguments.last() {
                Some(Expr::String(_)) => {
                    let (pattern, offset) = literal(&mut arguments)?;
                    Function::Matches(Pattern::compile(&pattern, offset)?)
                }
                _ => Function::MatchesComputed,
            },
            ("name", 0 | 1) => Function::Name,
            ("normalize-space", 0 | 1) => Function::NormalizeSpace,
            ("not", 1) => Function::Not,
            ("number", 1) => Function::Number,
            ("replace", 3) => {
                let (replacement, at) = literal(&mut arguments)?;
                if replacement.contains(['$', '\\']) {
                    let construct = "a replacement with $ or \\";
                    return Err(CompileError::unsupported(construct, at));
                }
                let (pattern, offset) = literal(&mut arguments)?;
                Function::Replace(Pattern::compile(&pattern, offset)?, replacement)
            }
            ("round", 1) => Function::Round,
            ("starts-with", 2) => Function::StartsWith,
            ("string", 0 | 1) => Function::String,
            ("string-join", 2) => Function::StringJoin,
            ("string-length", 1) => Function::StringLength,
            ("string-to-codepoints", 1) => Function::StringToCodepoints,
            ("substring", 2 | 3) => Function::Substring,
            ("substring-after", 2) => Function::SubstringAfter,
            ("sum", 1) => Function::Sum,
            ("tokenize", 2) => {
                let (pattern, offset) = literal(&mut arguments)?;
                Function::Tokenize(Pattern::compile(&pattern, offset)?)
            }
            ("true", 0) => Function::True,
            ("upper-case", 1) => Function::UpperCase,
            _ => {
                let construct = format!("function {name}#{count}");
                return Err(CompileError::unsupported(construct, offset));
            }
        };
        Ok(Expr::Call(function, arguments))
    }
}

fn is_symbol(token: &Token, symbol: &str) -> bool {
    matches!(token, Token::Symbol(found) if *found == symbol)
}

fn as_word(token: &Token) -> Option<&str> {
    match token {
        Token::Name {
            prefix: None,
            local,
        } => Some(local),
        _ => None,
    }
}

fn qualified(prefix: Option<&str>, local: &str) -> String {
    match prefix {
        Some(prefix) => format!("{prefix}:{local}"),
        None => local.into(),
    }
}

fn any_descendant() -> Step {
    Step::Axis(Axis::DescendantOrSelf, NodeTest::AnyNode, Vec::new())
}

fn one_or(mut items: Vec<Expr>, list: fn(Vec<Expr>) -> Expr) -> Expr {
    match items.pop() {
        Some(only) if items.is_empty() => only,
        Some(last) => {
            items.push(last);
            list(items)
        }
        None => list(items),
    }
}

fn chain(first: Expr, rest: Vec<(Arithmetic, Expr)>) -> Expr {
    if rest.is_empty() {
        first
    } else {
        Expr::Arithmetic(Box::new(first), rest)
    }
}
