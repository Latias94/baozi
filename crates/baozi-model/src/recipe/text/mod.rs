//! Bounded parsing, template resolution and formatting for the declarative `bzi 1` syntax.
//!
//! Text lowers to ordinary Recipe v1 JSON. Source spans apply to the original text;
//! historical revisions that retain only lowered JSON use template paths instead.

use std::collections::BTreeMap;
use std::io::{self, Write};

use serde::Serialize;
use serde_json::Value;

use super::params::Overrides;
use super::{ParamValue, Recipe, ResolvedRecipe, TemplateBudget};
use crate::budget::{ModelBudget, ModelLedger, overflow, product};
use crate::compile::{CompileOptions, CompiledModel, compile_recipe};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::ExternalAssetResolver;

pub(super) mod decode;
mod format;
mod lexer;
mod lower;
pub(crate) mod math;
mod parser;
mod rules;
mod span;
mod units;

pub use format::{format_recipe_bzi, format_template_bzi};
pub use span::{
    ExpressionTokenSpan, PathSegment, TextError, TextOrigin, TextPosition, TextSourceMap, TextSpan,
};

/// Maximum iterations in a single authored static loop.
pub const MAX_LOOP_ITERATIONS: usize = 256;
/// Maximum total expanded iterations, including nested loops and empty bodies.
pub const MAX_TOTAL_LOOP_ITERATIONS: usize = 4_096;

/// Input syntax identified by the first non-whitespace byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        compile_recipe(&self.resolved.recipe, budget, options, resolver, control)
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
        self.source_map
            .located_error(error, path.unwrap_or_default(), None, false)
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

pub(super) fn parse_with_ledger(
    source: &str,
    external: Overrides<'_>,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    source_already_charged: bool,
) -> Result<ParsedBziRecipe, TextError> {
    parse_inner(
        source,
        external,
        ledger,
        limits,
        template_limits,
        source_already_charged,
    )
    .map_err(|error| error.with_source(source))
}

fn parse_inner(
    source: &str,
    external: Overrides<'_>,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    source_already_charged: bool,
) -> Result<ParsedBziRecipe, TextError> {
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
    let before_syntax = ledger.usage().memory_bytes;
    let tokens = lexer::lex(source, ledger, limits)?;
    let statements = parser::parse(source, &tokens, ledger, limits)?;
    let syntax_bytes = ledger.usage().memory_bytes - before_syntax;
    let lower::Lowered {
        value,
        mut overrides,
        source_map,
        json_bytes,
    } = lower::lower(source, &tokens, &statements, ledger, limits)?;
    drop((statements, tokens));
    ledger.release_memory(syntax_bytes);
    check_lowered_depth(&value, 0)?;
    let template_json = write_json(&value, ledger, json_bytes)?;
    debug_assert_eq!(template_json.len(), json_bytes);
    let mut template_limits = template_limits.clone();
    template_limits.max_expanded_bytes = template_limits
        .max_expanded_bytes
        .min(limits.max_resolved_json_bytes)
        .min(ledger.budget().max_recipe_bytes);
    let resolved = super::params::resolve_text(
        value,
        &mut overrides,
        external,
        ledger,
        &template_limits,
        &source_map,
    )?;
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
