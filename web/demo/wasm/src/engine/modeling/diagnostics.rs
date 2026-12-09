use std::collections::BTreeMap;

use baozi::model::csg::CsgControl;
use baozi::model::recipe::metadata::ValueDimension;
use baozi::model::recipe::text::{
    NullResolver, TextCheckReport, TextDiagnostic, TextDiagnosticSeverity, TextParseBudget,
    check_recipe_bzi, summarize_bzi_params,
};
use baozi::model::recipe::{ParamKind, ParamValue};
use baozi::session::SessionBudget;
use serde::Serialize;
use serde_json::{Value, json};

use super::ModelingFailure;

#[derive(Debug, Serialize)]
pub struct BziDiagnosticDto {
    pub code: String,
    pub severity: TextDiagnosticSeverity,
    pub message: String,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub byte_span: Option<[usize; 2]>,
    pub hint: Option<String>,
}

impl From<TextDiagnostic> for BziDiagnosticDto {
    fn from(d: TextDiagnostic) -> Self {
        Self {
            code: d.code.into(),
            severity: d.severity,
            message: d.message,
            line: d.location.map(|p| p.line),
            column: d.location.map(|p| p.column),
            byte_span: d.span.map(|s| [s.start, s.end]),
            hint: d.hint,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct BziParamDto {
    pub name: String,
    pub kind: &'static str,
    pub unit: Option<&'static str>,
    pub default_json: Value,
    pub override_json: Value,
    pub effective_json: Value,
    pub min: Value,
    pub max: Value,
}

#[derive(Debug, Serialize)]
pub struct CheckBziDto {
    pub passed: bool,
    pub diagnostics: Vec<BziDiagnosticDto>,
    pub dropped_diagnostics: usize,
    pub max_dropped_severity: Option<TextDiagnosticSeverity>,
    pub lowered_digest: Option<String>,
    pub params: Vec<BziParamDto>,
}

pub(super) fn with_diagnostics(
    mut err: ModelingFailure,
    source: &str,
    overrides: &BTreeMap<String, ParamValue>,
) -> ModelingFailure {
    if err.error_kind.starts_with("bzi.")
        || matches!(
            err.error_kind.as_str(),
            "invalid_recipe" | "compile_failed" | "validation_failed" | "budget_exceeded"
        )
    {
        err.diagnostics = check(source, overrides)
            .diagnostics
            .into_iter()
            .map(Into::into)
            .collect();
        // Session compile errors can include a source position even when static checking passed.
        if let Some((line, column)) = position_prefix(&err.message)
            && !err
                .diagnostics
                .iter()
                .any(|d| d.line == Some(line) && d.column == Some(column))
        {
            let mut byte_span = None;
            if let Some((line_start, text)) = source
                .split_inclusive('\n')
                .scan(0, |offset, text| {
                    let start = *offset;
                    *offset += text.len();
                    Some((start, text))
                })
                .nth(line.saturating_sub(1))
            {
                let content = if line == 1 {
                    text.strip_prefix('\u{feff}').unwrap_or(text)
                } else {
                    text
                };
                if let Some((offset, ch)) = content.char_indices().nth(column.saturating_sub(1)) {
                    let start = line_start + text.len() - content.len() + offset;
                    byte_span = Some([start, start + ch.len_utf8()]);
                }
            }
            err.diagnostics.push(BziDiagnosticDto {
                code: err.error_kind.clone(),
                severity: TextDiagnosticSeverity::Error,
                message: err.message.clone(),
                line: Some(line),
                column: Some(column),
                byte_span,
                hint: None,
            });
        }
    }
    err
}

fn position_prefix(message: &str) -> Option<(usize, usize)> {
    let mut fields = message.splitn(3, ':');
    Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
}

pub(super) fn check(source: &str, overrides: &BTreeMap<String, ParamValue>) -> TextCheckReport {
    let budget = SessionBudget::default();
    check_recipe_bzi(
        source,
        overrides,
        &budget.model,
        &TextParseBudget::for_model(&budget.model),
        &budget.templates,
        CsgControl::default(),
        &NullResolver,
    )
}

pub(super) fn params(source: &str) -> Vec<BziParamDto> {
    let budget = SessionBudget::default();
    summarize_bzi_params(
        source,
        &BTreeMap::new(),
        &budget.model,
        &TextParseBudget::for_model(&budget.model),
        &budget.templates,
        CsgControl::default(),
    )
    .into_iter()
    .filter_map(|param| {
        let (kind, unit) = match (param.dimension, param.kind) {
            (ValueDimension::LengthMeters, _) => ("length", Some("m")),
            (ValueDimension::AngleDegrees, _) => ("angle", Some("deg")),
            (_, ParamKind::Float) => ("float", None),
            (_, ParamKind::Int) => ("int", None),
            (_, ParamKind::Uint) => ("uint", None),
            (_, ParamKind::Bool) => ("bool", None),
            (_, ParamKind::String) => ("string", None),
            _ => return None,
        };
        Some(BziParamDto {
            name: param.name,
            kind,
            unit,
            default_json: param_json(param.default_value),
            override_json: param_json(param.override_value),
            effective_json: param_json(param.effective_value),
            min: param_json(param.min),
            max: param_json(param.max),
        })
    })
    .collect()
}

fn param_json(value: Option<ParamValue>) -> Value {
    const MAX_SAFE: u64 = (1 << 53) - 1;
    match value {
        Some(ParamValue::Int(n)) if n.unsigned_abs() > MAX_SAFE => json!(n.to_string()),
        Some(ParamValue::Uint(n)) if n > MAX_SAFE => json!(n.to_string()),
        other => json!(other),
    }
}
