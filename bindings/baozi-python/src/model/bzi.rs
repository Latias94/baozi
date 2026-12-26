use std::collections::BTreeMap;
use std::fmt::Write;

use baozi::model::csg::CsgControl;
use baozi::model::recipe::params::{ParamValue, TemplateBudget};
use baozi::model::recipe::text::{
    self, LoopIterValue, NullResolver, ParsedBziRecipe, TextCheckReport, TextDiagnostic,
    TextDiagnosticSeverity, TextError, TextParseBudget,
};
use baozi::model::{ModelBudget, ModelError, ModelErrorKind, Recipe};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyMapping, PyString, PyTuple};

use super::{
    bounded_recipe_bytes, bounded_utf8_bytes, model_budget, override_budget_error, override_text,
    param_values,
};
use crate::{error, extract, options::limit_value};

/// Parses `bzi 1` text and returns the canonical resolved v1 recipe JSON.
#[pyfunction]
#[pyo3(signature = (source, *, params=None, budget=None))]
fn parse_bzi_to_recipe_json(
    py: Python<'_>,
    source: &Bound<'_, PyString>,
    params: Option<&Bound<'_, PyMapping>>,
    budget: Option<&Bound<'_, PyDict>>,
) -> PyResult<String> {
    let budget = model_budget(budget)?;
    let source_bytes = bounded_recipe_bytes(source, &budget)?;
    let source = std::str::from_utf8(source_bytes.as_bytes()).expect("Python encoded UTF-8");
    let overrides = param_values(params, &TemplateBudget::default())?;
    let recipe = py
        .detach(|| {
            parse_bzi(source, &overrides, &budget, CsgControl::default())
                .map(|parsed| parsed.resolved.recipe)
        })
        .map_err(|err| error::model(py, err))?;
    // Parsing-only metadata and input buffers can be released before serialization.
    drop(source_bytes);
    drop(overrides);
    py.detach(|| recipe.to_canonical_json_bounded(&budget))
        .map_err(|err| error::model(py, err))
}

/// Formats resolved or editable v1 recipe JSON as `bzi 1` text.
#[pyfunction]
#[pyo3(signature = (recipe_json, *, params=None, template=false, budget=None))]
fn format_recipe_bzi(
    py: Python<'_>,
    recipe_json: &Bound<'_, PyString>,
    params: Option<&Bound<'_, PyMapping>>,
    template: bool,
    budget: Option<&Bound<'_, PyDict>>,
) -> PyResult<String> {
    let budget = model_budget(budget)?;
    let recipe_json = bounded_recipe_bytes(recipe_json, &budget)?;
    let json = recipe_json.as_bytes();
    let overrides = param_values(params, &TemplateBudget::default())?;
    let limits = TextParseBudget::for_model(&budget);
    if template {
        let json = std::str::from_utf8(json).expect("Python encoded UTF-8");
        return py
            .detach(|| text::format_template_bzi(json, &overrides, &budget, &limits))
            .map_err(|err| error::model(py, err));
    }
    let recipe = py
        .detach(|| {
            Recipe::from_json_with_params(json, &overrides, &budget).map(|resolved| resolved.recipe)
        })
        .map_err(|err| error::model(py, err))?;
    drop(recipe_json);
    drop(overrides);
    py.detach(|| text::format_recipe_bzi(&recipe, &budget, &limits))
        .map_err(|err| error::model(py, err))
}

pub(super) fn parse_bzi(
    source: &str,
    overrides: &BTreeMap<String, ParamValue>,
    budget: &ModelBudget,
    control: CsgControl<'_>,
) -> Result<ParsedBziRecipe, ModelError> {
    text::parse_recipe_bzi_with_params_with_control(
        source,
        overrides,
        budget,
        &TextParseBudget::for_model(budget),
        &TemplateBudget::default(),
        control,
        &NullResolver,
    )
    .map_err(model_text_error)
}

