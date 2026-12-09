//! Bounded parsing, template resolution and formatting for the declarative `bzi 1` syntax.
//!
//! Text lowers to ordinary Recipe v1 JSON. Source spans apply to the original text;
//! historical revisions that retain only lowered JSON use template paths instead.

use std::collections::BTreeMap;
use std::io::{self, Write};

use serde::Serialize;
use serde_json::Value;

use super::params::Overrides;
use super::{ParamValue, Recipe, ResolvedRecipe, TemplateBudget, UpAxis};
use crate::budget::{ModelBudget, ModelLedger, overflow, product};
use crate::compile::{CompileOptions, CompiledModel};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::ExternalAssetResolver;

mod check;
mod conditioned_imports;
pub(crate) mod cst;
pub(super) mod decode;
mod fmt_doc;
mod fmt_print;
mod format;
mod lexer;
mod lower;
pub(crate) mod math;
mod modules;
mod override_patch;
mod parameters;
mod parser;
mod span;
mod sugar;
mod types;
mod units;

pub(super) use check::validate_frame_dependencies;
pub use check::{
    LoopIterValue, TextCheckReport, TextCheckStats, TextDiagnostic, TextDiagnosticSeverity,
    check_recipe_bzi, check_recipe_bzi_with_cli_params, check_recipe_graph,
};
pub use conditioned_imports::compile_recipe_with_conditioned_imports;
pub use fmt_print::{format_source_bzi, format_source_bzi_with_control};
pub use format::{format_recipe_bzi, format_recipe_bzi_with_ledger, format_template_bzi};
pub use modules::{
    BuiltinModuleResolver, FsModuleResolver, ModuleResolver, parse_recipe_bzi_with_modules,
    parse_recipe_bzi_with_modules_at,
};
pub use override_patch::{
    patch_bzi_overrides, patch_bzi_overrides_with_control, patch_bzi_overrides_with_ledger,
    patch_bzi_template_with_ledger,
};
pub(super) use parameters::material_slots::remap_material_slot;
pub use parameters::{
    BziParamDeclInfo, BziParamSummary, parse_bzi_cli_param_value, parse_bzi_param_bounds,
    parse_bzi_param_declarations, summarize_bzi_params,
};
pub use span::{
    ExpressionTokenSpan, PathSegment, TextError, TextOrigin, TextPosition, TextSourceMap, TextSpan,
};

/// Maximum iterations in a single authored static loop.
pub const MAX_LOOP_ITERATIONS: usize = 256;
/// Maximum total expanded iterations, including nested loops and empty bodies.
pub const MAX_TOTAL_LOOP_ITERATIONS: usize = 4_096;

/// Synchronous module source provider for the legacy control and check entry points.
pub trait SourceResolver {
    /// Canonical root-relative ID of the entry source, or `None` for an anonymous entry.
    /// Defaults to `main.bzi` for existing resolvers.
    fn entry_id(&self) -> Option<&str> {
        Some(modules::ROOT_ID)
    }

    /// Returns the UTF-8 source for a logical module, or `None` when unavailable.
    fn resolve(&self, logical_ref: &str) -> Result<Option<String>, ModelError>;
}

/// Module source provider for parsers that only need the embedded standard library.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullResolver;

impl SourceResolver for NullResolver {
    fn resolve(&self, _logical_ref: &str) -> Result<Option<String>, ModelError> {
        Ok(None)
    }
}

/// Input syntax identified by the first non-whitespace byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecipeFormat {
    /// Recipe v1 JSON.
    Json,
    /// Text requiring a `bzi 1` header after leading trivia.
    BziText,
}

/// Detects Recipe v1 source syntax after one optional BOM and ASCII whitespace.
pub fn detect_recipe_format(source: impl AsRef<[u8]>) -> RecipeFormat {
    if recipe_source_payload(source.as_ref()).starts_with(b"{") {
        RecipeFormat::Json
    } else {
        RecipeFormat::BziText
    }
}

/// Returns the payload after removing one optional BOM and leading ASCII whitespace.
/// Use the original source bytes when parsing BZI so byte diagnostics stay absolute.
pub fn recipe_source_payload(source: &[u8]) -> &[u8] {
    let source = source.strip_prefix(b"\xef\xbb\xbf").unwrap_or(source);
    source.trim_ascii_start()
}

