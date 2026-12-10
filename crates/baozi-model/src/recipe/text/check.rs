use std::collections::BTreeMap;

use serde::Serialize;

use super::*;
use crate::budget::ModelUsage;

mod graph;
mod static_analysis;

pub(super) use graph::refine_mesh_error;
pub(in crate::recipe) use graph::validate_frame_dependencies;
pub(super) use graph::validate_placement_symbols;
pub(super) use static_analysis::{analyze, boundary_type, statement_span};

/// Checks structural references in a resolved recipe without evaluating geometry or loading assets.
pub fn check_recipe_graph(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<TextDiagnostic>, ModelError> {
    graph::validate_graph(recipe, ledger, control)?;
    graph::validate_mesh_card_placements(recipe, None, ledger, control)
        .map_err(TextError::into_model_error)?;
    Ok(Vec::new())
}

/// One active iteration in the authored integer domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum LoopIterValue {
    /// Signed loop index.
    Signed(i64),
    /// Unsigned loop index.
    Unsigned(u64),
}

impl std::fmt::Display for LoopIterValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Signed(value) => value.fmt(formatter),
            Self::Unsigned(value) => value.fmt(formatter),
        }
    }
}

impl LoopIterValue {
    pub(super) fn legacy(self) -> u64 {
        match self {
            Self::Signed(value) => value as u64,
            Self::Unsigned(value) => value,
        }
    }
}

/// Diagnostic severity in increasing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum TextDiagnosticSeverity {
    /// Non-blocking guidance.
    Info,
    /// Potentially unintended but legal behavior.
    Warning,
    /// Invalid source or active expansion.
    Error,
}

/// A diagnostic against the original source and, when relevant, its expansion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDiagnostic {
    /// Stable diagnostic identifier.
    pub code: &'static str,
    /// Whether the diagnostic prevents a valid expansion.
    pub severity: TextDiagnosticSeverity,
    /// Human-readable explanation.
    pub message: String,
    /// Half-open byte range in the entry source, when attributable there.
    pub span: Option<TextSpan>,
    /// Entry source line and column. Imported locations appear in the message.
    pub location: Option<TextPosition>,
    /// Active loop names and values, outermost to innermost.
    pub loop_iterations: Vec<(String, LoopIterValue)>,
    /// Optional guidance for making a correction.
    pub hint: Option<String>,
}

/// Counters for the active expansion and its cumulative resource ledger.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TextCheckStats {
    /// Count of active loop iterations.
    pub loop_iterations: usize,
    /// Count of active part and assembly instantiations.
    pub part_instantiations: usize,
    /// Count of active user-defined pure function calls.
    pub fn_calls: usize,
    /// Cumulative natural and legacy expression evaluation steps.
    pub eval_steps: usize,
    /// Shared model resource accounting at the end of the check.
    pub usage: ModelUsage,
}

/// Result of source analysis followed by active-path graph validation.
#[derive(Debug, Default)]
pub struct TextCheckReport {
    /// Ordered retained diagnostics.
    pub diagnostics: Vec<TextDiagnostic>,
    /// Number of diagnostics beyond the retention limit.
    pub dropped_diagnostics: usize,
    /// Highest severity among dropped diagnostics, including with a zero limit.
    pub max_dropped_severity: Option<TextDiagnosticSeverity>,
    /// Canonical resolved recipe digest, only available after a successful check.
    pub lowered_digest: Option<String>,
    /// Resource and expansion counters.
    pub stats: TextCheckStats,
}

impl TextCheckReport {
    /// Returns `true` when neither retained nor dropped diagnostics contain an error.
    pub fn passed(&self) -> bool {
        !self
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == TextDiagnosticSeverity::Error)
            && self.max_dropped_severity != Some(TextDiagnosticSeverity::Error)
    }
}

/// Checks BZI without compiling geometry or resolving external assets.
pub fn check_recipe_bzi(
    source: &str,
    overrides: &BTreeMap<String, ParamValue>,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
    resolver: &dyn SourceResolver,
) -> TextCheckReport {
    check(
        source,
        Overrides::Typed(overrides),
        budget,
        limits,
        template_limits,
        control,
        resolver,
    )
}

