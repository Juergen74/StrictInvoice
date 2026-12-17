//! Typed values, their conversions and the operators on single items.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;

use bigdecimal::num_bigint::{BigInt, Sign};
use bigdecimal::{BigDecimal, RoundingMode, Zero};
use strictinvoice_xml::{Node, NodeKind};

use crate::EvaluationError;
use crate::ast::{Arithmetic, Comparison};

type Result<T> = std::result::Result<T, EvaluationError>;

/// A flat sequence of nodes and typed atomic values.
#[derive(Clone, Default)]
pub struct Value<'a> {
    pub(crate) items: Vec<Item<'a>>,
}

#[derive(Clone)]
pub(crate) enum Item<'a> {
    Node(Node<'a, 'a>),
    /// Text taken from a node.
    Untyped(Cow<'a, str>),
    String(Cow<'a, str>),
    /// The scale is 0.
    Integer(BigDecimal),
    Decimal(BigDecimal),
    Double(f64),
    Boolean(bool),
}

/// More digits than any number of an invoice needs, and as many as the exact
/// value of any double.
const MAX_DIGITS: usize = 2_000;

impl<'a> Value<'a> {
    /// The nodes of the value, or `None` if it has another item.
    pub fn nodes(&self) -> Option<Vec<Node<'a, 'a>>> {
        let nodes = self.items.iter().map(|item| match item {
            Item::Node(node) => Some(*node),
            _ => None,
        });
        nodes.collect()
    }

    /// The text that `xsl:value-of` writes: the text of each item, joined
    /// with single spaces.
    pub fn joined_text(&self) -> String {
        let texts: Vec<Cow<'a, str>> = self.items.iter().cloned().map(Item::into_text).collect();
        texts.join(" ")
    }

    /// The value as the result of a test.
    pub fn effective_boolean(&self) -> Result<bool> {
        match self.items.as_slice() {
            [] => Ok(false),
            [Item::Node(_), ..] => Ok(true),
            [Item::Boolean(value)] => Ok(*value),
            [Item::Untyped(text) | Item::String(text)] => Ok(!text.is_empty()),
            [Item::Integer(number) | Item::Decimal(number)] => Ok(!number.is_zero()),
            [Item::Double(number)] => Ok(*number != 0.0 && !number.is_nan()),
            _ => Err(EvaluationError::dynamic(
                "FORG0006",
                "several items, of which the first is not a node, are not a condition",
            )),
        }
    }
}

impl<'a> From<Item<'a>> for Value<'a> {
    fn from(item: Item<'a>) -> Self {
        Self { items: vec![item] }
    }
}

impl<'a> Item<'a> {
    /// The text of a node as an untyped value. Types of the schema are never
    /// used, because the official process does not attach them.
    pub(crate) fn atomize(self) -> Self {
        match self {
            Self::Node(node) => Self::Untyped(node.string_value()),
            atomic => atomic,
        }
    }