/// Independent resource limits for BZI text and its JSON representations.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextParseBudget {
    /// Maximum UTF-8 bytes in the original source, including trivia and BOM.
    pub max_source_bytes: usize,
    /// Maximum lexical tokens in input or formatted output.
    pub max_tokens: usize,
    /// Maximum text nesting depth, capped at the v1 ceiling of 256.
    pub max_nesting_depth: usize,
    /// Maximum operations in a single definition's pipe chain.
    pub max_pipe_stages: usize,
    /// Maximum iterations in one static loop, capped at 256.
    pub max_loop_iterations: usize,
    /// Maximum total expanded iterations, capped at 4,096.
    pub max_total_loop_iterations: usize,
    /// Maximum compact bytes in the lowered, unresolved Recipe v1 JSON.
    pub max_lowered_json_bytes: usize,
    /// Maximum compact bytes after resolving template parameters.
    pub max_resolved_json_bytes: usize,
    /// Maximum bytes emitted by the formatter before delivery.
    pub max_formatted_bytes: usize,
    /// Maximum nested function, part, and assembly calls.
    pub max_call_depth: usize,
    /// Maximum total active part and assembly instantiations.
    pub max_part_instantiations: usize,
    /// Maximum total active pure function calls.
    pub max_fn_calls: usize,
    /// Maximum total natural and legacy expression evaluation steps.
    pub max_eval_steps: usize,
    /// Maximum number of retained check diagnostics.
    pub max_diagnostics: usize,
    /// Maximum UTF-8 length of an expanded definition name.
    pub max_def_name_bytes: usize,
}

impl TextParseBudget {
    /// Uses the model's recipe byte limit as the default for each text and JSON stage.
    pub fn for_model(budget: &ModelBudget) -> Self {
        Self {
            max_source_bytes: budget.max_recipe_bytes,
            max_tokens: 262_144,
            max_nesting_depth: 256,
            max_pipe_stages: 64,
            max_loop_iterations: MAX_LOOP_ITERATIONS,
            max_total_loop_iterations: MAX_TOTAL_LOOP_ITERATIONS,
            max_lowered_json_bytes: budget.max_recipe_bytes,
            max_resolved_json_bytes: budget.max_recipe_bytes,
            max_formatted_bytes: budget.max_recipe_bytes,
            max_call_depth: 16,
            max_part_instantiations: 512,
            max_fn_calls: 4_096,
            max_eval_steps: super::params::DEFAULT_MAX_EVAL_STEPS,
            max_diagnostics: 256,
            max_def_name_bytes: 512,
        }
    }

    fn lowered_json_limit(&self, budget: &ModelBudget) -> usize {
        self.max_lowered_json_bytes.min(budget.max_recipe_bytes)
    }
}

impl Default for TextParseBudget {
    fn default() -> Self {
        Self::for_model(&ModelBudget::default())
    }
}

/// A BZI document lowered to v1 JSON and resolved using the effective overrides.
#[derive(Debug)]
pub struct ParsedBziRecipe {
    /// Compact v1 JSON retaining parameters and template markers.
    /// Material slot markers use the authored palette from the BZI source.
    pub template_json: String,
    /// Merged embedded and caller-supplied overrides. Typed values retain their variants
    /// and float signs.
    pub param_overrides: BTreeMap<String, ParamValue>,
    /// Typed recipe and effective parameter values.
    pub resolved: ResolvedRecipe,
    /// Origin of each authored or expanded JSON value in the source.
    pub source_map: TextSourceMap,
}

impl ParsedBziRecipe {
    /// Compiles the resolved recipe and attaches BZI context to failures with known origins.
    /// Pass the original source to include line and column in the returned diagnostic.
    pub fn compile(
        &self,
        source: &str,
        budget: &ModelBudget,
        options: &CompileOptions,
        resolver: &mut dyn ExternalAssetResolver,
        control: CsgControl<'_>,
    ) -> Result<CompiledModel, TextError> {
        compile_recipe_with_conditioned_imports(
            &self.resolved.recipe,
            budget,
            options,
            resolver,
            control,
        )
        .map_err(|error| self.annotate_error(error).with_source(source))
    }

    /// Attaches the known source origin of a definition, placement, or material named by an error.
    pub fn annotate_error(&self, error: ModelError) -> TextError {
        let path = self.source_map.error_path(&error).or_else(|| {
            error
                .node
                .as_deref()
                .and_then(|name| span::placement_path(self.recipe(), name))
        });
        let path = path.unwrap_or_default();
        let span = self
            .source_map
            .face_error_span(self.recipe(), &path, &error);
        self.source_map
            .located_error_with_span(error, path, None, false, span)
    }