pub(super) fn model_text_error(error: TextError) -> ModelError {
    let loop_iterations = error
        .iteration_context()
        .iter()
        .map(|(_, index)| index.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let position = error.position;
    let mut error = error.into_model_error();
    if let Some(position) = position {
        error.message = format!("{}:{}: {}", position.line, position.column, error.message);
    }
    if !loop_iterations.is_empty() {
        write!(error.message, " (loop iterations [{loop_iterations}])")
            .expect("writing to String cannot fail");
    }
    error
}

fn iteration_index(index: LoopIterValue) -> PyResult<i128> {
    match index {
        LoopIterValue::Signed(value) => Ok(i128::from(value)),
        LoopIterValue::Unsigned(value) => Ok(i128::from(value)),
        _ => Err(PyValueError::new_err(
            "unsupported BZI loop iteration value",
        )),
    }
}

fn bounded_bzi_bytes<'py>(
    source: &Bound<'py, PyString>,
    budget: &ModelBudget,
    limits: &TextParseBudget,
) -> PyResult<Result<Bound<'py, PyBytes>, ModelError>> {
    let limit = limits
        .max_source_bytes
        .min(budget.max_recipe_bytes)
        .min(budget.max_memory_bytes);
    Ok(
        bounded_utf8_bytes(source, limit, budget.max_memory_bytes)?.map_err(|bytes| {
            ModelError::new(
                ModelErrorKind::BudgetExceeded,
                format!("BZI source bytes: {bytes} exceeds limit {limit}"),
            )
        }),
    )
}

fn source_budget_report(error: ModelError, max_diagnostics: usize) -> TextCheckReport {
    let severity = TextDiagnosticSeverity::Error;
    let mut report = TextCheckReport::default();
    if max_diagnostics == 0 {
        report.dropped_diagnostics = 1;
        report.max_dropped_severity = Some(severity);
    } else {
        report.diagnostics.push(TextDiagnostic {
            code: "bzi.budget_exceeded",
            severity,
            message: error.message,
            span: None,
            location: None,
            loop_iterations: Vec::new(),
            hint: None,
        });
    }
    report
}

/// Checks BZI source and returns diagnostics and lowering statistics without loading assets.
#[pyfunction]
#[pyo3(signature = (source, *, params=None, cli_params=None, budget=None, text_budget=None, template_budget=None))]
fn check_recipe_bzi<'py>(
    py: Python<'py>,
    source: &Bound<'_, PyString>,
    params: Option<&Bound<'_, PyMapping>>,
    cli_params: Option<&Bound<'_, PyAny>>,
    budget: Option<&Bound<'_, PyDict>>,
    text_budget: Option<&Bound<'_, PyDict>>,
    template_budget: Option<&Bound<'_, PyDict>>,
) -> PyResult<Bound<'py, PyDict>> {
    if params.is_some() && cli_params.is_some() {
        return Err(PyValueError::new_err(
            "params and cli_params are mutually exclusive",
        ));
    }
    let budget = model_budget(budget)?;
    let limits = text_limits(text_budget, &budget)?;
    let template_limits = template_limits(template_budget)?;
    let source_bytes = match bounded_bzi_bytes(source, &budget, &limits)? {
        Ok(bytes) => bytes,
        Err(err) => return check_report(py, source_budget_report(err, limits.max_diagnostics)),
    };
    let source = std::str::from_utf8(source_bytes.as_bytes()).expect("Python encoded UTF-8");
    let control = CsgControl::default();
    let report = if let Some(pairs) = cli_params {
        let pairs = cli_overrides(pairs, &template_limits)?;
        py.detach(|| {
            text::check_recipe_bzi_with_cli_params(
                source,
                &pairs,
                &budget,
                &limits,
                &template_limits,
                control,
                &NullResolver,
            )
        })
    } else {
        let overrides = param_values(params, &template_limits)?;
        py.detach(|| {
            text::check_recipe_bzi(
                source,
                &overrides,
                &budget,
                &limits,
                &template_limits,
                control,
                &NullResolver,
            )
        })
    };
    drop(source_bytes);
    check_report(py, report)
}