    /// `xs:string()`
    pub(crate) fn into_text(self) -> Cow<'a, str> {
        match self {
            Self::Node(node) => node.string_value(),
            Self::Untyped(text) | Self::String(text) => text,
            Self::Integer(number) | Self::Decimal(number) => {
                number.normalized().to_plain_string().into()
            }
            Self::Double(number) => double_text(number).into(),
            Self::Boolean(value) => if value { "true" } else { "false" }.into(),
        }
    }

    /// The text of an argument that must be a string.
    pub(crate) fn expect_text(self) -> Result<Cow<'a, str>> {
        match self.atomize() {
            Self::Untyped(text) | Self::String(text) => Ok(text),
            other => Err(wrong_type("a string", &other)),
        }
    }

    /// An operand or argument that must be a number. Untyped text is a double.
    pub(crate) fn expect_number(self) -> Result<Self> {
        match self.atomize() {
            Self::Untyped(text) => Ok(Self::Double(parse_double(&text)?)),
            number @ (Self::Integer(_) | Self::Decimal(_) | Self::Double(_)) => Ok(number),
            other => Err(wrong_type("a number", &other)),
        }
    }

    /// `xs:double()`
    pub(crate) fn to_double(&self) -> Result<f64> {
        match self {
            Self::Node(node) => parse_double(&node.string_value()),
            Self::Untyped(text) | Self::String(text) => parse_double(text),
            Self::Integer(number) | Self::Decimal(number) => Ok(nearest_double(number)),
            Self::Double(number) => Ok(*number),
            Self::Boolean(value) => Ok(f64::from(u8::from(*value))),
        }
    }

    /// `xs:decimal()`
    pub(crate) fn to_decimal(&self) -> Result<BigDecimal> {
        match self {
            Self::Node(node) => parse_decimal(&node.string_value()),
            Self::Untyped(text) | Self::String(text) => parse_decimal(text),
            Self::Integer(number) | Self::Decimal(number) => Ok(number.clone()),
            // Exact, so 119.1 becomes 119.0999…
            Self::Double(number) => BigDecimal::try_from(*number).map_err(|_| {
                EvaluationError::dynamic("FOCA0002", format!("{number} is not a decimal"))
            }),
            Self::Boolean(value) => Ok(BigDecimal::from(u8::from(*value))),
        }
    }

    /// `xs:integer()`: a decimal or double loses its fraction.
    pub(crate) fn to_integer(&self) -> Result<BigDecimal> {
        let number = match self {
            Self::Node(node) => return parse_integer(&node.string_value()),
            Self::Untyped(text) | Self::String(text) => return parse_integer(text),
            Self::Integer(number) | Self::Decimal(number) => number.clone(),
            Self::Double(number) => BigDecimal::try_from(number.trunc()).map_err(|_| {
                EvaluationError::dynamic("FOCA0002", format!("{number} is not an integer"))
            })?,
            Self::Boolean(value) => BigDecimal::from(u8::from(*value)),
        };
        limited(number.with_scale_round(0, RoundingMode::Down))
    }

    /// `cast as xs:boolean`
    pub(crate) fn to_boolean(&self) -> Result<bool> {
        match self {
            Self::Node(node) => parse_boolean(&node.string_value()),
            Self::Untyped(text) | Self::String(text) => parse_boolean(text),
            Self::Integer(number) | Self::Decimal(number) => Ok(!number.is_zero()),
            Self::Double(number) => Ok(*number != 0.0 && !number.is_nan()),
            Self::Boolean(value) => Ok(*value),
        }
    }

    pub(crate) fn abs(self) -> Self {
        match self {
            Self::Integer(number) => Self::Integer(number.abs()),
            Self::Decimal(number) => Self::Decimal(number.abs()),
            Self::Double(number) => Self::Double(number.abs()),
            other => other,
        }
    }

    /// To the nearest whole number, and halves upwards.
    pub(crate) fn round(self) -> Self {
        match self {
            Self::Decimal(number) => {
                let mode = if number.sign() == Sign::Minus {
                    RoundingMode::HalfDown
                } else {
                    RoundingMode::HalfUp
                };
                Self::Decimal(number.with_scale_round(0, mode))
            }
            Self::Double(number) => Self::Double(round_double(number)),
            other => other,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::Node(_) => "a node",
            Self::Untyped(_) => "untyped text",
            Self::String(_) => "a string",
            Self::Integer(_) => "an integer",
            Self::Decimal(_) => "a decimal",
            Self::Double(_) => "a double",
            Self::Boolean(_) => "a boolean",
        }
    }
}

fn wrong_type(expected: &str, found: &Item<'_>) -> EvaluationError {
    let message = format!("expected {expected}, found {}", found.kind());
    EvaluationError::dynamic("XPTY0004", message)
}

/// One pair of a general comparison. Both are atomic.
pub(crate) fn general_pair(
    comparison: Comparison,
    left: &Item<'_>,
    right: &Item<'_>,
) -> Result<bool> {
    use Item::{Boolean, Decimal, Double, Integer, Untyped};
    // Untyped text takes the type of the other side.
    let convert = |untyped: &Item<'_>, other: &Item<'_>| -> Result<Option<Item<'_>>> {
        Ok(match (untyped, other) {
            (Untyped(_), Integer(_) | Decimal(_) | Double(_)) => Some(Double(untyped.to_double()?)),
            (Untyped(_), Boolean(_)) => Some(Boolean(untyped.to_boolean()?)),
            _ => None,
        })
    };
    let new_left = convert(left, right)?;
    let new_right = convert(right, left)?;
    let left = new_left.as_ref().unwrap_or(left);
    value_pair(comparison, left, new_right.as_ref().unwrap_or(right))
}

