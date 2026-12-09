use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::recipe::text::lexer::{Kind, Token};
use crate::recipe::text::modules::{Export, Namespaces, Program};
use crate::recipe::text::parser::{
    Callable, CallableKind, Field, Form, Item, Key, Repeat, RepeatInput, Statement, TypeExpr,
    TypeForm, Value,
};
use crate::recipe::text::sugar::is_agnostic_axis;
use crate::recipe::text::types::{
    Dim, Ty, TypeError, is_builtin, type_binary, type_builtin, type_unary,
};
use crate::recipe::text::{
    TextError, TextParseBudget, TextSpan, charge_map_entry, check_limit, push, units,
};

use super::{Diagnostics, TextDiagnosticSeverity as Severity};

mod assemblies;
mod bindings;
mod constants;
mod definitions;
mod expressions;
mod frames;
mod geometry;
mod record_splices;
mod records;
mod slots;
mod statements;

#[cfg(test)]
mod tests;

pub(in crate::recipe::text) use bindings::item_span as statement_span;
use bindings::{Binding, Role, Signature};
use constants::Constant;

type Fact = Option<Symbol>;

#[derive(Clone)]
struct Symbol {
    ty: Ty,
    constant: Option<Constant>,
    inexact_integer: bool,
    collapsed_zero_vector: bool,
    dimensional_divisor: bool,
}

impl Symbol {
    fn of(ty: Ty) -> Fact {
        Self::constant(ty, None)
    }

    fn constant(ty: Ty, constant: Option<Constant>) -> Fact {
        Some(Self {
            ty,
            constant,
            inexact_integer: constant.is_some_and(Constant::inexact_integer),
            collapsed_zero_vector: false,
            dimensional_divisor: false,
        })
    }
}

