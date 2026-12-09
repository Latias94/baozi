//! Typed parameters and resource-bounded recipe template resolution.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::Recipe;
use crate::error::{ModelError, ModelErrorKind};

mod expression;
mod resolve;
mod schema;

pub(super) use resolve::{Overrides, resolve, resolve_text};
pub(super) use schema::{NodeFields, ROOT, Scalar, Shape};

pub(super) const DEFAULT_MAX_EVAL_STEPS: usize = 262_144;

/// The declared type of a recipe parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ParamKind {
    /// Finite double-precision floating-point number.
    Float,
    /// Signed 64-bit integer.
    Int,
    /// Unsigned 64-bit integer, for values such as procedural texture seeds.
    Uint,
    /// Boolean flag.
    Bool,
    /// Literal string.
    String,
}

/// A typed parameter value supplied by the author or caller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum ParamValue {
    /// Signed 64-bit integer.
    Int(i64),
    /// Unsigned 64-bit integer.
    Uint(u64),
    /// Finite double-precision floating-point number.
    Float(f64),
    /// Boolean flag.
    Bool(bool),
    /// Literal string.
    String(String),
}

impl ParamValue {
    /// Parses a CLI value according to its declared parameter kind.
    pub fn parse_cli_value(kind: ParamKind, raw: &str) -> Result<Self, ModelError> {
        let value = match kind {
            ParamKind::Float => raw
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(Self::Float),
            ParamKind::Int => raw.parse().ok().map(Self::Int),
            ParamKind::Uint => raw.parse().ok().map(Self::Uint),
            ParamKind::Bool => raw.parse().ok().map(Self::Bool),
            ParamKind::String => Some(Self::String(raw.to_owned())),
        };
        value
            .map(Self::normalized)
            .ok_or_else(|| invalid(format!("expected {kind:?} CLI value")))
    }

    /// Returns the value's type.
    pub fn kind(&self) -> ParamKind {
        match self {
            Self::Float(_) => ParamKind::Float,
            Self::Int(_) => ParamKind::Int,
            Self::Uint(_) => ParamKind::Uint,
            Self::Bool(_) => ParamKind::Bool,
            Self::String(_) => ParamKind::String,
        }
    }

    fn normalized(self) -> Self {
        match self {
            Self::Float(v) => Self::Float(if v == 0.0 { 0.0 } else { v }),
            other => other,
        }
    }

    fn normalized_for(self, kind: ParamKind) -> Self {
        match (kind, self) {
            (ParamKind::Uint, Self::Int(n)) if n >= 0 => Self::Uint(n as u64),
            (_, value) => value.normalized(),
        }
    }

    fn byte_len(&self) -> usize {
        match self {
            Self::String(s) => s.len(),
            Self::Bool(_) => 1,
            Self::Float(_) | Self::Int(_) | Self::Uint(_) => 8,
        }
    }
}

/// A parameter declaration with a typed default and optional inclusive numeric bounds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamDecl {
    /// Declared type.
    #[serde(rename = "type")]
    pub kind: ParamKind,
    /// Value used when no override is supplied.
    pub default: ParamValue,
    /// Inclusive lower bound for numeric values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<ParamValue>,
    /// Inclusive upper bound for numeric values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<ParamValue>,
    /// Optional author-facing description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl ParamDecl {
    /// Validates the declaration's type, bounds and default.
    pub fn validate(&self) -> Result<(), ModelError> {
        if !matches!(
            self.kind,
            ParamKind::Float | ParamKind::Int | ParamKind::Uint
        ) && (self.min.is_some() || self.max.is_some())
        {
            return Err(invalid("only numeric parameters may have bounds"));
        }
        for value in self.min.iter().chain(&self.max) {
            self.validate_type(value)?;
        }
        if let (Some(min), Some(max)) = (&self.min, &self.max)
            && greater(min, max)
        {
            return Err(invalid("minimum exceeds maximum"));
        }
        self.validate_value(&self.default)
    }

    /// Checks an override against this declaration's type and inclusive bounds.
    pub fn validate_value(&self, value: &ParamValue) -> Result<(), ModelError> {
        self.validate_type(value)?;
        if self.min.as_ref().is_some_and(|min| greater(min, value))
            || self.max.as_ref().is_some_and(|max| greater(value, max))
        {
            return Err(invalid("parameter value is outside its bounds"));
        }
        Ok(())
    }

    fn validate_type(&self, value: &ParamValue) -> Result<(), ModelError> {
        if value.kind() != self.kind || matches!(value, ParamValue::Float(v) if !v.is_finite()) {
            return Err(invalid(format!(
                "expected finite {:?} parameter value",
                self.kind
            )));
        }
        Ok(())
    }
}