/// Compares two atomic values. Untyped text is a string.
pub(crate) fn value_pair(
    comparison: Comparison,
    left: &Item<'_>,
    right: &Item<'_>,
) -> Result<bool> {
    use Item::{Boolean, Decimal, Double, Integer, String, Untyped};
    let order = match (left, right) {
        (Untyped(a) | String(a), Untyped(b) | String(b)) => Some(a.cmp(b)),
        (Boolean(a), Boolean(b)) => Some(a.cmp(b)),
        (Integer(a) | Decimal(a), Integer(b) | Decimal(b)) => Some(a.cmp(b)),
        (Double(_), Integer(_) | Decimal(_) | Double(_)) | (Integer(_) | Decimal(_), Double(_)) => {
            left.to_double()?.partial_cmp(&right.to_double()?)
        }
        _ => {
            let message = format!("cannot compare {} with {}", left.kind(), right.kind());
            return Err(EvaluationError::dynamic("XPTY0004", message));
        }
    };
    // Without an order, one side is NaN, and only `!=` is true.
    Ok(match comparison {
        Comparison::Equal => order == Some(Ordering::Equal),
        Comparison::NotEqual => order != Some(Ordering::Equal),
        Comparison::Less => order == Some(Ordering::Less),
        Comparison::LessOrEqual => order.is_some_and(Ordering::is_le),
        Comparison::Greater => order == Some(Ordering::Greater),
        Comparison::GreaterOrEqual => order.is_some_and(Ordering::is_ge),
    })
}

/// Both operands are numbers.
pub(crate) fn arithmetic<'a>(
    operator: Arithmetic,
    left: &Item<'a>,
    right: &Item<'a>,
) -> Result<Item<'a>> {
    use Item::{Decimal, Double, Integer};
    let (a, b) = match (left, right) {
        (Integer(a) | Decimal(a), Integer(b) | Decimal(b)) => (a, b),
        _ => {
            let (a, b) = (left.to_double()?, right.to_double()?);
            return Ok(Double(match operator {
                Arithmetic::Add => a + b,
                Arithmetic::Subtract => a - b,
                Arithmetic::Multiply => a * b,
                Arithmetic::Divide => a / b,
                // The sign of the dividend, as in IEEE fmod.
                Arithmetic::Modulo => a % b,
            }));
        }
    };
    let number = match operator {
        Arithmetic::Add => a + b,
        Arithmetic::Subtract => a - b,
        Arithmetic::Multiply => a * b,
        Arithmetic::Divide => return Ok(Decimal(limited(divide(left, right)?)?)),
        Arithmetic::Modulo => remainder(a, b)?,
    };
    let number = limited(number)?;
    Ok(match (left, right) {
        (Integer(_), Integer(_)) => Integer(number),
        _ => Decimal(number),
    })
}

/// Keeps 18 fractional digits, and more if the scale of `a` is larger than that of
/// `b`. The standard leaves this open, and this is what Saxon does.
fn divide(a: &Item<'_>, b: &Item<'_>) -> Result<BigDecimal> {
    // Decimals lose their zeros at the end, so 410.0 has the scale -1.
    let digits = |number: &Item<'_>| -> Result<(BigInt, i64)> {
        match number {
            Item::Decimal(number) => Ok(number.normalized().into_bigint_and_scale()),
            other => Ok(other.to_decimal()?.into_bigint_and_scale()),
        }
    };
    let (a, a_scale) = digits(a)?;
    let (b, b_scale) = digits(b)?;
    if b.is_zero() {
        return Err(EvaluationError::dynamic("FOAR0001", "division by zero"));
    }
    let scale = (a_scale - b_scale).max(0) + 18;
    let shift = u32::try_from(scale - a_scale + b_scale)
        .map_err(|_| EvaluationError::LimitReached(DIGITS))?;
    let a = a * BigInt::from(10).pow(shift);
    let (mut quotient, rest) = (&a / &b, &a % &b);
    // Halves are rounded towards zero.
    if rest.magnitude() * 2u8 > *b.magnitude() {
        quotient += if a.sign() == b.sign() { 1 } else { -1 };
    }
    Ok(BigDecimal::new(quotient, scale))
}

/// `a - b * trunc(a div b)`, which has the sign of `a`. Exact.
fn remainder(a: &BigDecimal, b: &BigDecimal) -> Result<BigDecimal> {
    let (a, a_scale) = a.as_bigint_and_scale();
    let (b, b_scale) = b.as_bigint_and_scale();
    if b.is_zero() {
        return Err(EvaluationError::dynamic("FOAR0001", "division by zero"));
    }
    let scale = a_scale.max(b_scale);
    let widen = |digits: &BigInt, from: i64| {
        let shift = u32::try_from(scale - from).map_err(|_| EvaluationError::LimitReached(DIGITS));
        Ok::<_, EvaluationError>(digits * BigInt::from(10).pow(shift?))
    };
    let rest = widen(&a, a_scale)? % widen(&b, b_scale)?;
    Ok(BigDecimal::new(rest, scale))
}

const DIGITS: &str = "digits of a number";