struct Analyzer<'ast, 'run, 'report, 'diagnostic> {
    source: &'ast str,
    modules: &'ast Namespaces,
    file: usize,
    agnostic_axis: bool,
    parameters: &'run BTreeMap<String, Ty>,
    limits: &'run TextParseBudget,
    ledger: &'run mut ModelLedger,
    control: CsgControl<'run>,
    out: &'report mut Diagnostics<'diagnostic>,
    scopes: Vec<BTreeMap<&'ast str, Binding>>,
    globals: BTreeMap<(&'ast str, Role), Binding>,
    declared_parameters: BTreeMap<&'ast str, Binding>,
    signatures: Vec<Signature<'ast>>,
    callable_ids: BTreeMap<(usize, &'ast str), usize>,
    exports: BTreeMap<usize, BTreeMap<&'ast str, Binding>>,
    caller: Option<usize>,
    has_roots: bool,
    depth: usize,
    natural_depth: usize,
    definitions: definitions::Definitions<'ast>,
}

pub(in crate::recipe::text) fn analyze(
    program: &Program<'_>,
    parameters: &BTreeMap<String, Ty>,
    limits: &TextParseBudget,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    out: &mut Diagnostics<'_>,
) -> Result<(), TextError> {
    let mut analysis = Analyzer {
        source: &program.source,
        modules: &program.modules,
        file: 0,
        agnostic_axis: false,
        parameters,
        limits,
        ledger,
        control,
        out,
        scopes: Vec::new(),
        globals: BTreeMap::new(),
        declared_parameters: BTreeMap::new(),
        signatures: Vec::new(),
        callable_ids: BTreeMap::new(),
        exports: BTreeMap::new(),
        caller: None,
        has_roots: false,
        depth: 0,
        natural_depth: 0,
        definitions: definitions::Definitions::default(),
    };
    analysis.tick(TextSpan::new(0, 0))?;
    let statements = &program.document.statements;
    analysis.collect(statements)?;
    for (file, unit) in program.modules.units(statements) {
        analysis.file = file;
        analysis.agnostic_axis = file != 0 && unit.iter().any(|item| {
            matches!(item, Item::Entry(Statement::UpAxis(value)) if is_agnostic_axis(value, analysis.source))
        });
        analysis.open_scope()?;
        analysis.statements(unit)?;
        if file == 0 {
            analysis.close_scope(true)?;
        } else {
            charge_map_entry::<usize, BTreeMap<&str, Binding>>(analysis.ledger)?;
            analysis
                .exports
                .insert(file, analysis.scopes.pop().expect("module scope"));
        }
    }
    analysis.cycles()?;
    analysis.definition_cycles()?;
    analysis.finish()
}

pub(in crate::recipe::text) fn boundary_type(source: &str, ty: &TypeExpr) -> Result<Ty, TextError> {
    match &ty.kind {
        TypeForm::Dimension(dim) => Ok(Ty::Number(*dim)),
        TypeForm::Named(token) => match token.text(source) {
            "int" => Ok(Ty::Int),
            "uint" => Ok(Ty::Uint),
            "bool" => Ok(Ty::Bool),
            "string" => Ok(Ty::String),
            "shape" => Ok(Ty::Shape),
            "material" => Ok(Ty::Material),
            "profile" => Ok(Ty::Profile),
            "path" => Ok(Ty::Path),
            "frame" => Ok(Ty::Frame),
            name => Dim::named(name)
                .map(Ty::Number)
                .ok_or_else(|| TextError::invalid(ty.span, "unknown boundary type")),
        },
        TypeForm::Array(element, length) => Ok(Ty::Array(
            Box::new(boundary_type(source, element)?),
            *length,
        )),
        TypeForm::Record(fields) => {
            let mut types = BTreeMap::new();
            for (name, field) in fields {
                let key = name.text(source);
                if types
                    .insert(key.to_owned(), boundary_type(source, field)?)
                    .is_some()
                {
                    return Err(TextError::coded(
                        "bzi.duplicate_field",
                        name.span,
                        format!("duplicate record field `{key}`"),
                    ));
                }
            }
            Ok(Ty::Record(types))
        }
    }
}

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    fn tick(&mut self, span: TextSpan) -> Result<(), TextError> {
        self.control
            .check()
            .map_err(|error| TextError::at(error, span))?;
        self.ledger
            .charge_work(1)
            .map_err(|error| TextError::at(error, span))
    }

    fn nested<T>(
        &mut self,
        span: TextSpan,
        visit: impl FnOnce(&mut Self) -> Result<T, TextError>,
    ) -> Result<T, TextError> {
        self.tick(span)?;
        self.depth += 1;
        let result = check_limit(
            self.depth,
            self.limits.max_nesting_depth.min(256),
            "symbolic expression depth",
        )
        .map_err(|error| TextError::at(error, span))
        .and_then(|()| visit(self));
        self.depth -= 1;
        result
    }

    fn error(
        &mut self,
        code: &'static str,
        span: TextSpan,
        message: impl Into<String>,
    ) -> Result<(), TextError> {
        self.out
            .emit(code, Severity::Error, span, message, None, self.ledger)
    }

    fn lint(
        &mut self,
        code: &'static str,
        severity: Severity,
        span: TextSpan,
        message: &'static str,
        hint: Option<&'static str>,
    ) -> Result<(), TextError> {
        if let Some(hint) = hint {
            self.ledger.charge_memory(hint.len())?;
        }
        self.out.emit(
            code,
            severity,
            span,
            message,
            hint.map(str::to_owned),
            self.ledger,
        )
    }

    fn type_result(
        &mut self,
        result: Result<Ty, TypeError>,
        span: TextSpan,
    ) -> Result<Fact, TextError> {
        match result {
            Ok(ty) => Ok(Symbol::of(ty)),
            Err(error) => {
                self.error(error.code, span, error.message)?;
                Ok(None)
            }
        }
    }

    fn charge_ty(&mut self, ty: &Ty) -> Result<(), TextError> {
        Ok(ty.charge_storage(self.ledger)?)
    }

    fn annotation(&mut self, expr: &TypeExpr) -> Result<Option<Ty>, TextError> {
        match boundary_type(self.source, expr) {
            Ok(ty) => {
                self.charge_ty(&ty)?;
                if self.in_fn() && ty.contains_shape() {
                    self.error(
                        "bzi.impure_fn",
                        expr.span,
                        "pure functions cannot use shape types",
                    )?;
                }
                Ok(Some(ty))
            }
            Err(error) => {
                self.out.emit(
                    error
                        .details
                        .as_ref()
                        .and_then(|details| details.code)
                        .unwrap_or("bzi.unknown_type"),
                    Severity::Error,
                    error.span.unwrap_or(expr.span),
                    error.error.message,
                    None,
                    self.ledger,
                )?;
                Ok(None)
            }
        }
    }

    fn require(&mut self, expected: &Ty, fact: &Fact, span: TextSpan) -> Result<(), TextError> {
        if let Some(actual) = fact
            && !expected.accepts(&actual.ty)
        {
            if actual.collapsed_zero_vector
                && let (Ty::Array(element, length), Ty::Array(_, actual_length)) =
                    (expected, &actual.ty)
                && **element == Ty::Number(Dim::LENGTH)
                && (length.is_none() || length == actual_length)
            {
                return self.out.emit(
                    "bzi.type_mismatch",
                    Severity::Error,
                    span,
                    format!("expected {expected}, found {}", actual.ty),
                    Some("Bare zero literals in this binding became unitless. Add length units such as `[0mm, 0mm, 0mm]`.".into()),
                    self.ledger,
                );
            }
            let error = TypeError::mismatch(expected, &actual.ty);
            self.error(error.code, span, error.message)?;
        } else if let Some(actual) = fact
            && actual.inexact_integer
            && promotes_integer(expected, &actual.ty)
        {
            self.error(
                "bzi.inexact_int_to_float",
                span,
                "integer cannot be promoted to float without precision loss",
            )?;
        }
        Ok(())
    }

    fn text(&self, token: Token) -> &'ast str {
        token.text(self.source)
    }

