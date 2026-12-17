use std::fmt;

use crate::tree::is_space;

/// The built-in types in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Token,
    String,
    Decimal,
    Boolean,
    Base64Binary,
    AnyUri,
    Date,
    DateTime,
}

/// A built-in type, possibly restricted by `minLength` and `maxLength`. Named
/// types of the schemas only rename it or restrict its length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimpleType {
    builtin: Builtin,
    min_length: usize,
    /// `usize::MAX` if there is no limit.
    max_length: usize,
}

/// What the rules can say about a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    Valid,
    Invalid,
    /// Outside the subset that these rules decide. See `any_uri`.
    Undecided,
}

impl From<bool> for Decision {
    fn from(valid: bool) -> Self {
        if valid { Self::Valid } else { Self::Invalid }
    }
}

impl Builtin {
    pub(super) fn from_name(local: &str) -> Option<Self> {
        Some(match local {
            "token" => Self::Token,
            "string" => Self::String,
            "decimal" => Self::Decimal,
            "boolean" => Self::Boolean,
            "base64Binary" => Self::Base64Binary,
            "anyURI" => Self::AnyUri,
            "date" => Self::Date,
            "dateTime" => Self::DateTime,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Token => "xs:token",
            Self::String => "xs:string",
            Self::Decimal => "xs:decimal",
            Self::Boolean => "xs:boolean",
            Self::Base64Binary => "xs:base64Binary",
            Self::AnyUri => "xs:anyURI",
            Self::Date => "xs:date",
            Self::DateTime => "xs:dateTime",
        }
    }
}

impl SimpleType {
    pub(super) fn builtin(builtin: Builtin) -> Self {
        Self {
            builtin,
            min_length: 0,
            max_length: usize::MAX,
        }
    }

    /// Whether `minLength` and `maxLength` may restrict the type. Only the two
    /// string types are supported; their length is in characters.
    pub(super) fn has_length(self) -> bool {
        matches!(self.builtin, Builtin::Token | Builtin::String)
    }

    /// The same type with tighter length bounds. Bounds may only narrow.
    pub(super) fn with_length(self, min: Option<usize>, max: Option<usize>) -> Option<Self> {
        let min_length = min.unwrap_or(self.min_length);
        let max_length = max.unwrap_or(self.max_length);
        let narrows = min_length >= self.min_length && max_length <= self.max_length;
        (narrows && min_length <= max_length).then_some(Self {
            min_length,
            max_length,
            ..self
        })
    }

    /// The value after the white space rule of the type. Attribute values are
    /// already normalized by the XML parser.
    fn normalized(self, text: &str) -> String {
        match self.builtin {
            Builtin::String => text.to_owned(),
            _ => collapse(text),
        }
    }

    /// Whether `fixed` is supported for the type: only where the value is the
    /// normalized text, so that two values are equal if their texts are.
    pub(super) fn compares_as_text(self) -> bool {
        matches!(self.builtin, Builtin::Token | Builtin::String)
    }

    /// Whether two texts have the same value. Only for `compares_as_text`.
    pub(super) fn same_value(self, a: &str, b: &str) -> bool {
        self.normalized(a) == self.normalized(b)
    }

    /// Whether the text is correct for the type.
    pub(super) fn check(self, text: &str) -> Decision {
        let length = || {
            let count = self.normalized(text).chars().count();
            count >= self.min_length && count <= self.max_length
        };
        match self.builtin {
            Builtin::Token | Builtin::String => length().into(),
            Builtin::Decimal => is_decimal(text.trim_matches(is_space)).into(),
            Builtin::Boolean => {
                matches!(text.trim_matches(is_space), "true" | "false" | "1" | "0").into()
            }
            Builtin::Base64Binary => is_base64(text).into(),
            Builtin::AnyUri => any_uri(&collapse(text)),
            Builtin::Date => (date(text.trim_matches(is_space)) == Some("")).into(),
            Builtin::DateTime => date_time(text.trim_matches(is_space)).into(),
        }
    }
}

impl fmt::Display for SimpleType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.builtin.name())?;
        match (self.min_length, self.max_length) {
            (0, usize::MAX) => Ok(()),
            (min, usize::MAX) => write!(f, " of at least {min} characters"),
            (min, max) if min == max => write!(f, " of {min} characters"),
            (min, max) => write!(f, " of {min} to {max} characters"),
        }
    }
}

/// White space replaced by one space, and none at either end.
fn collapse(text: &str) -> String {
    let words: Vec<&str> = text.split(is_space).filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

/// A sign, digits, and a point before, between or behind them.
fn is_decimal(text: &str) -> bool {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let is_digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    is_digits(whole) && is_digits(fraction) && !(whole.is_empty() && fraction.is_empty())
}

/// Groups of four characters, with white space anywhere. The last group can
/// end in one or two `=`, and the bits that are then unused must be zero.
fn is_base64(text: &str) -> bool {
    let mut length = 0_usize;
    let mut padding = 0;
    let mut last = 0;
    for c in text.chars().filter(|c| !is_space(*c)) {
        length += 1;
        let value = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            '=' => {
                padding += 1;
                continue;
            }
            _ => return false,
        };
        if padding > 0 {
            return false;
        }
        last = value;
    }
    let unused = match padding {
        0 => 0,
        1 => last & 0b11,
        2 => last & 0b1111,
        _ => return false,
    };
    length.is_multiple_of(4) && unused == 0
}

