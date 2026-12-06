use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::recipe::text::lexer::{Kind, Token};
use crate::recipe::text::parser::{
    Callable, Field, Form, Item, Key, Repeat, Statement, TypeExpr, TypeForm, Value,
};
use crate::recipe::text::types::{
    Dim, Ty, TypeError, is_builtin, type_binary, type_builtin, type_unary,
};
use crate::recipe::text::{
    TextError, TextParseBudget, TextSpan, charge_map_entry, check_limit, push, units,
};

use super::{Diagnostics, TextDiagnosticSeverity as Severity};

mod bindings;
mod constants;
mod definitions;
mod expressions;
mod geometry;
mod record_splices;
mod records;
mod slots;
mod statements;

#[cfg(test)]
mod tests;

use bindings::{Binding, Role, Signature};
use constants::Constant;

type Fact = Option<Symbol>;

#[derive(Clone)]
struct Symbol {
    ty: Ty,
    constant: Option<Constant>,
    inexact_integer: bool,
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
        })
    }
}

struct Analyzer<'ast, 'run, 'report, 'diagnostic> {
    source: &'ast str,
    parameters: &'run BTreeMap<String, Ty>,
    limits: &'run TextParseBudget,
    ledger: &'run mut ModelLedger,
    control: CsgControl<'run>,
    out: &'report mut Diagnostics<'diagnostic>,
    scopes: Vec<BTreeMap<&'ast str, Binding>>,
    globals: BTreeMap<(&'ast str, Role), Binding>,
    declared_parameters: BTreeMap<&'ast str, Binding>,
    signatures: Vec<Signature<'ast>>,
    callable_ids: BTreeMap<&'ast str, usize>,
    caller: Option<usize>,
    has_roots: bool,
    depth: usize,
    natural_depth: usize,
    definitions: definitions::Definitions<'ast>,
}

pub(in crate::recipe::text) fn analyze(
    source: &str,
    statements: &[Item<Statement>],
    parameters: &BTreeMap<String, Ty>,
    limits: &TextParseBudget,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    out: &mut Diagnostics<'_>,
) -> Result<(), TextError> {
    let mut analysis = Analyzer {
        source,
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
        caller: None,
        has_roots: false,
        depth: 0,
        natural_depth: 0,
        definitions: definitions::Definitions::default(),
    };
    analysis.tick(TextSpan::new(0, 0))?;
    analysis.collect(statements)?;
    analysis.with_scope(|analysis| analysis.statements(statements))?;
    analysis.cycles()?;
    analysis.definition_cycles()?;
    analysis.finish()
}

pub(in crate::recipe::text) fn boundary_type(source: &str, ty: &TypeExpr) -> Result<Ty, TextError> {
    match &ty.kind {
        TypeForm::Named(token) => match token.text(source) {
            "length" => Ok(Ty::Number(Dim::LENGTH)),
            "angle" => Ok(Ty::Number(Dim::ANGLE)),
            "float" => Ok(Ty::Number(Dim::FLOAT)),
            "int" => Ok(Ty::Int),
            "uint" => Ok(Ty::Uint),
            "bool" => Ok(Ty::Bool),
            "string" => Ok(Ty::String),
            "shape" => Ok(Ty::Shape),
            "material" => Ok(Ty::Material),
            "profile" => Ok(Ty::Profile),
            "path" => Ok(Ty::Path),
            _ => Err(TextError::invalid(ty.span, "unknown boundary type")),
        },
        TypeForm::Array(element, length) => Ok(Ty::Array(
            Box::new(boundary_type(source, element)?),
            *length,
        )),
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

    fn charge_ty(&mut self, mut ty: &Ty) -> Result<(), TextError> {
        while let Ty::Array(element, _) = ty {
            self.ledger.charge_memory(size_of::<Ty>())?;
            ty = element;
        }
        Ok(())
    }

    fn annotation(&mut self, expr: &TypeExpr) -> Result<Option<Ty>, TextError> {
        let mut nested = expr;
        while let TypeForm::Array(element, _) = &nested.kind {
            self.tick(nested.span)?;
            self.ledger.charge_memory(size_of::<Ty>())?;
            nested = element;
        }
        match boundary_type(self.source, expr) {
            Ok(ty) => {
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
                    "bzi.unknown_type",
                    Severity::Error,
                    expr.span,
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
            let code = if dimension_differs(expected, &actual.ty) {
                "bzi.dimension_mismatch"
            } else {
                "bzi.type_mismatch"
            };
            self.error(
                code,
                span,
                "expression does not match the expected type or dimension",
            )?;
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
        self.caller.is_some_and(|id| self.signatures[id].is_part)
    }

    fn in_fn(&self) -> bool {
        self.caller.is_some_and(|id| !self.signatures[id].is_part)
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
        self.natural_depth != 0 || self.caller.is_some()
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

fn dimension_differs(expected: &Ty, actual: &Ty) -> bool {
    match (expected, actual) {
        (Ty::Array(expected, _), Ty::Array(actual, _)) => dimension_differs(expected, actual),
        (Ty::Number(expected), Ty::Number(actual)) => expected != actual,
        (Ty::Number(dim), actual) | (actual, Ty::Number(dim)) => {
            *dim != Dim::FLOAT && matches!(actual, Ty::Int | Ty::Uint | Ty::PosIntLiteral)
        }
        _ => false,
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