/// Refuses numbers whose size would make the next operation slow.
fn limited(number: BigDecimal) -> Result<BigDecimal> {
    let (digits, scale) = number.as_bigint_and_scale();
    // One digit has more than three bits.
    let digits = usize::try_from(digits.bits() / 4).unwrap_or(usize::MAX);
    if digits > MAX_DIGITS || scale.unsigned_abs() > MAX_DIGITS as u64 {
        return Err(EvaluationError::LimitReached(DIGITS));
    }
    Ok(number)
}

/// XML white space around a value has no meaning, and other white space has.
fn trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\r', '\n'])
}

fn not_a(kind: &str, text: &str) -> EvaluationError {
    let start: String = text.chars().take(40).collect();
    EvaluationError::dynamic("FORG0001", format!("{start:?} is not a {kind}"))
}

pub(crate) fn parse_decimal(text: &str) -> Result<BigDecimal> {
    let number = trim(text);
    if !is_decimal(number) {
        return Err(not_a("decimal", text));
    }
    if number.len() > MAX_DIGITS {
        return Err(EvaluationError::LimitReached(DIGITS));
    }
    number.parse().map_err(|_| not_a("decimal", text))
}

/// A sign, digits, and a point before, between or behind them.
fn is_decimal(number: &str) -> bool {
    let digits = number.strip_prefix(['+', '-']).unwrap_or(number);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let is_digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    is_digits(whole) && is_digits(fraction) && !(whole.is_empty() && fraction.is_empty())
}

/// An optional sign and digits.
fn parse_integer(text: &str) -> Result<BigDecimal> {
    let number = trim(text);
    let digits = number.strip_prefix(['+', '-']).unwrap_or(number);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(not_a("integer", text));
    }
    parse_decimal(number)
}

pub(crate) fn parse_double(text: &str) -> Result<f64> {
    let number = trim(text);
    match number {
        "INF" => return Ok(f64::INFINITY),
        "-INF" => return Ok(f64::NEG_INFINITY),
        "NaN" => return Ok(f64::NAN),
        _ => {}
    }
    // Rust accepts more spellings, such as `inf`.
    let (mantissa, exponent) = number.split_once(['e', 'E']).unwrap_or((number, "0"));
    let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    let valid = is_decimal(mantissa)
        && !exponent.is_empty()
        && exponent.bytes().all(|byte| byte.is_ascii_digit());
    if !valid {
        return Err(not_a("double", text));
    }
    number.parse().map_err(|_| not_a("double", text))
}

fn parse_boolean(text: &str) -> Result<bool> {
    match trim(text) {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(not_a("boolean", text)),
    }
}

/// Reading the digits again gives the correctly rounded value.
fn nearest_double(number: &BigDecimal) -> f64 {
    let (digits, scale) = number.as_bigint_and_scale();
    let text = format!("{digits}e{}", -i128::from(scale));
    text.parse().unwrap_or(f64::NAN)
}

fn round_double(number: f64) -> f64 {
    let floor = number.floor();
    // Adding one half first would be wrong for 0.49999999999999994.
    let rounded = if number - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    };
    // From -0.5 to 0, the result is negative zero.
    if rounded == 0.0 {
        rounded.copysign(number)
    } else {
        rounded
    }
}

/// The form of `xs:string(xs:double)`.
fn double_text(number: f64) -> String {
    if number.is_nan() {
        return "NaN".into();
    }
    if number.is_infinite() {
        return if number > 0.0 { "INF" } else { "-INF" }.into();
    }
    if number == 0.0 || (1e-6..1e6).contains(&number.abs()) {
        return number.to_string();
    }
    let text = format!("{number:E}");
    match text.split_once('E') {
        Some((mantissa, exponent)) if !mantissa.contains('.') => format!("{mantissa}.0E{exponent}"),
        _ => text,
    }
}

/// Type and text of each item, for messages and tests.
impl fmt::Debug for Value<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.items).finish()
    }
}

impl fmt::Debug for Item<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            Self::Node(node) => {
                let local = node.name().map_or("", |name| name.local);
                let start = node.span().start;
                return match node.kind() {
                    NodeKind::Document => f.write_str("document"),
                    NodeKind::Element => write!(f, "{local}@{start}"),
                    NodeKind::Attribute => write!(f, "@{local}@{start}"),
                    NodeKind::Text => write!(f, "text@{start}"),
                };
            }
            Self::Untyped(text) => return write!(f, "untyped {text:?}"),
            Self::String(text) => return write!(f, "string {text:?}"),
            Self::Integer(_) => "integer",
            Self::Decimal(_) => "decimal",
            Self::Double(_) => "double",
            Self::Boolean(_) => "boolean",
        };
        write!(f, "{kind} {}", self.clone().into_text())
    }
}