/// Formats authored BZI source while preserving comments and unevaluated expressions.
#[pyfunction]
#[pyo3(signature = (source, *, budget=None, text_budget=None))]
fn format_source_bzi(
    py: Python<'_>,
    source: &Bound<'_, PyString>,
    budget: Option<&Bound<'_, PyDict>>,
    text_budget: Option<&Bound<'_, PyDict>>,
) -> PyResult<String> {
    let budget = model_budget(budget)?;
    let limits = text_limits(text_budget, &budget)?;
    let source_bytes =
        bounded_bzi_bytes(source, &budget, &limits)?.map_err(|err| error::model(py, err))?;
    let source = std::str::from_utf8(source_bytes.as_bytes()).expect("Python encoded UTF-8");
    py.detach(|| text::format_source_bzi(source, &budget, &limits))
        .map_err(|err| error::model(py, model_text_error(err)))
}

fn text_limits(
    config: Option<&Bound<'_, PyDict>>,
    budget: &ModelBudget,
) -> PyResult<TextParseBudget> {
    let mut limits = TextParseBudget::for_model(budget);
    if let Some(config) = config {
        for pair in extract::options(config)? {
            let (key, value) = pair?;
            let field = match key.as_str() {
                "max_source_bytes" => &mut limits.max_source_bytes,
                "max_tokens" => &mut limits.max_tokens,
                "max_nesting_depth" => &mut limits.max_nesting_depth,
                "max_pipe_stages" => &mut limits.max_pipe_stages,
                "max_loop_iterations" => &mut limits.max_loop_iterations,
                "max_total_loop_iterations" => &mut limits.max_total_loop_iterations,
                "max_lowered_json_bytes" => &mut limits.max_lowered_json_bytes,
                "max_resolved_json_bytes" => &mut limits.max_resolved_json_bytes,
                "max_formatted_bytes" => &mut limits.max_formatted_bytes,
                "max_call_depth" => &mut limits.max_call_depth,
                "max_part_instantiations" => &mut limits.max_part_instantiations,
                "max_fn_calls" => &mut limits.max_fn_calls,
                "max_eval_steps" => &mut limits.max_eval_steps,
                "max_diagnostics" => &mut limits.max_diagnostics,
                "max_def_name_bytes" => &mut limits.max_def_name_bytes,
                _ => {
                    return Err(PyValueError::new_err(format!(
                        "unknown text budget key {key:?}"
                    )));
                }
            };
            *field = limit_value(&key, &value)?;
        }
    }
    Ok(limits)
}

fn template_limits(config: Option<&Bound<'_, PyDict>>) -> PyResult<TemplateBudget> {
    let mut limits = TemplateBudget::default();
    if let Some(config) = config {
        for pair in extract::options(config)? {
            let (key, value) = pair?;
            let field = match key.as_str() {
                "max_params" => &mut limits.max_params,
                "max_substitutions" => &mut limits.max_substitutions,
                "max_expr_bytes" => &mut limits.max_expr_bytes,
                "max_expr_tokens" => &mut limits.max_expr_tokens,
                "max_expr_depth" => &mut limits.max_expr_depth,
                "max_eval_steps" => &mut limits.max_eval_steps,
                "max_override_bytes" => &mut limits.max_override_bytes,
                "max_expanded_bytes" => &mut limits.max_expanded_bytes,
                _ => {
                    return Err(PyValueError::new_err(format!(
                        "unknown template budget key {key:?}"
                    )));
                }
            };
            *field = limit_value(&key, &value)?;
        }
    }
    Ok(limits)
}