/// A URI reference, decided only where Xerces and libxml2 agree. Both escape
/// characters that a URI cannot contain, such as spaces and non-ASCII letters,
/// before they check it, and they disagree on several unusual forms. Those are
/// left undecided: an authority with a user or a port that is not one to
/// five digits, an IP literal in brackets, nothing after the scheme, `//` alone, and brackets after a scheme
/// without `//`, in a query or in a fragment.
fn any_uri(text: &str) -> Decision {
    let bytes = text.as_bytes();
    let bad_escape = bytes.iter().enumerate().any(|(i, b)| {
        *b == b'%'
            && !(bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit))
    });
    if bad_escape || text.matches('#').count() > 1 {
        return Decision::Invalid;
    }
    let bracket = |s: &str| s.contains(['[', ']']);
    let (reference, fragment) = text.split_once('#').unwrap_or((text, ""));
    let (reference, query) = reference.split_once('?').unwrap_or((reference, ""));
    if bracket(fragment) || bracket(query) {
        return Decision::Undecided;
    }
    if reference.is_empty() {
        return Decision::Valid;
    }
    let first = reference.split('/').next().unwrap_or_default();
    if first.contains(':') {
        let (scheme, rest) = reference.split_once(':').unwrap_or_default();
        if !is_scheme(scheme) {
            return Decision::Invalid;
        }
        if rest.is_empty() {
            return Decision::Undecided;
        }
        if let Some(after) = rest.strip_prefix("//") {
            return authority(after);
        }
        return if bracket(rest) {
            Decision::Undecided
        } else {
            Decision::Valid
        };
    }
    if let Some(after) = reference.strip_prefix("//") {
        return authority(after);
    }
    (!bracket(reference)).into()
}

/// What follows `//`, without query and fragment: the authority and a path.
fn authority(after: &str) -> Decision {
    let (host, path) = match after.find('/') {
        Some(at) => after.split_at(at),
        None => (after, ""),
    };
    if path.contains(['[', ']']) {
        return Decision::Invalid;
    }
    // A port of one to five digits is decided; other ports are not.
    let host = match host.split_once(':') {
        Some((name, port))
            if (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit()) =>
        {
            name
        }
        Some(_) => return Decision::Undecided,
        None => host,
    };
    if host.contains(['[', ']', '@', ':']) || (host.is_empty() && path.is_empty()) {
        return Decision::Undecided;
    }
    Decision::Valid
}

fn is_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// `[-]yyyy-mm-dd` and an optional time zone. Returns what follows, so that
/// `Some("")` is a complete date.
fn date(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('-').unwrap_or(text);
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (year, rest) = rest.split_at(digits);
    // Four digits at least, no leading zero beyond four, and never year zero.
    let zero = year.bytes().all(|b| b == b'0');
    if year.len() < 4 || (year.len() > 4 && year.starts_with('0')) || zero {
        return None;
    }
    let rest = rest.strip_prefix('-')?;
    let (month, rest) = two_digits(rest)?;
    let rest = rest.strip_prefix('-')?;
    let (day, rest) = two_digits(rest)?;
    // Leap years are computed on the number as written, also for negative
    // years, as both Xerces and libxml2 do.
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => return None,
    };
    if day == 0 || day > days {
        return None;
    }
    time_zone(rest)
}

/// Whether a year, written in decimal digits, is a leap year.
fn is_leap(year: &str) -> bool {
    let remainder = |divisor: u32| {
        year.bytes()
            .fold(0, |acc, b| (acc * 10 + u32::from(b - b'0')) % divisor)
    };
    remainder(4) == 0 && (remainder(100) != 0 || remainder(400) == 0)
}

/// A date, `T`, `hh:mm:ss` with an optional fraction, and an optional time
/// zone. `24:00:00` is allowed, with a fraction of zeros only.
fn date_time(text: &str) -> bool {
    let Some((day, time)) = text.split_once('T') else {
        return false;
    };
    if date(day) != Some("") {
        return false;
    }
    let Some((hour, rest)) = two_digits(time) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix(':') else {
        return false;
    };
    let Some((minute, rest)) = two_digits(rest) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix(':') else {
        return false;
    };
    let Some((second, rest)) = two_digits(rest) else {
        return false;
    };
    let (fraction, rest) = match rest.strip_prefix('.') {
        Some(rest) => {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                return false;
            }
            rest.split_at(digits)
        }
        None => ("", rest),
    };
    let midnight = hour == 24 && minute == 0 && second == 0 && fraction.bytes().all(|b| b == b'0');
    let in_range = hour < 24 && minute < 60 && second < 60;
    (in_range || midnight) && time_zone(rest) == Some("")
}

/// Removes `Z` or `+hh:mm` or `-hh:mm`, at most 14 hours. `Some(rest)` if there
/// was one or the text is empty; `None` if what follows is no time zone.
fn time_zone(text: &str) -> Option<&str> {
    if text.is_empty() {
        return Some(text);
    }
    if let Some(rest) = text.strip_prefix('Z') {
        return Some(rest);
    }
    let rest = text.strip_prefix(['+', '-'])?;
    let (hours, rest) = two_digits(rest)?;
    let rest = rest.strip_prefix(':')?;
    let (minutes, rest) = two_digits(rest)?;
    let fits = minutes < 60 && (hours < 14 || (hours == 14 && minutes == 0));
    fits.then_some(rest)
}

fn two_digits(text: &str) -> Option<(u32, &str)> {
    let digits = text.get(..2)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, &text[2..]))
}