    /// Borrows the resolved recipe independently of its template metadata.
    pub fn recipe(&self) -> &Recipe {
        &self.resolved.recipe
    }
}

/// Parses and lowers BZI text, then resolves its parameters under the same resource ledger.
pub fn parse_recipe_bzi(
    source: &str,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi_with_params(source, &BTreeMap::new(), budget, limits, template_limits)
}

/// Lowers BZI text, merges typed caller overrides over embedded overrides by name,
/// and resolves the template once. Expression errors refer to the original source.
pub fn parse_recipe_bzi_with_params(
    source: &str,
    external_overrides: &BTreeMap<String, ParamValue>,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
) -> Result<ParsedBziRecipe, TextError> {
    parse_with_ledger(
        source,
        Overrides::Typed(external_overrides),
        &mut ModelLedger::new(budget),
        limits,
        template_limits,
        false,
    )
}

/// Parses BZI with cooperative cancellation and a synchronous module boundary.
pub fn parse_recipe_bzi_with_control(
    source: &str,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
    resolver: &dyn SourceResolver,
) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi_with_params_with_control(
        source,
        &BTreeMap::new(),
        budget,
        limits,
        template_limits,
        control,
        resolver,
    )
}

/// Parses BZI using typed overrides and cooperative cancellation.
pub fn parse_recipe_bzi_with_params_with_control(
    source: &str,
    external_overrides: &BTreeMap<String, ParamValue>,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
    resolver: &dyn SourceResolver,
) -> Result<ParsedBziRecipe, TextError> {
    parse_inner(
        source,
        Overrides::Typed(external_overrides),
        &mut ModelLedger::new(budget),
        limits,
        template_limits,
        control,
        resolver,
    )
}

/// Parses BZI using typed overrides, cooperative cancellation, and a shared ledger.
pub fn parse_recipe_bzi_with_params_and_ledger(
    source: &str,
    external_overrides: &BTreeMap<String, ParamValue>,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
    resolver: &dyn SourceResolver,
) -> Result<(ParsedBziRecipe, TextCheckStats), TextError> {
    let options = lower::Options::new(
        limits,
        template_limits,
        control,
        Overrides::Typed(external_overrides),
    );
    parse_with_resolver(source, ledger, options, resolver)
}

/// Re-expands a stored BZI source under its previously resolved axis when the
/// entry has no authored `up_axis` option. Uses the embedded modules.
pub fn replay_recipe_bzi_with_ledger(
    source: &str,
    external_overrides: &BTreeMap<String, ParamValue>,
    default_up_axis: UpAxis,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
) -> Result<(ParsedBziRecipe, TextCheckStats), TextError> {
    let options = lower::Options {
        limits,
        template_limits,
        control,
        external: Overrides::Typed(external_overrides),
        default_up_axis,
    };
    parse_with_resolver(source, ledger, options, &NullResolver)
}

fn parse_with_resolver(
    source: &str,
    ledger: &mut ModelLedger,
    options: lower::Options<'_>,
    resolver: &dyn SourceResolver,
) -> Result<(ParsedBziRecipe, TextCheckStats), TextError> {
    parse_inner_with_stats(
        source,
        ledger,
        options,
        false,
        resolver.entry_id(),
        &mut modules::LegacyResolver(resolver),
    )
    .map_err(|error| error.with_source(source))
}

/// Parses CLI-style `(name, value)` pairs against the BZI parameter declarations.
/// Values use the same syntax as [`ParamValue::parse_cli_value`]. Pass the part after
/// `=` verbatim, including for string parameters. Unknown and duplicate names are errors.
/// Caller values replace embedded overrides by name before any expressions are evaluated.
pub fn parse_recipe_bzi_with_raw_params(
    source: &str,
    raw_pairs: &[(String, String)],
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
) -> Result<ParsedBziRecipe, TextError> {
    parse_with_ledger(
        source,
        Overrides::Cli(raw_pairs),
        &mut ModelLedger::new(budget),
        limits,
        template_limits,
        false,
    )
}

/// Parses BZI using CLI text overrides and cooperative cancellation.
pub fn parse_recipe_bzi_with_raw_params_with_control(
    source: &str,
    raw_pairs: &[(String, String)],
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
    resolver: &dyn SourceResolver,
) -> Result<ParsedBziRecipe, TextError> {
    parse_inner(
        source,
        Overrides::Cli(raw_pairs),
        &mut ModelLedger::new(budget),
        limits,
        template_limits,
        control,
        resolver,
    )
}

