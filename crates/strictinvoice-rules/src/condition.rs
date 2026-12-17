//! An XPath condition on a whole document, such as the match of a KoSIT
//! scenario.

use std::collections::BTreeMap;

use strictinvoice_xml::Document;
use strictinvoice_xpath::{Budget, DynamicContext, EvaluationError, Expression, StaticContext};

/// A compiled XPath expression whose effective boolean value is taken, with the
/// document node as the context item. Only the functions of XPath are known.
#[derive(Debug, Clone)]
pub struct Condition {
    source: String,
    expression: Expression,
}

/// Why a condition has no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConditionError {
    /// An error of the standard, such as `XPTY0004`.
    Dynamic { code: &'static str, message: String },
    /// A limit was reached, or a construct is not supported. The value is not
    /// known: the condition could be true or false.
    Undecided(String),
}

impl Condition {
    /// The text says why the expression cannot be used.
    pub fn compile(source: &str, namespaces: &BTreeMap<String, String>) -> Result<Self, String> {
        let context = StaticContext {
            namespaces,
            variables: &[],
            functions: None,
        };
        let expression = Expression::compile(source, &context).map_err(|it| it.to_string())?;
        Ok(Self {
            source: source.to_owned(),
            expression,
        })
    }

    /// As written.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// At most `steps` steps are used.
    pub fn holds(&self, document: &Document<'_>, steps: u64) -> Result<bool, ConditionError> {
        let documents = BTreeMap::new();
        let budget = Budget::new(steps);
        let context = DynamicContext {
            node: Some(document.root()),
            variables: &[],
            documents: &documents,
            budget: &budget,
            cache: None,
            functions: None,
        };
        let value = self.expression.evaluate(&context);
        match value.and_then(|value| value.effective_boolean()) {
            Ok(holds) => Ok(holds),
            Err(EvaluationError::Dynamic { code, message }) => {
                Err(ConditionError::Dynamic { code, message })
            }
            Err(error) => Err(ConditionError::Undecided(error.to_string())),
        }
    }
}