    fn key(&self, key: Key) -> &'ast str {
        match key {
            Key::Token(token) => self.name(token),
            Key::Fixed(name) => name,
        }
    }

    fn name(&self, token: Token) -> &'ast str {
        let text = self.text(token);
        if token.kind == Kind::String {
            &text[1..text.len() - 1]
        } else {
            text
        }
    }

    fn decoded_name(&mut self, token: Token) -> Result<Cow<'ast, str>, TextError> {
        let raw = self.text(token);
        if token.kind == Kind::String && raw.contains('\\') {
            self.ledger.charge_buffer(raw.len(), 2)?;
            serde_json::from_str::<String>(raw)
                .map(Cow::Owned)
                .map_err(|error| TextError::invalid(token.span, error.to_string()))
        } else {
            Ok(Cow::Borrowed(self.name(token)))
        }
    }

    fn in_part(&self) -> bool {
        self.caller_kind()
            .is_some_and(|kind| kind != CallableKind::Function)
    }

    fn in_fn(&self) -> bool {
        self.caller_kind() == Some(CallableKind::Function)
    }

    fn caller_kind(&self) -> Option<CallableKind> {
        self.caller.map(|id| self.signatures[id].declaration.kind)
    }

    fn natural<T>(
        &mut self,
        visit: impl FnOnce(&mut Self) -> Result<T, TextError>,
    ) -> Result<T, TextError> {
        self.natural_depth += 1;
        let result = visit(self);
        self.natural_depth -= 1;
        result
    }

    fn markers_forbidden(&self) -> bool {
        self.natural_depth != 0 || self.caller.is_some() || self.file != 0
    }

    fn marker_error(&mut self, span: TextSpan) -> Result<(), TextError> {
        self.lint(
            "bzi.legacy_marker_in_expression",
            Severity::Error,
            span,
            "legacy template markers only belong in standalone compatible Recipe slots",
            Some("Drop `$` and write a natural expression instead."),
        )
    }
}

fn promotes_integer(expected: &Ty, actual: &Ty) -> bool {
    match (expected, actual) {
        (Ty::Array(expected, _), Ty::Array(actual, _)) => promotes_integer(expected, actual),
        (Ty::Number(Dim::FLOAT), actual) => {
            matches!(actual, Ty::Int | Ty::Uint | Ty::PosIntLiteral)
        }
        _ => false,
    }
}