pub(super) fn parse_with_ledger(
    source: &str,
    external: Overrides<'_>,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    source_already_charged: bool,
) -> Result<ParsedBziRecipe, TextError> {
    let options = lower::Options::new(limits, template_limits, CsgControl::default(), external);
    parse_inner_with_stats(
        source,
        ledger,
        options,
        source_already_charged,
        NullResolver.entry_id(),
        &mut modules::LegacyResolver(&NullResolver),
    )
    .map(|(parsed, _)| parsed)
    .map_err(|error| error.with_source(source))
}

fn parse_inner(
    source: &str,
    external: Overrides<'_>,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
    resolver: &dyn SourceResolver,
) -> Result<ParsedBziRecipe, TextError> {
    let options = lower::Options::new(limits, template_limits, control, external);
    parse_with_resolver(source, ledger, options, resolver).map(|(parsed, _)| parsed)
}

fn parse_inner_with_stats(
    source: &str,
    ledger: &mut ModelLedger,
    options: lower::Options<'_>,
    source_already_charged: bool,
    entry_id: Option<&str>,
    resolver: &mut dyn ModuleResolver,
) -> Result<(ParsedBziRecipe, TextCheckStats), TextError> {
    let lower::Options {
        limits,
        template_limits,
        control,
        ..
    } = options;
    charge_source(source, ledger, limits, control, source_already_charged)?;
    let before_syntax = ledger.usage().memory_bytes;
    let document = parser::parse_document(source, ledger, limits, control, false)?;
    let program = modules::Program::link(source, document, entry_id, resolver, ledger, options)?;
    let syntax_bytes = ledger.usage().memory_bytes - before_syntax;
    let mut lowered = lower::lower(&program, ledger, options, None)
        .map_err(|error| program.modules.locate_error(&program.source, error))?
        .expect("fail-fast lowering either succeeds or returns an error");
    let (sites, retained) = program.into_sites(ledger)?;
    lowered.source_map.modules = sites;
    ledger.release_memory(syntax_bytes - retained);
    let mut stats = lowered.stats;
    let parsed = finish(
        lowered,
        ledger,
        limits,
        template_limits,
        control,
        &mut stats,
    )?;
    stats.usage = ledger.usage();
    Ok((parsed, stats))
}

fn charge_source(
    source: &str,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    control: CsgControl<'_>,
    source_already_charged: bool,
) -> Result<(), TextError> {
    control.check()?;
    check_limit(
        source.len(),
        limits
            .max_source_bytes
            .min(ledger.budget().max_recipe_bytes),
        "BZI source bytes",
    )?;
    if !source_already_charged {
        ledger.charge_memory(source.len())?;
    }
    Ok(())
}

pub(super) struct TextResolveContext<'a> {
    pub(super) source_map: &'a TextSourceMap,
    pub(super) control: CsgControl<'a>,
    pub(super) steps: usize,
}

fn finish(
    lowered: lower::Lowered,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
    stats: &mut TextCheckStats,
) -> Result<ParsedBziRecipe, TextError> {
    let lower::Lowered {
        mut value,
        overrides,
        selected,
        source_map,
        material_slots,
        ..
    } = lowered;
    check_lowered_depth(&value, 0)?;
    if !material_slots.is_empty() {
        parameters::material_slots::remap_literal_material_slots(
            &mut value,
            super::params::ROOT,
            &material_slots,
            ledger,
            control,
        )?;
    }
    let template_json = write_json(&value, ledger, limits.lowered_json_limit(ledger.budget()))?;
    let mut template_limits = template_limits.clone();
    template_limits.max_expanded_bytes = template_limits
        .max_expanded_bytes
        .min(limits.max_resolved_json_bytes)
        .min(ledger.budget().max_recipe_bytes);
    template_limits.max_eval_steps = template_limits.max_eval_steps.min(limits.max_eval_steps);
    let resolved = super::params::resolve_text(
        value,
        selected,
        ledger,
        &template_limits,
        &material_slots,
        TextResolveContext {
            source_map: &source_map,
            control,
            steps: stats.eval_steps,
        },
    );
    let slot_bytes = material_slots.capacity() * size_of::<u32>();
    drop(material_slots);
    ledger.release_memory(slot_bytes);
    let (resolved, steps) = resolved?;
    check::validate_placement_symbols(&resolved.recipe, &source_map, ledger, control)?;
    stats.eval_steps = steps;
    Ok(ParsedBziRecipe {
        template_json,
        param_overrides: overrides,
        resolved,
        source_map,
    })
}

