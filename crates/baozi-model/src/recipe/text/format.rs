use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{
    NullResolver, TextError, TextParseBudget, check_limit, lower, modules, parse_inner_with_stats,
};
use crate::budget::{ModelBudget, ModelLedger, overflow};
use crate::csg::CsgControl;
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
    let mut staging = ModelLedger::new(budget);
    let json = canonical::json_bounded(recipe, &mut staging, limits.max_resolved_json_bytes)?;
    let document =
        canonical::parse_raw_unbilled(json.as_bytes(), &mut staging, ZeroSign::Normalize, true)?;
    let json_bytes = json.len();
    drop(json);
    staging.release_memory(json_bytes);
    render_and_check(document, &BTreeMap::new(), &mut staging, 0, budget, limits)
}

/// Formats and validates resolved BZI with the caller's cumulative model ledger.
/// Temporary JSON and readback storage is released, and the emitted text remains charged.
pub fn format_recipe_bzi_with_ledger(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
) -> Result<String, TextError> {
    control.check()?;
    let before = ledger.usage().memory_bytes;
    let result = (|| {
        let json = canonical::json_bounded(recipe, ledger, limits.max_resolved_json_bytes)?;
        // Charge structural nodes during BZI readback, where they are lowered.
        let document =
            canonical::parse_raw_unbilled(json.as_bytes(), ledger, ZeroSign::Normalize, false)?;
        let json_bytes = json.len();
        drop(json);
        ledger.release_memory(json_bytes);
        let source = render(document, &BTreeMap::new(), ledger, limits, control)?;
        ledger.release_memory(ledger.usage().memory_bytes - before - source.len());
        validate_formatted(&source, ledger, limits, template_limits, control)?;
        Ok(source)
    })();
    let retained = result.as_ref().map_or(0, String::len);
    ledger.release_memory(ledger.usage().memory_bytes - before - retained);
    result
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
    let document = canonical::parse_raw_unbilled(
        template_json.as_bytes(),
        &mut staging,
        ZeroSign::Preserve,
        true,
    )?;
    render_and_check(
        document,
        overrides,
        &mut staging,
        live_input_bytes,
        budget,
        limits,
    )
}

fn render_and_check(
    document: Value,
    overrides: &BTreeMap<String, ParamValue>,
    staging: &mut ModelLedger,
    live_input_bytes: usize,
    budget: &ModelBudget,
    limits: &TextParseBudget,
) -> Result<String, ModelError> {
    let control = CsgControl::default();
    let source = render(document, overrides, staging, limits, control)?;
    // Readback starts a new stage with the borrowed input and emitted source still live.
    let mut ledger = ModelLedger::new(budget);
    ledger.charge_memory(live_input_bytes)?;
    ledger.charge_memory(source.len())?;
    validate_formatted(
        &source,
        &mut ledger,
        limits,
        &TemplateBudget::default(),
        control,
    )
    .map_err(TextError::into_model_error)?;
    Ok(source)
}

fn render(
    mut document: Value,
    overrides: &BTreeMap<String, ParamValue>,
    staging: &mut ModelLedger,
    limits: &TextParseBudget,
    control: CsgControl<'_>,
) -> Result<String, ModelError> {
    control.check()?;
    document.sort_all_objects();
    let budget = staging.budget();
    let root = object(&document)?;
    let byte_limit = limits
        .max_formatted_bytes
        .min(limits.max_source_bytes)
        .min(budget.max_recipe_bytes);
    let lowered_limit = limits.lowered_json_limit(budget);
    let mut counter = Writer::new(limits, byte_limit, lowered_limit, None);
    write_document(&mut counter, root, overrides, limits, control)?;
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
        control,
    )?;
    String::from_utf8(bytes).map_err(|_| invalid("invalid canonical BZI UTF-8"))
}

fn validate_formatted(
    source: &str,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
) -> Result<(), TextError> {
    let overrides = BTreeMap::new();
    let options = lower::Options::new(
        limits,
        template_limits,
        control,
        Overrides::Typed(&overrides),
    );
    parse_inner_with_stats(
        source,
        ledger,
        options,
        true,
        Some(modules::ROOT_ID),
        &mut modules::LegacyResolver(&NullResolver),
    )
    .map_err(|error| error.with_source(source))?;
    Ok(())
}

fn write_document(
    writer: &mut Writer<'_>,
    root: &Map<String, Value>,
    overrides: &BTreeMap<String, ParamValue>,
    limits: &TextParseBudget,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if root.keys().any(|key| {
        !matches!(
            key.as_str(),
            "schema_version"
                | "up_axis"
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
    // Recipe v1 omits its +Y default, while BZI interprets omission as +Z.
    let (axis, spelling) = match root.get("up_axis").map_or(Some("pos_y"), Value::as_str) {
        Some("pos_y" | "y") => (b"Y", "pos_y"),
        Some("pos_z" | "z") => (b"Z", "pos_z"),
        _ => return Err(invalid("up_axis must be pos_y or pos_z")),
    };
    writer.lowered_field("up_axis", &spelling)?;
    writer.token(b"option")?;
    writer.raw(b" ")?;
    writer.token(b"up_axis")?;
    writer.equals()?;
    writer.token(b"+")?;
    writer.token(axis)?;
    writer.raw(b"\n")?;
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
            write_named(writer, parameters, b"param", control)?;
        }
    }
    for (name, value) in overrides {
        control.check()?;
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
                write_named(writer, records, keyword, control)?;
            }
        }
    }
    if let Some(definitions) = root.get("defs") {
        let definitions = object(definitions)?;
        if !definitions.is_empty() {
            writer.lowered_field("defs", definitions)?;
        }
        for (name, definition) in definitions {
            control.check()?;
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
                control.check()?;
                let fields = object(record)?;
                let is_link = collection == "roots"
                    && ["rigid_body", "joint", "collision"]
                        .iter()
                        .any(|key| fields.get(*key).is_some_and(|value| !value.is_null()));
                writer.token(if is_link { b"place" } else { keyword })?;
                writer.raw(b" ")?;
                writer.record(fields, None, 1)?;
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
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    for (name, value) in values {
        control.check()?;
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