/// Checks BZI using CLI strings interpreted against the hoisted declarations.
pub fn check_recipe_bzi_with_cli_params(
    source: &str,
    overrides: &[(String, String)],
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
    resolver: &dyn SourceResolver,
) -> TextCheckReport {
    check(
        source,
        Overrides::Cli(overrides),
        budget,
        limits,
        template_limits,
        control,
        resolver,
    )
}

fn check(
    source: &str,
    external: Overrides<'_>,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
    resolver: &dyn SourceResolver,
) -> TextCheckReport {
    let mut ledger = ModelLedger::new(budget);
    let mut diagnostics = Diagnostics::new(source, limits.max_diagnostics);
    let mut stats = TextCheckStats::default();
    let checked = (|| {
        charge_source(source, &mut ledger, limits, control, false)?;
        let before_syntax = ledger.usage().memory_bytes;
        let mut document = parser::parse_document(source, &mut ledger, limits, control, true)?;
        diagnostics.line_offsets = std::mem::take(&mut document.line_offsets);
        diagnostics.continuation_offsets = std::mem::take(&mut document.continuation_offsets);
        let line_bytes = (diagnostics.line_offsets.capacity()
            + diagnostics.continuation_offsets.capacity())
            * size_of::<usize>();
        for error in std::mem::take(&mut document.errors) {
            diagnostics.error(error, &mut ledger)?;
        }
        let options = lower::Options::new(limits, template_limits, control, external);
        let program = modules::Program::link(
            source,
            document,
            resolver.entry_id(),
            &mut modules::LegacyResolver(resolver),
            &mut ledger,
            options,
        )?;
        let syntax_bytes = ledger.usage().memory_bytes - before_syntax;
        let lowered = lower::lower(&program, &mut ledger, options, Some(&mut diagnostics));
        let module_location_bytes = diagnostics
            .report
            .diagnostics
            .iter_mut()
            .filter_map(|item| {
                let (id, _, position) = program
                    .modules
                    .source_location(&program.source, item.span?)?;
                let message = module_message(id, position, &item.message);
                let extra_bytes = message.len() - item.message.len();
                item.message = message;
                item.span = None;
                item.location = None;
                Some(extra_bytes)
            })
            .sum();
        ledger.charge_memory(module_location_bytes)?;
        let lowered =
            lowered.map_err(|error| program.modules.locate_error(&program.source, error))?;
        let Some(mut lowered) = lowered else {
            ledger.release_memory(syntax_bytes - line_bytes);
            return Ok(None);
        };
        let (sites, retained) = program.into_sites(&mut ledger)?;
        lowered.source_map.modules = sites;
        ledger.release_memory(syntax_bytes - line_bytes - retained);
        stats = lowered.stats;
        let parsed = finish(
            lowered,
            &mut ledger,
            limits,
            template_limits,
            control,
            &mut stats,
        )?;
        graph::validate_graph(parsed.recipe(), &mut ledger, control)
            .map_err(|error| parsed.annotate_error(error))?;
        control.check()?;
        let canonical = parsed.recipe().canonical_json_with_ledger(&mut ledger)?;
        Ok(Some(crate::recipe::canonical::sha256_hex(
            canonical.as_bytes(),
        )))
    })();
    match checked {
        Ok(digest) => diagnostics.report.lowered_digest = digest,
        Err(error) => {
            let severity = TextDiagnosticSeverity::Error;
            if diagnostics.error(error, &mut ledger).is_err() {
                diagnostics.drop_diagnostic(severity);
            }
        }
    }
    stats.usage = ledger.usage();
    diagnostics.report.stats = stats;
    diagnostics.report
}

pub(super) struct Diagnostics<'a> {
    source: &'a str,
    line_offsets: Vec<usize>,
    continuation_offsets: Vec<usize>,
    limit: usize,
    report: TextCheckReport,
    fail_fast: bool,
    expression_types: BTreeMap<(usize, usize), types::Ty>,
}

impl<'a> Diagnostics<'a> {
    fn new(source: &'a str, limit: usize) -> Self {
        Self {
            source,
            line_offsets: Vec::new(),
            continuation_offsets: Vec::new(),
            limit,
            report: TextCheckReport::default(),
            fail_fast: false,
            expression_types: BTreeMap::new(),
        }
    }

    pub(super) fn fail_fast(source: &'a str) -> Self {
        Self {
            fail_fast: true,
            ..Self::new(source, 0)
        }
    }