fn check_lowered_depth(value: &Value, depth: usize) -> Result<(), ModelError> {
    crate::builder::check_json_depth(depth)?;
    match value {
        Value::Object(record) => record
            .values()
            .try_for_each(|value| check_lowered_depth(value, depth + 1)),
        Value::Array(array) => array
            .iter()
            .try_for_each(|value| check_lowered_depth(value, depth + 1)),
        _ => Ok(()),
    }
}

fn write_json(value: &Value, ledger: &mut ModelLedger, limit: usize) -> Result<String, ModelError> {
    let mut writer = JsonBuffer {
        bytes: Vec::new(),
        ledger,
        limit,
    };
    serde_json::to_writer(&mut writer, value).map_err(json_error)?;
    Ok(String::from_utf8(writer.bytes).expect("JSON encoded as UTF-8"))
}

fn json_error(error: serde_json::Error) -> ModelError {
    let kind = if error.is_io() {
        ModelErrorKind::BudgetExceeded
    } else {
        ModelErrorKind::InvalidRecipe
    };
    ModelError::new(kind, error.to_string())
}

struct LoweredJsonBytes {
    len: usize,
    limit: usize,
}

impl LoweredJsonBytes {
    fn new(limit: usize) -> Self {
        Self { len: 0, limit }
    }

    fn add(&mut self, bytes: usize) -> Result<(), ModelError> {
        let len = self.len.checked_add(bytes).ok_or_else(overflow)?;
        check_limit(len, self.limit, "lowered JSON bytes")?;
        self.len = len;
        Ok(())
    }

    fn field(&mut self, key: &str, preceded: bool) -> Result<(), ModelError> {
        self.add(1 + usize::from(preceded))?;
        self.value(key)
    }

    fn value(&mut self, value: &(impl Serialize + ?Sized)) -> Result<(), ModelError> {
        serde_json::to_writer(self, value).map_err(json_error)
    }
}

impl Write for LoweredJsonBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.add(bytes.len()).map_err(io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct JsonBuffer<'a> {
    bytes: Vec<u8>,
    ledger: &'a mut ModelLedger,
    limit: usize,
}

impl Write for JsonBuffer<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let count = self
            .bytes
            .len()
            .checked_add(data.len())
            .ok_or_else(overflow)
            .map_err(io::Error::other)?;
        check_limit(count, self.limit, "lowered JSON bytes").map_err(io::Error::other)?;
        reserve_vec(&mut self.bytes, data.len(), self.ledger).map_err(io::Error::other)?;
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn check_limit(count: usize, max: usize, resource: &str) -> Result<(), ModelError> {
    if count > max {
        Err(ModelError::new(
            ModelErrorKind::BudgetExceeded,
            format!("{resource}: {count} exceeds limit {max}"),
        ))
    } else {
        Ok(())
    }
}

fn charge_map_entry<K, V>(ledger: &mut ModelLedger) -> Result<(), ModelError> {
    // A sparse B-tree may allocate a new node even for one key. This also
    // covers the internal child links and alignment of small maps.
    ledger.charge_buffer(12, size_of::<(K, V, usize)>())
}

fn push<T>(vector: &mut Vec<T>, value: T, ledger: &mut ModelLedger) -> Result<(), ModelError> {
    reserve_vec(vector, 1, ledger)?;
    vector.push(value);
    Ok(())
}

fn reserve_vec<T>(
    vector: &mut Vec<T>,
    additional: usize,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    let needed = growth(vector.len(), vector.capacity(), additional)?;
    if needed > vector.capacity() {
        ledger.charge_memory(product(needed, size_of::<T>())?)?;
        let old = vector.capacity();
        vector
            .try_reserve_exact(needed - vector.len())
            .map_err(|_| overflow())?;
        ledger.release_memory(product(old, size_of::<T>())?);
    }
    Ok(())
}

fn reserve(
    text: &mut String,
    additional: usize,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    let needed = growth(text.len(), text.capacity(), additional)?;
    if needed > text.capacity() {
        ledger.charge_memory(needed)?;
        let old = text.capacity();
        text.try_reserve_exact(needed - text.len())
            .map_err(|_| overflow())?;
        ledger.release_memory(old);
    }
    Ok(())
}

fn growth(length: usize, capacity: usize, additional: usize) -> Result<usize, ModelError> {
    let needed = length.checked_add(additional).ok_or_else(overflow)?;
    Ok(if needed <= capacity {
        capacity
    } else {
        needed.max(capacity.saturating_mul(2))
    })
}
