use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{TextParseBudget, check_limit, parse_with_ledger};
use crate::budget::{ModelBudget, ModelLedger, overflow};
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::canonical::{self, ZeroSign};
use crate::recipe::params::Overrides;
use crate::recipe::{ParamValue, Recipe, TemplateBudget};

mod writer;

use writer::Writer;

/// Formats a resolved recipe as canonical `bzi 1` text under the supplied limits.
///
/// Definitions are written explicitly and ordered arrays keep their recipe order.
/// A successful result can be parsed with the same model and text limits and the
/// default template limits.
pub fn format_recipe_bzi(
    recipe: &Recipe,
    budget: &ModelBudget,
    limits: &TextParseBudget,
) -> Result<String, ModelError> {
    let mut staging = ModelLedger::new(&ModelBudget {
        max_recipe_bytes: budget.max_recipe_bytes.min(limits.max_resolved_json_bytes),
        ..budget.clone()
    });
    let json = canonical::json_bounded(recipe, &mut staging)?;
    let document =
        canonical::parse_raw_unbilled(json.as_bytes(), &mut staging, ZeroSign::Normalize)?;
    let json_bytes = json.len();
    drop(json);
    staging.release_memory(json_bytes);
    render_and_check(document, &BTreeMap::new(), staging, 0, budget, limits)
}

/// Formats unresolved recipe JSON as canonical `bzi 1` text with typed overrides.
///
/// Declarations and scalar markers remain editable. Floating-point zero signs in
/// the template and typed overrides are retained. The result is checked using the
/// default template limits as well as the supplied model and text limits.
pub fn format_template_bzi(
    template_json: &str,
    overrides: &BTreeMap<String, ParamValue>,
    budget: &ModelBudget,
    limits: &TextParseBudget,
) -> Result<String, ModelError> {
    check_limit(
        template_json.len(),
        budget.max_recipe_bytes,
        "template JSON bytes",
    )?;
    let mut staging = ModelLedger::new(budget);
    staging.charge_memory(template_json.len())?;
    staging.charge_buffer(overrides.len(), size_of::<(String, ParamValue)>())?;
    let override_limit = TemplateBudget::default().max_override_bytes;
    let mut override_bytes = 0usize;
    for (name, value) in overrides {
        let len = match value {
            ParamValue::String(value) => value.len(),
            ParamValue::Bool(_) => 1,
            _ => 8,
        };
        override_bytes = override_bytes
            .checked_add(name.len())
            .and_then(|bytes| bytes.checked_add(len))
            .ok_or_else(overflow)?;
        check_limit(override_bytes, override_limit, "override bytes")?;
    }
    staging.charge_memory(override_bytes)?;
    let live_input_bytes = staging.usage().memory_bytes;
    let document =
        canonical::parse_raw_unbilled(template_json.as_bytes(), &mut staging, ZeroSign::Preserve)?;
    render_and_check(
        document,
        overrides,
        staging,
        live_input_bytes,
        budget,
        limits,
    )
}

fn render_and_check(
    mut document: Value,
    overrides: &BTreeMap<String, ParamValue>,
    mut staging: ModelLedger,
    live_input_bytes: usize,
    budget: &ModelBudget,
    limits: &TextParseBudget,
) -> Result<String, ModelError> {
    document.sort_all_objects();
    let root = object(&document)?;
    let byte_limit = limits
        .max_formatted_bytes
        .min(limits.max_source_bytes)
        .min(budget.max_recipe_bytes);
    let lowered_limit = limits.lowered_json_limit(budget);
    let mut counter = Writer::new(limits, byte_limit, lowered_limit, None);
    write_document(&mut counter, root, overrides, limits)?;
    let len = counter.len();
    staging.charge_memory(len)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|error| ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string()))?;
    write_document(
        &mut Writer::new(limits, byte_limit, lowered_limit, Some(&mut bytes)),
        root,
        overrides,
        limits,
    )?;
    drop(document);
    let source = String::from_utf8(bytes).map_err(|_| invalid("invalid canonical BZI UTF-8"))?;
    // Readback starts a new stage with the borrowed input and emitted source still live.
    let mut ledger = ModelLedger::new(budget);
    ledger.charge_memory(live_input_bytes)?;
    ledger.charge_memory(source.len())?;
    parse_with_ledger(
        &source,
        Overrides::Typed(&BTreeMap::new()),
        &mut ledger,
        limits,
        &TemplateBudget::default(),
        true,
    )
    .map_err(super::TextError::into_model_error)?;
    Ok(source)
}