fn cli_overrides(
    pairs: &Bound<'_, PyAny>,
    limits: &TemplateBudget,
) -> PyResult<Vec<(String, String)>> {
    let mut remaining = limits.max_override_bytes;
    let mut storage = limits
        .max_params
        .saturating_mul(size_of::<(String, String)>());
    extract::sequence(
        pairs,
        limits.max_params,
        &mut storage,
        || override_budget_error(pairs.py()),
        |item, _| {
            let pair = item.cast::<PyTuple>()?;
            if pair.len() != 2 {
                return Err(PyTypeError::new_err(
                    "cli_params entries must be (name, value) pairs",
                ));
            }
            let key = override_text(pair.get_item(0)?.cast::<PyString>()?, &mut remaining)?;
            let value = override_text(pair.get_item(1)?.cast::<PyString>()?, &mut remaining)?;
            Ok((key, value))
        },
    )
}

fn severity(level: TextDiagnosticSeverity) -> &'static str {
    match level {
        TextDiagnosticSeverity::Info => "info",
        TextDiagnosticSeverity::Warning => "warning",
        _ => "error",
    }
}

fn check_report(py: Python<'_>, report: TextCheckReport) -> PyResult<Bound<'_, PyDict>> {
    let diagnostics = PyList::empty(py);
    for (index, row) in report.diagnostics.into_iter().enumerate() {
        extract::checkpoint(py, index)?;
        let diagnostic = PyDict::new(py);
        diagnostic.set_item("code", row.code)?;
        diagnostic.set_item("severity", severity(row.severity))?;
        diagnostic.set_item("message", row.message)?;
        let span = row
            .span
            .map(|span| {
                let bounds = PyDict::new(py);
                bounds.set_item("start", span.start)?;
                bounds.set_item("end", span.end)?;
                Ok::<_, PyErr>(bounds)
            })
            .transpose()?;
        diagnostic.set_item("byte_span", span)?;
        diagnostic.set_item("line", row.location.map(|position| position.line))?;
        diagnostic.set_item("column", row.location.map(|position| position.column))?;
        let iterations = PyList::empty(py);
        for (step, (name, index)) in row.loop_iterations.into_iter().enumerate() {
            extract::checkpoint(py, step)?;
            iterations.append((name, iteration_index(index)?))?;
        }
        diagnostic.set_item("loop_iterations", iterations)?;
        diagnostic.set_item("hint", row.hint)?;
        diagnostics.append(diagnostic)?;
    }

    let usage = report.stats.usage;
    let counters = PyDict::new(py);
    for (key, value) in [
        ("recipe_bytes", usage.recipe_bytes),
        ("nodes", usage.nodes),
        ("instances", usage.instances),
        ("vertices", usage.vertices),
        ("triangles", usage.triangles),
        ("csg_ops", usage.csg_ops),
        ("memory_bytes", usage.memory_bytes),
        ("procedural_keyframes", usage.procedural_keyframes),
        ("textures", usage.textures),
        ("texture_bytes", usage.texture_bytes),
    ] {
        counters.set_item(key, value)?;
    }
    let stats = PyDict::new(py);
    stats.set_item("loop_iterations", report.stats.loop_iterations)?;
    stats.set_item("part_instantiations", report.stats.part_instantiations)?;
    stats.set_item("fn_calls", report.stats.fn_calls)?;
    stats.set_item("eval_steps", report.stats.eval_steps)?;
    stats.set_item("usage", counters)?;

    let result = PyDict::new(py);
    result.set_item("diagnostics", diagnostics)?;
    result.set_item("dropped_diagnostics", report.dropped_diagnostics)?;
    result.set_item(
        "max_dropped_severity",
        report.max_dropped_severity.map(severity),
    )?;
    result.set_item("lowered_digest", report.lowered_digest)?;
    result.set_item("stats", stats)?;
    Ok(result)
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(parse_bzi_to_recipe_json, module)?)?;
    module.add_function(wrap_pyfunction!(format_recipe_bzi, module)?)?;
    module.add_function(wrap_pyfunction!(check_recipe_bzi, module)?)?;
    module.add_function(wrap_pyfunction!(format_source_bzi, module)?)?;
    Ok(())
}