fn greater(left: &ParamValue, right: &ParamValue) -> bool {
    match (left, right) {
        (ParamValue::Int(a), ParamValue::Int(b)) => a > b,
        (ParamValue::Uint(a), ParamValue::Uint(b)) => a > b,
        (ParamValue::Float(a), ParamValue::Float(b)) => a > b,
        _ => false,
    }
}

impl<'de> Deserialize<'de> for ParamDecl {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            #[serde(rename = "type")]
            kind: ParamKind,
            default: ParamValue,
            min: Option<ParamValue>,
            max: Option<ParamValue>,
            description: Option<String>,
        }
        let wire = Wire::deserialize(deserializer)?;
        // The declared kind determines how JSON numeric literals are read,
        // just as it does for CLI values. Arithmetic promotions are checked
        // separately by the expression evaluator.
        let coerce = |value| match (wire.kind, value) {
            (ParamKind::Float, ParamValue::Int(n)) => ParamValue::Float(n as f64),
            (ParamKind::Float, ParamValue::Uint(n)) => ParamValue::Float(n as f64),
            (kind, value) => value.normalized_for(kind),
        };
        let decl = Self {
            kind: wire.kind,
            default: coerce(wire.default),
            min: wire.min.map(coerce),
            max: wire.max.map(coerce),
            description: wire.description,
        };
        decl.validate().map_err(serde::de::Error::custom)?;
        Ok(decl)
    }
}

/// Independent ceilings on template expansion and expression evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TemplateBudget {
    /// Maximum number of declared parameters.
    pub max_params: usize,
    /// Maximum number of scalar marker replacements.
    pub max_substitutions: usize,
    /// Maximum UTF-8 bytes per expression.
    pub max_expr_bytes: usize,
    /// Maximum tokens per expression.
    pub max_expr_tokens: usize,
    /// Maximum syntactic and arithmetic tree depth, capped at 128 for stack safety.
    pub max_expr_depth: usize,
    /// Maximum cumulative expression evaluation steps.
    pub max_eval_steps: usize,
    /// Maximum cumulative override key and value bytes.
    pub max_override_bytes: usize,
    /// Maximum compact JSON bytes after template expansion.
    pub max_expanded_bytes: usize,
}

impl Default for TemplateBudget {
    fn default() -> Self {
        Self {
            max_params: 256,
            max_substitutions: 16_384,
            max_expr_bytes: 256,
            max_expr_tokens: 64,
            max_expr_depth: 16,
            max_eval_steps: DEFAULT_MAX_EVAL_STEPS,
            max_override_bytes: 1024 * 1024,
            max_expanded_bytes: 4 * 1024 * 1024,
        }
    }
}

macro_rules! budget_builders {
    ($($field:ident => $method:ident),* $(,)?) => {
        impl TemplateBudget {
            $(#[doc = concat!("Sets `", stringify!($field), "` and returns the budget.")]
            #[must_use]
            pub const fn $method(mut self, limit: usize) -> Self {
                self.$field = limit;
                self
            })*
        }
    };
}

budget_builders! {
    max_params => with_max_params,
    max_substitutions => with_max_substitutions,
    max_expr_bytes => with_max_expr_bytes,
    max_expr_tokens => with_max_expr_tokens,
    max_expr_depth => with_max_expr_depth,
    max_eval_steps => with_max_eval_steps,
    max_override_bytes => with_max_override_bytes,
    max_expanded_bytes => with_max_expanded_bytes,
}

/// A resolved typed recipe and the effective values of all declared parameters.
#[derive(Debug, Clone)]
pub struct ResolvedRecipe {
    /// Resolved graph, with no template metadata in its identity.
    pub recipe: Recipe,
    /// Default or overridden values, including unused parameters.
    pub resolved_params: BTreeMap<String, ParamValue>,
    /// Whether the source JSON declared `params` or used a `$param` or `$expr` substitution.
    pub had_template_markers: bool,
}

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

fn charge(used: &mut usize, amount: usize, limit: usize, name: &str) -> Result<(), ModelError> {
    let total = used
        .checked_add(amount)
        .ok_or_else(crate::budget::overflow)?;
    if total > limit {
        return Err(ModelError::new(
            ModelErrorKind::BudgetExceeded,
            format!("{name}: {total} exceeds limit {limit}"),
        ));
    }
    *used = total;
    Ok(())
}