fn write_document(
    writer: &mut Writer<'_>,
    root: &Map<String, Value>,
    overrides: &BTreeMap<String, ParamValue>,
    limits: &TextParseBudget,
) -> Result<(), ModelError> {
    if root.keys().any(|key| {
        !matches!(
            key.as_str(),
            "schema_version"
                | "name"
                | "params"
                | "textures"
                | "materials"
                | "defs"
                | "skeletons"
                | "roots"
                | "animations"
                | "motions"
        )
    }) {
        return Err(invalid("unknown recipe document field"));
    }
    writer.depth(1)?;
    writer.header()?;
    if let Some(name) = root.get("name") {
        writer.lowered_field("name", name)?;
        writer.token(b"name")?;
        writer.equals()?;
        writer.value(name, 1)?;
        writer.raw(b"\n")?;
    }
    if let Some(parameters) = root.get("params") {
        let parameters = object(parameters)?;
        writer.lowered_field("params", parameters)?;
        if parameters.is_empty() {
            writer.token(b"params")?;
            writer.raw(b" ")?;
            writer.record(parameters, None, 1)?;
            writer.raw(b"\n")?;
        } else {
            write_named(writer, parameters, b"param")?;
        }
    }
    for (name, value) in overrides {
        writer.token(b"override")?;
        writer.raw(b" ")?;
        writer.string(name)?;
        writer.equals()?;
        writer.override_value(value)?;
        writer.raw(b"\n")?;
    }
    for (collection, keyword) in [
        ("textures", b"texture".as_slice()),
        ("materials", b"material"),
        ("skeletons", b"skeleton"),
    ] {
        if let Some(records) = root.get(collection) {
            let records = object(records)?;
            if !records.is_empty() {
                writer.lowered_field(collection, records)?;
                write_named(writer, records, keyword)?;
            }
        }
    }
    if let Some(definitions) = root.get("defs") {
        let definitions = object(definitions)?;
        if !definitions.is_empty() {
            writer.lowered_field("defs", definitions)?;
        }
        for (name, definition) in definitions {
            check_limit(1, limits.max_pipe_stages, "definition pipe stages")?;
            let fields = object(definition)?;
            let op = fields
                .get("op")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("definition must have a literal op tag"))?;
            writer.string(name)?;
            writer.equals()?;
            writer.operation(op)?;
            writer.raw(b" ")?;
            writer.record(fields, Some("op"), 1)?;
            writer.raw(b"\n")?;
        }
    }
    for (collection, keyword) in [
        ("roots", b"root".as_slice()),
        ("animations", b"animation"),
        ("motions", b"motion"),
    ] {
        if let Some(records) = root.get(collection) {
            let records = records
                .as_array()
                .ok_or_else(|| invalid("expected a recipe array"))?;
            if !records.is_empty() {
                writer.lowered_field(collection, records)?;
            }
            for record in records {
                writer.token(keyword)?;
                writer.raw(b" ")?;
                writer.record(object(record)?, None, 1)?;
                writer.raw(b"\n")?;
            }
        }
    }
    Ok(())
}

fn write_named(
    writer: &mut Writer<'_>,
    values: &Map<String, Value>,
    keyword: &[u8],
) -> Result<(), ModelError> {
    for (name, value) in values {
        writer.token(keyword)?;
        writer.raw(b" ")?;
        writer.string(name)?;
        writer.raw(b" ")?;
        writer.record(object(value)?, None, 1)?;
        writer.raw(b"\n")?;
    }
    Ok(())
}

fn object(value: &Value) -> Result<&Map<String, Value>, ModelError> {
    value
        .as_object()
        .ok_or_else(|| invalid("expected a recipe record"))
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
