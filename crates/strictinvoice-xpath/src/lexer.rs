use crate::{CompileError, MAX_TOKENS};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Token {
    Integer(String),
    Decimal(String),
    String(String),
    Name {
        prefix: Option<String>,
        local: String,
    },
    /// `prefix:*`
    Wildcard(String),
    Symbol(&'static str),
    End,
}

/// Longer symbols come before their own beginnings.
const SYMBOLS: [&str; 26] = [
    "::", "//", "..", "!=", "<=", ">=", "<<", ">>", "(", ")", "[", "]", "/", "|", ",", "@", "$",
    ".", "*", "+", "-", "=", "<", ">", "?", ":",
];

/// Returns the tokens with their offsets. The last one is `End`.
pub(crate) fn tokens(source: &str) -> Result<Vec<(Token, usize)>, CompileError> {
    let mut tokens = Vec::new();
    let mut at = 0;
    loop {
        at += length(&source[at..], is_space);
        if tokens.len() >= MAX_TOKENS {
            return Err(CompileError::limit("tokens in an expression", at));
        }
        let (token, length) = next(source, at)?;
        let end = token == Token::End;
        tokens.push((token, at));
        if end {
            return Ok(tokens);
        }
        at += length;
    }
}

fn next(source: &str, at: usize) -> Result<(Token, usize), CompileError> {
    let rest = &source[at..];
    let Some(first) = rest.chars().next() else {
        return Ok((Token::End, 0));
    };
    if first == '"' || first == '\'' {
        return string(rest, first, at);
    }
    let digits = length(rest, |c| c.is_ascii_digit());
    if digits > 0 || (first == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit())) {
        return number(rest, digits, at);
    }
    if is_name_start(first) {
        let prefix = length(rest, is_name_char);
        let behind = &rest[prefix..];
        if let Some(local) = behind.strip_prefix(':') {
            if local.starts_with(is_name_start) {
                let local = &local[..length(local, is_name_char)];
                let token = Token::Name {
                    prefix: Some(rest[..prefix].into()),
                    local: local.into(),
                };
                return Ok((token, prefix + 1 + local.len()));
            }
            if local.starts_with('*') {
                let token = Token::Wildcard(rest[..prefix].into());
                return Ok((token, prefix + 2));
            }
        }
        let token = Token::Name {
            prefix: None,
            local: rest[..prefix].into(),
        };
        return Ok((token, prefix));
    }
    if rest.starts_with("(:") {
        return Err(CompileError::unsupported("XPath comment", at));
    }
    if rest.starts_with("*:") && !rest.starts_with("*::") {
        return Err(CompileError::unsupported("wildcard *:name", at));
    }
    match SYMBOLS.iter().find(|symbol| rest.starts_with(**symbol)) {
        Some(symbol) => Ok((Token::Symbol(symbol), symbol.len())),
        None => Err(CompileError::invalid(
            format!("unexpected character {first:?}"),
            at,
        )),
    }
}

/// A quote inside the string is written twice.
fn string(rest: &str, quote: char, at: usize) -> Result<(Token, usize), CompileError> {
    let mut text = String::new();
    let mut end = 1;
    loop {
        let Some(length) = rest[end..].find(quote) else {
            return Err(CompileError::invalid("string without an end", at));
        };
        text.push_str(&rest[end..end + length]);
        end += length + 1;
        if !rest[end..].starts_with(quote) {
            return Ok((Token::String(text), end));
        }
        text.push(quote);
        end += 1;
    }
}

fn number(rest: &str, digits: usize, at: usize) -> Result<(Token, usize), CompileError> {
    let mut end = digits;
    let decimal = rest[end..].starts_with('.');
    if decimal {
        end += 1;
        end += length(&rest[end..], |c| c.is_ascii_digit());
    }
    if let Some(exponent) = rest[end..].strip_prefix(['e', 'E'])
        && exponent
            .trim_start_matches(['+', '-'])
            .starts_with(|c: char| c.is_ascii_digit())
    {
        return Err(CompileError::unsupported("double literal", at));
    }
    if rest[end..].starts_with(is_name_start) {
        let message = "a name directly behind a number";
        return Err(CompileError::invalid(message, at + end));
    }
    let text = rest[..end].into();
    let token = if decimal {
        Token::Decimal(text)
    } else {
        Token::Integer(text)
    };
    Ok((token, end))
}

fn length(text: &str, accepted: impl Fn(char) -> bool) -> usize {
    text.find(|c| !accepted(c)).unwrap_or(text.len())
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// Start of an `NCName` in XML 1.0, fifth edition.
fn is_name_start(c: char) -> bool {
    matches!(c,
        'A'..='Z' | '_' | 'a'..='z' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}'
        | '\u{F8}'..='\u{2FF}' | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}'
        | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}'
        | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}'
        | '\u{10000}'..='\u{EFFFF}')
}

fn is_name_char(c: char) -> bool {
    is_name_start(c)
        || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}
