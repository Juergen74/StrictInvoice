//! The regular expressions of `matches` and `tokenize`.
//!
//! The XPath dialect is read here and written again for the `regex` crate. The
//! source never reaches that crate, because both dialects accept some patterns
//! that mean something else in the other one.

use std::iter::Peekable;
use std::str::Chars;

use crate::{CompileError, MAX_NESTING};

#[derive(Debug, Clone)]
pub(crate) struct Pattern {
    source: String,
    regex: regex::Regex,
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

impl Pattern {
    /// `offset` is the place of the pattern in the expression.
    pub(crate) fn compile(source: &str, offset: usize) -> Result<Self, CompileError> {
        let mut translator = Translator {
            rest: source.chars().peekable(),
            offset,
            nesting: 0,
            output: String::new(),
        };
        translator.alternatives()?;
        if translator.rest.peek().is_some() {
            return Err(translator.invalid("a closing parenthesis without an opening one"));
        }
        let regex = regex::Regex::new(&translator.output)
            .map_err(|_| CompileError::limit("size of a regular expression", offset))?;
        Ok(Self {
            source: source.into(),
            regex,
        })
    }

    pub(crate) fn is_match(&self, text: &str) -> bool {
        self.regex.is_match(text)
    }

    pub(crate) fn split<'t>(&self, text: &'t str) -> impl Iterator<Item = &'t str> {
        self.regex.split(text)
    }

    /// Every match replaced by a text without references to groups.
    pub(crate) fn replace_all<'t>(
        &self,
        text: &'t str,
        replacement: &str,
    ) -> std::borrow::Cow<'t, str> {
        self.regex.replace_all(text, regex::NoExpand(replacement))
    }

    pub(crate) fn source(&self) -> &str {
        &self.source
    }
}

/// `\s` is exactly the white space of XML.
const SPACE: &str = r"\t\n\r\x20";
/// `\d` is any decimal digit of Unicode.
const DIGIT: &str = r"\p{Nd}";
/// `.` is any character but a line end, without the flag `s`.
const ANY: &str = r"[^\n\r]";

/// What a backslash stands for.
enum Escape {
    /// The content of a Rust character class.
    Class(&'static str),
    Char(char),
}

struct Translator<'a> {
    rest: Peekable<Chars<'a>>,
    offset: usize,
    nesting: usize,
    output: String,
}