    pub(super) fn has_error(&self) -> bool {
        self.report.max_dropped_severity == Some(TextDiagnosticSeverity::Error)
            || self
                .report
                .diagnostics
                .iter()
                .any(|item| item.severity == TextDiagnosticSeverity::Error)
    }

    pub(super) fn remember_expression_type(
        &mut self,
        span: TextSpan,
        ty: &types::Ty,
        ledger: &mut ModelLedger,
    ) -> Result<(), TextError> {
        ty.charge_storage(ledger)?;
        charge_map_entry::<(usize, usize), types::Ty>(ledger)?;
        self.expression_types
            .insert((span.start, span.end), ty.clone());
        Ok(())
    }

    pub(super) fn take_expression_types(&mut self) -> BTreeMap<(usize, usize), types::Ty> {
        std::mem::take(&mut self.expression_types)
    }

    pub(super) fn emit(
        &mut self,
        code: &'static str,
        severity: TextDiagnosticSeverity,
        span: TextSpan,
        message: impl Into<String>,
        hint: Option<String>,
        ledger: &mut ModelLedger,
    ) -> Result<(), TextError> {
        if self.fail_fast {
            if severity == TextDiagnosticSeverity::Error {
                return Err(TextError::coded(code, span, message));
            }
            return Ok(());
        }
        if self.report.diagnostics.len() == self.limit {
            self.drop_diagnostic(severity);
            return Ok(());
        }
        let message = message.into();
        ledger.charge_memory(
            message
                .len()
                .saturating_add(hint.as_ref().map_or(0, String::len)),
        )?;
        let location = self.location(span);
        push(
            &mut self.report.diagnostics,
            TextDiagnostic {
                code,
                severity,
                message,
                span: Some(span),
                location,
                loop_iterations: Vec::new(),
                hint,
            },
            ledger,
        )?;
        Ok(())
    }

    pub(super) fn error(
        &mut self,
        error: TextError,
        ledger: &mut ModelLedger,
    ) -> Result<(), TextError> {
        if self.fail_fast {
            return Err(error);
        }
        let severity = TextDiagnosticSeverity::Error;
        if self.report.diagnostics.len() == self.limit {
            self.drop_diagnostic(severity);
            return Ok(());
        }
        let details = error.details.unwrap_or_default();
        let code = details.code.unwrap_or(match error.error.kind {
            ModelErrorKind::BudgetExceeded => "bzi.budget_exceeded",
            ModelErrorKind::Cancelled => "bzi.cancelled",
            ModelErrorKind::DeadlineExceeded => "bzi.deadline_exceeded",
            ModelErrorKind::UnsupportedSchemaVersion => "bzi.unsupported_schema_version",
            ModelErrorKind::DuplicateName => "bzi.duplicate_name",
            _ if error.error.message.contains("reserved keyword") => "bzi.reserved_keyword",
            _ if error.error.message.contains("division by zero") => "bzi.math_domain_error",
            _ => "bzi.invalid_recipe",
        });
        let (message, span, location) = if let Some(module) = &details.module {
            let message = module_message(module, error.position, &error.error.message);
            ledger.charge_memory(message.len() - error.error.message.len())?;
            (message, None, None)
        } else {
            let location = error
                .position
                .or_else(|| error.span.and_then(|span| self.location(span)));
            (error.error.message, error.span, location)
        };
        let hint = if let Some(hint) = details.hint {
            ledger.charge_memory(hint.len())?;
            Some(hint.to_owned())
        } else {
            None
        };
        push(
            &mut self.report.diagnostics,
            TextDiagnostic {
                code,
                severity,
                message,
                span,
                location,
                loop_iterations: details.iteration_context,
                hint,
            },
            ledger,
        )?;
        Ok(())
    }

    fn drop_diagnostic(&mut self, severity: TextDiagnosticSeverity) {
        self.report.dropped_diagnostics += 1;
        self.report.max_dropped_severity = self.report.max_dropped_severity.max(Some(severity));
    }

    fn location(&self, span: TextSpan) -> Option<TextPosition> {
        cst::position(
            self.source,
            span.start,
            &self.line_offsets,
            &self.continuation_offsets,
        )
    }
}

fn module_message(id: &str, position: Option<TextPosition>, message: &str) -> String {
    if let Some(TextPosition { line, column }) = position {
        format!("{id}:{line}:{column}: {message}")
    } else {
        format!("{id}: {message}")
    }
}
