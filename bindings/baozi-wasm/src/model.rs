use std::collections::BTreeMap;

use baozi::model::ModelBudget;
use baozi::model::csg::CsgControl;
use baozi::model::recipe::metadata::ValueDimension;
use baozi::model::recipe::text::{self, LoopIterValue, NullResolver, TextParseBudget};
use baozi::model::recipe::{ParamValue, TemplateBudget};
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

use crate::decode_options;
use crate::error::Failure;

pub(crate) const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct SourceOptions {
    max_source_bytes: Option<usize>,
    max_diagnostics: Option<usize>,
}

impl SourceOptions {
    fn budgets(options: JsValue) -> Result<(ModelBudget, TextParseBudget), JsValue> {
        let options: Self = decode_options(options)?;
        let model = ModelBudget::default();
        let mut text = TextParseBudget::for_model(&model);
        text.max_source_bytes = bounded_limit(
            "maxSourceBytes",
            options.max_source_bytes,
            text.max_source_bytes,
        )?;
        text.max_diagnostics = bounded_limit(
            "maxDiagnostics",
            options.max_diagnostics,
            text.max_diagnostics,
        )?;
        Ok((model, text))
    }
}

pub(crate) fn bounded_limit(
    name: &str,
    requested: Option<usize>,
    ceiling: usize,
) -> Result<usize, Failure> {
    let limit = requested.unwrap_or(ceiling);
    if limit > ceiling {
        return Err(Failure::options(format!(
            "{name} must be at most {ceiling}"
        )));
    }
    Ok(limit)
}

/// Checks BZI source and returns diagnostics, expansion stats, and parameter metadata as JSON.
#[wasm_bindgen(js_name = checkRecipeBzi)]
pub fn check_recipe_bzi(source: &str, options: JsValue) -> Result<String, JsValue> {
    let (budget, text_budget) = SourceOptions::budgets(options)?;
    let templates = TemplateBudget::default();
    let overrides = BTreeMap::new();
    let control = CsgControl::default();
    let report = text::check_recipe_bzi(
        source,
        &overrides,
        &budget,
        &text_budget,
        &templates,
        control,
        &NullResolver,
    );
    let params = text::summarize_bzi_params(
        source,
        &overrides,
        &budget,
        &text_budget,
        &templates,
        control,
    );
    let diagnostics: Vec<_> = report
        .diagnostics
        .iter()
        .map(|row| {
            let iterations: Vec<_> = row
                .loop_iterations
                .iter()
                .map(|(name, value)| {
                    let value = match value {
                        LoopIterValue::Signed(value) => signed(*value),
                        LoopIterValue::Unsigned(value) => unsigned(*value),
                        other => json!(other.to_string()),
                    };
                    (name, value)
                })
                .collect();
            json!({
                "code": row.code,
                "severity": row.severity,
                "message": row.message,
                "line": row.location.map(|location| location.line),
                "column": row.location.map(|location| location.column),
                "byteSpan": row.span.map(|span| [span.start, span.end]),
                "loopIterations": iterations,
                "hint": row.hint,
            })
        })
        .collect();
    let params: Vec<_> = params
        .into_iter()
        .map(|param| {
            json!({
                "name": param.name,
                "kind": param.kind,
                "dimension": dimension_name(param.dimension),
                "default": param.default_value.map(param_json),
                "override": param.override_value.map(param_json),
                "effective": param.effective_value.map(param_json),
                "min": param.min.map(param_json),
                "max": param.max.map(param_json),
            })
        })
        .collect();
    let stats = report.stats;
    let usage = stats.usage;
    Ok(json!({
        "passed": report.passed(),
        "diagnostics": diagnostics,
        "droppedDiagnostics": report.dropped_diagnostics,
        "maxDroppedSeverity": report.max_dropped_severity,
        "loweredDigest": report.lowered_digest,
        "params": params,
        "stats": {
            "loopIterations": stats.loop_iterations,
            "partInstantiations": stats.part_instantiations,
            "fnCalls": stats.fn_calls,
            "evalSteps": stats.eval_steps,
            "usage": {
                "recipeBytes": usage.recipe_bytes,
                "nodes": usage.nodes,
                "instances": usage.instances,
                "vertices": usage.vertices,
                "triangles": usage.triangles,
                "csgOps": usage.csg_ops,
                "memoryBytes": usage.memory_bytes,
                "proceduralKeyframes": usage.procedural_keyframes,
                "textures": usage.textures,
                "textureBytes": usage.texture_bytes,
            },
        },
    })
    .to_string())
}

/// Formats BZI source using the bounded, lossless Baozi text formatter.
#[wasm_bindgen(js_name = formatSourceBzi)]
pub fn format_source_bzi(source: &str, options: JsValue) -> Result<String, JsValue> {
    let (budget, text_budget) = SourceOptions::budgets(options)?;
    text::format_source_bzi(source, &budget, &text_budget)
        .map_err(|error| Failure::new("validation", "bzi.format", error.to_string()).into())
}

fn dimension_name(dimension: ValueDimension) -> &'static str {
    match dimension {
        ValueDimension::LengthMeters => "length_meters",
        ValueDimension::AngleDegrees => "angle_degrees",
        ValueDimension::AreaSquareMeters => "area_square_meters",
        ValueDimension::Seconds => "seconds",
        ValueDimension::Unitless => "unitless",
        ValueDimension::Count => "count",
        ValueDimension::Text => "text",
        ValueDimension::Boolean => "boolean",
        _ => "other",
    }
}

fn param_json(value: ParamValue) -> Value {
    match value {
        ParamValue::Int(value) => signed(value),
        ParamValue::Uint(value) => unsigned(value),
        other => json!(other),
    }
}

fn signed(value: i64) -> Value {
    if value.unsigned_abs() <= MAX_SAFE_INTEGER {
        json!(value)
    } else {
        json!(value.to_string())
    }
}

fn unsigned(value: u64) -> Value {
    if value <= MAX_SAFE_INTEGER {
        json!(value)
    } else {
        json!(value.to_string())
    }
}