impl Translator<'_> {
    fn invalid(&self, message: &str) -> CompileError {
        CompileError::invalid(format!("regular expression: {message}"), self.offset)
    }

    fn unsupported(&self, construct: &str) -> CompileError {
        CompileError::unsupported(format!("regular expression: {construct}"), self.offset)
    }

    fn alternatives(&mut self) -> Result<(), CompileError> {
        while let Some(c) = self.rest.next_if(|c| *c != ')') {
            match c {
                '|' => self.output.push('|'),
                '^' | '$' => {
                    self.output.push_str(if c == '^' { r"\A" } else { r"\z" });
                    if matches!(self.rest.peek(), Some('*' | '+' | '?' | '{')) {
                        return Err(self.unsupported("a quantifier behind ^ or $"));
                    }
                }
                '*' | '+' | '?' | '{' => {
                    return Err(self.invalid("a quantifier with nothing before it"));
                }
                ']' | '}' => return Err(self.invalid("a closing bracket without an opening one")),
                '.' => {
                    self.output.push_str(ANY);
                    self.quantifier()?;
                }
                '(' => {
                    self.group()?;
                    self.quantifier()?;
                }
                '[' => {
                    self.class()?;
                    self.quantifier()?;
                }
                '\\' => {
                    match self.escape()? {
                        Escape::Class(class) => self.output.push_str(&format!("[{class}]")),
                        Escape::Char(c) => self.literal(c),
                    }
                    self.quantifier()?;
                }
                c => {
                    self.literal(c);
                    self.quantifier()?;
                }
            }
        }
        Ok(())
    }

    fn group(&mut self) -> Result<(), CompileError> {
        if self.rest.peek() == Some(&'?') {
            return Err(self.unsupported("a group with (?"));
        }
        self.nesting += 1;
        if self.nesting > MAX_NESTING {
            let name = "nesting of a regular expression";
            return Err(CompileError::limit(name, self.offset));
        }
        self.output.push_str("(?:");
        self.alternatives()?;
        self.nesting -= 1;
        if self.rest.next().is_none() {
            return Err(self.invalid("a group without an end"));
        }
        self.output.push(')');
        Ok(())
    }

    /// A hyphen is a character only first or last.
    fn class(&mut self) -> Result<(), CompileError> {
        self.output.push('[');
        if self.rest.next_if_eq(&'^').is_some() {
            self.output.push('^');
        }
        let mut empty = true;
        loop {
            let first = match self.rest.next() {
                None => return Err(self.invalid("a character class without an end")),
                Some(']') if empty => return Err(self.invalid("an empty character class")),
                Some(']') => {
                    self.output.push(']');
                    return Ok(());
                }
                Some('\\') => {
                    match self.escape()? {
                        Escape::Class(class) => self.output.push_str(class),
                        Escape::Char(c) => self.literal(c),
                    }
                    if self.rest.peek() == Some(&'-') && !self.hyphen_ends() {
                        return Err(self.unsupported("a hyphen that is not part of a range"));
                    }
                    empty = false;
                    continue;
                }
                Some('[') => return Err(self.invalid("an opening bracket in a character class")),
                Some('-') if empty || self.rest.peek() == Some(&']') => '-',
                Some('-') => {
                    return Err(self.unsupported("a hyphen that is not part of a range"));
                }
                Some(c) => c,
            };
            empty = false;
            self.literal(first);
            if !self.hyphen_ends() && self.rest.next_if_eq(&'-').is_some() {
                let last = match self.rest.next() {
                    Some('[') => return Err(self.unsupported("character class subtraction")),
                    Some(']' | '\\' | '-') | None => {
                        return Err(self.unsupported("a hyphen that is not part of a range"));
                    }
                    Some(c) => c,
                };
                if last < first {
                    return Err(self.invalid("a range with its end before its start"));
                }
                self.output.push('-');
                self.literal(last);
            }
        }
    }

    /// Whether the next characters are `-]`, a hyphen at the end of a class.
    fn hyphen_ends(&self) -> bool {
        let mut ahead = self.rest.clone();
        ahead.next() == Some('-') && ahead.next() == Some(']')
    }

    /// `\s`, `\d`, and the escapes of single characters.
    fn escape(&mut self) -> Result<Escape, CompileError> {
        match self.rest.next() {
            Some('s') => Ok(Escape::Class(SPACE)),
            Some('d') => Ok(Escape::Class(DIGIT)),
            Some('n') => Ok(Escape::Char('\n')),
            Some('r') => Ok(Escape::Char('\r')),
            Some('t') => Ok(Escape::Char('\t')),
            Some(
                c @ ('\\' | '|' | '.' | '?' | '*' | '+' | '(' | ')' | '{' | '}' | '-' | '[' | ']'
                | '^' | '$'),
            ) => Ok(Escape::Char(c)),
            Some(c) => Err(self.unsupported(&format!("the escape \\{c}"))),
            None => Err(self.invalid("a backslash at the end")),
        }
    }

    /// `*`, `+`, `?`, `{n}`, `{n,}` or `{n,m}`.
    fn quantifier(&mut self) -> Result<(), CompileError> {
        match self.rest.peek() {
            Some(c @ ('*' | '+' | '?')) => {
                self.output.push(*c);
                self.rest.next();
            }
            Some('{') => {
                self.rest.next();
                let least = self.digits();
                let most = match self.rest.next() {
                    Some('}') => Some(least.clone()),
                    Some(',') => {
                        let most = self.digits();
                        if self.rest.next() != Some('}') {
                            return Err(self.invalid("an incomplete quantifier"));
                        }
                        (!most.is_empty()).then_some(most)
                    }
                    _ => return Err(self.invalid("an incomplete quantifier")),
                };
                if least.is_empty() {
                    return Err(self.invalid("an incomplete quantifier"));
                }
                match most {
                    Some(most) if most == least => self.output.push_str(&format!("{{{least}}}")),
                    Some(most) => {
                        let number = |digits: &str| digits.parse::<u64>().unwrap_or(u64::MAX);
                        if number(&most) < number(&least) {
                            return Err(self.invalid("a quantifier with its end before its start"));
                        }
                        self.output.push_str(&format!("{{{least},{most}}}"));
                    }
                    None => self.output.push_str(&format!("{{{least},}}")),
                }
            }
            _ => return Ok(()),
        }
        match self.rest.peek() {
            Some('?') => Err(self.unsupported("a lazy quantifier")),
            Some('*' | '+' | '{') => Err(self.invalid("two quantifiers in a row")),
            _ => Ok(()),
        }
    }

    fn digits(&mut self) -> String {
        let mut digits = String::new();
        while let Some(digit) = self.rest.next_if(char::is_ascii_digit) {
            digits.push(digit);
        }
        digits
    }

    fn literal(&mut self, c: char) {
        self.output
            .push_str(&regex::escape(c.encode_utf8(&mut [0; 4])));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CompileErrorKind;

    fn matches(pattern: &str, text: &str) -> bool {
        Pattern::compile(pattern, 0).unwrap().regex.is_match(text)
    }

    #[test]
    fn white_space_and_digits_follow_the_xpath_dialect() {
        for space in [" ", "\t", "\r", "\n"] {
            assert!(matches(r"^\s$", space));
        }
        for other in ["\u{a0}", "\u{b}", "\u{c}", "\u{85}", "\u{2003}"] {
            assert!(!matches(r"\s", other), "{other:?}");
        }
        assert!(matches(r"^\d$", "\u{663}"));
        assert!(!matches(r"\d", "\u{b2}"));
        assert!(matches(r"^[a\d\s]{3}$", "a 1"));
    }

    #[test]
    fn anchors_mean_the_whole_text() {
        assert!(matches("^a$", "a"));
        assert!(!matches("^a$", "a\n"));
        assert!(!matches("^a$", "b\na"));
        assert!(matches("a", "bab"));
        assert!(matches("^$", ""));
        // The anchors belong to one alternative only.
        assert!(matches("^a|b$", "ax"));
    }

    #[test]
    fn groups_classes_and_counts_work() {
        let pattern = "^(x[0-2]|[yz]5){1}$";
        for text in ["x0", "x2", "y5", "z5"] {
            assert!(matches(pattern, text), "{text}");
        }
        for text in ["x3", "y4", "x", "x5", "x0y5", ""] {
            assert!(!matches(pattern, text), "{text}");
        }
        assert!(matches("^(ab){2}c*$", "ababccc"));
        assert!(!matches("^(ab){2}c*$", "abccc"));
        assert!(matches("^(|a)b$", "b"));
    }

    /// Characters that only the Rust dialect gives a meaning stay characters.
    #[test]
    fn rust_syntax_has_no_effect() {
        assert!(matches("^[a&&b]{4}$", "a&&b"));
        assert!(matches("^[~~a]$", "~"));
        assert!(matches("^a b#c$", "a b#c"));
        assert!(matches("^[.|(){}$*+?]{10}$", ".|(){}$*+?"));
    }

    #[test]
    fn wildcards_quantifiers_and_escapes_follow_the_xpath_dialect() {
        // `.` is anything but a line end.
        assert!(matches("^.$", "\u{2003}"));
        for end in ["\n", "\r"] {
            assert!(!matches("^.$", end));
        }
        assert!(matches("^a+b?c{2,}d{1,2}e{0,}$", "aacccdde"));
        assert!(!matches("^a+$", ""));
        assert!(!matches("^c{2,}$", "c"));
        assert!(!matches("^d{1,2}$", "ddd"));
        assert!(matches(r"^\r?\n\t\.\-\$\\$", "\n\t.-$\\"));
        assert!(!matches(r"^\.$", "x"));
    }

    #[test]
    fn classes_can_be_negated_and_hold_hyphens_at_their_ends() {
        assert!(matches(r"^[^@\s]+$", "a.b"));
        for text in ["a b", "a@b", "a\nb"] {
            assert!(!matches(r"^[^@\s]+$", text), "{text:?}");
        }
        assert!(matches("^[a-c+.-]+$", "a+.-c"));
        assert!(matches("^[-a]+$", "-a"));
        assert!(matches(r"^[\s-]+$", " -"));
        assert!(!matches("^[a-c+.-]+$", "d"));
    }

    #[test]
    fn other_constructs_are_refused_by_name() {
        for (pattern, name) in [
            ("a*?", "lazy"),
            ("a+?", "lazy"),
            ("^*", "behind ^"),
            ("a${1}", "behind ^ or $"),
            ("(?i)a", "(?"),
            ("(?:a)", "(?"),
            ("[a-z-[b]]", "hyphen"),
            ("[a-[b]]", "subtraction"),
            ("[a-b-c]", "hyphen"),
            (r"[\d-a]", "hyphen"),
            (r"\w", r"\w"),
            (r"\i", r"\i"),
            (r"\c", r"\c"),
            (r"\b", r"\b"),
            (r"\S", r"\S"),
            (r"\p{IsGreek}", r"\p"),
            (r"(a)\1", r"\1"),
        ] {
            match Pattern::compile(pattern, 7) {
                Err(CompileError {
                    kind: CompileErrorKind::Unsupported(text),
                    offset: 7,
                }) => assert!(text.contains(name), "{pattern}: {text}"),
                other => panic!("{pattern}: {other:?}"),
            }
        }
    }

    #[test]
    fn mistakes_and_sizes_are_refused() {
        for pattern in [
            "*",
            "a|*",
            "a**",
            "(",
            "(a",
            ")",
            "a)",
            "[",
            "[]",
            "[a",
            "[[:alpha:]]",
            "]",
            "}",
            "a{",
            "a{}",
            "a{1",
            "a{,2}",
            "a{2,1}",
            "a{1,",
            "[b-a]",
            "\\",
        ] {
            let result = Pattern::compile(pattern, 0);
            let invalid =
                matches!(&result, Err(error) if matches!(error.kind, CompileErrorKind::Invalid(_)));
            assert!(invalid, "{pattern}: {result:?}");
        }
        let nested = |n: usize| "(".repeat(n) + &")".repeat(n);
        assert!(Pattern::compile(&nested(64), 0).is_ok());
        for pattern in [
            nested(65).as_str(),
            r"((\d{1000}){1000}){1000}",
            "a{99999999999}",
        ] {
            let result = Pattern::compile(pattern, 0);
            let limit = matches!(&result, Err(error) if matches!(error.kind, CompileErrorKind::LimitReached(_)));
            assert!(limit, "{result:?}");
        }
    }
}
