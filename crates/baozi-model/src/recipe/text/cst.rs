//! Lossless source coordinates, independent of the semantic AST.

use std::ops::Range;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;

use super::lexer::{Kind, Token};
use super::parser::{Conditional, Field, Form, Item, Key, Statement, TypeExpr, Value};
use super::{TextError, TextPosition, TextSpan, push};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trivia {
    Bom,
    Whitespace,
    Newline,
    HashComment,
    SlashComment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CstKind {
    Syntax(Kind),
    Trivia(Trivia),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CstToken {
    pub(crate) kind: CstKind,
    pub(crate) span: TextSpan,
}

#[derive(Debug, Clone)]
pub(crate) struct OverrideSpan {
    pub(crate) name: Token,
    pub(crate) statement: TextSpan,
    pub(crate) value: TextSpan,
    pub(crate) tokens: Range<usize>,
    pub(crate) value_tokens: Range<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct FrozenSpan {
    pub(crate) span: TextSpan,
    pub(crate) tokens: Range<usize>,
    pub(crate) contains_newline: bool,
}

#[derive(Debug)]
pub(crate) struct CstDocument {
    pub(super) token_count: usize,
    /// Parser tokens, including newlines and a terminal EOF. `Form::Expr`
    /// indexes this vector between its parentheses. Skip `Kind::Newline`
    /// when reconstructing the legacy expression from these tokens.
    pub(crate) tokens: Vec<Token>,
    /// Contiguous coverage of the original bytes, with no EOF sentinel.
    pub(crate) lossless: Vec<CstToken>,
    pub(crate) statements: Vec<Item<Statement>>,
    pub(crate) statement_tokens: Vec<Range<usize>>,
    pub(crate) errors: Vec<TextError>,
    pub(crate) overrides: Vec<OverrideSpan>,
    pub(crate) frozen: Vec<FrozenSpan>,
    pub(crate) line_offsets: Vec<usize>,
    pub(super) continuation_offsets: Vec<usize>,
}

impl CstDocument {
    pub(crate) fn position(&self, source: &str, offset: usize) -> Option<TextPosition> {
        position(
            source,
            offset,
            &self.line_offsets,
            &self.continuation_offsets,
        )
    }

    /// Returns the lossless records intersecting the given byte span.
    pub(crate) fn token_range(&self, span: TextSpan) -> Range<usize> {
        token_range(&self.lossless, span)
    }

    pub(super) fn layout_roles(
        &self,
        source: &str,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<LayoutRole>, TextError> {
        let mut roles = Roles {
            source,
            doc: self,
            ledger,
            control,
            marks: Vec::new(),
        };
        roles.items(&self.statements, Roles::statement)?;
        Ok(roles.marks)
    }
}

pub(super) struct LayoutRole {
    pub(super) tokens: Range<usize>,
    pub(super) kind: LayoutRoleKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LayoutRoleKind {
    InterpolatedName,
    UnarySign,
    QuantityAngle,
}

struct Roles<'doc, 'ledger, 'control> {
    source: &'doc str,
    doc: &'doc CstDocument,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
    marks: Vec<LayoutRole>,
}

impl Roles<'_, '_, '_> {
    fn step(&mut self) -> Result<(), TextError> {
        self.control.check()?;
        self.ledger.charge_work(1)?;
        Ok(())
    }

    fn items<T>(
        &mut self,
        items: &[Item<T>],
        entry: fn(&mut Self, &T) -> Result<(), TextError>,
    ) -> Result<(), TextError> {
        for item in items {
            self.step()?;
            match item {
                Item::Entry(item) => entry(self, item)?,
                Item::If(branch) => self.conditional(branch, entry)?,
                Item::For(repeat) => {
                    for value in repeat.input.expressions() {
                        self.value(value)?;
                    }
                    self.items(&repeat.body, entry)?;
                }
                Item::Let { ty, value, .. } => self.binding(ty.as_ref(), value)?,
                Item::Assert { condition, message } => {
                    self.assertion(condition, message.as_ref())?
                }
            }
        }
        Ok(())
    }

    fn conditional<T>(
        &mut self,
        branch: &Conditional<T>,
        entry: fn(&mut Self, &T) -> Result<(), TextError>,
    ) -> Result<(), TextError> {
        self.value(&branch.condition)?;
        self.items(&branch.yes, entry)?;
        self.items(&branch.no, entry)
    }

    fn statement(&mut self, item: &Statement) -> Result<(), TextError> {
        match item {
            Statement::Use { .. } => Ok(()),
            Statement::Named { name, value, .. } | Statement::Override { name, value } => {
                self.name(*name)?;
                self.value(value)
            }
            Statement::Define { name, stages } => {
                self.name(*name)?;
                self.values(stages)
            }
            Statement::Assert { condition, message } => self.assertion(condition, message.as_ref()),
            Statement::Callable(callable) => {
                for parameter in &callable.parameters {
                    self.type_angles(parameter.ty.span)?;
                    if let Some(default) = &parameter.default {
                        self.value(default)?;
                    }
                }
                if let Some(result) = &callable.result {
                    self.type_angles(result.span)?;
                }
                self.items(&callable.body, Self::statement)
            }
            Statement::Let { ty, value, .. } => self.binding(ty.as_ref(), value),
            Statement::Name(value)
            | Statement::Roots(value)
            | Statement::Params(value)
            | Statement::UpAxis(value)
            | Statement::ChordTolerance(value)
            | Statement::Append { value, .. }
            | Statement::Expression(value) => self.value(value),
        }
    }

    fn binding(&mut self, ty: Option<&TypeExpr>, value: &Value) -> Result<(), TextError> {
        if let Some(ty) = ty {
            self.type_angles(ty.span)?;
        }
        self.value(value)
    }

    fn assertion(&mut self, condition: &Value, message: Option<&Value>) -> Result<(), TextError> {
        self.value(condition)?;
        message.map_or(Ok(()), |message| self.value(message))
    }

    fn value(&mut self, value: &Value) -> Result<(), TextError> {
        self.step()?;
        match &value.kind {
            Form::Scalar(token) | Form::Param(token) => self.name(*token),
            Form::Number { negative: true, .. } => self.unary_sign(value, Kind::Minus),
            Form::Tagged(name, fields) => {
                self.name(*name)?;
                self.fields(fields)
            }
            Form::Record(fields) => self.fields(fields),
            Form::Call(name, values) => {
                self.name(*name)?;
                self.values(values)
            }
            Form::Pipe(values) => self.values(values),
            Form::Array(items) => self.items(items, Self::value),
            Form::Unary(kind, child) => {
                if matches!(kind, Kind::Plus | Kind::Minus) {
                    self.unary_sign(value, *kind)?;
                }
                self.value(child)
            }
            Form::Binary(_, left, right) | Form::Index(left, right) => {
                self.value(left)?;
                self.value(right)
            }
            Form::If(branch) => self.conditional(branch, Self::value),
            Form::NamedArg(name, child) => {
                self.name(*name)?;
                self.value(child)
            }
            Form::Access(base, _) => self.value(base),
            Form::ParamType(_) => self.type_angles(value.span),
            Form::Number { .. } | Form::Expr(_) => Ok(()),
        }
    }

    fn values(&mut self, values: &[Value]) -> Result<(), TextError> {
        for value in values {
            self.value(value)?;
        }
        Ok(())
    }

    fn fields(&mut self, fields: &[Field]) -> Result<(), TextError> {
        for field in fields {
            if let Key::Token(name) = field.key {
                self.name(name)?;
            }
            self.value(&field.value)?;
        }
        Ok(())
    }

    fn name(&mut self, token: Token) -> Result<(), TextError> {
        if token.kind == Kind::Ident && token.text(self.source).contains('{') {
            self.mark(
                self.doc.token_range(token.span),
                LayoutRoleKind::InterpolatedName,
            )?;
        }
        Ok(())
    }

    fn type_angles(&mut self, span: TextSpan) -> Result<(), TextError> {
        for index in self.doc.token_range(span) {
            self.step()?;
            if matches!(
                self.doc.lossless[index].kind,
                CstKind::Syntax(Kind::Less | Kind::Greater)
            ) {
                self.mark(index..index + 1, LayoutRoleKind::QuantityAngle)?;
            }
        }
        Ok(())
    }

    fn unary_sign(&mut self, value: &Value, sign: Kind) -> Result<(), TextError> {
        for index in self.doc.token_range(value.span) {
            self.step()?;
            if self.doc.lossless[index].kind == CstKind::Syntax(sign) {
                return self.mark(index..index + 1, LayoutRoleKind::UnarySign);
            }
        }
        unreachable!("a signed expression has a sign token");
    }

    fn mark(&mut self, tokens: Range<usize>, kind: LayoutRoleKind) -> Result<(), TextError> {
        debug_assert!(
            self.marks
                .last()
                .is_none_or(|last| last.tokens.end <= tokens.start)
        );
        push(&mut self.marks, LayoutRole { tokens, kind }, self.ledger)?;
        Ok(())
    }
}

pub(super) fn position(
    source: &str,
    offset: usize,
    line_offsets: &[usize],
    continuation_offsets: &[usize],
) -> Option<TextPosition> {
    if !source.is_char_boundary(offset) {
        return None;
    }
    let offset_bytes = source.as_bytes();
    if offset_bytes.get(offset) == Some(&b'\n')
        && offset
            .checked_sub(1)
            .and_then(|prev| offset_bytes.get(prev))
            == Some(&b'\r')
    {
        return Some(TextPosition {
            line: line_offsets.partition_point(|&start| start <= offset) + 1,
            column: 1,
        });
    }
    indexed_position(
        source.starts_with('\u{feff}'),
        offset,
        line_offsets,
        continuation_offsets,
    )
}

pub(super) fn indexed_position(
    bom: bool,
    offset: usize,
    line_offsets: &[usize],
    continuation_offsets: &[usize],
) -> Option<TextPosition> {
    let line = line_offsets.partition_point(|&start| start <= offset);
    let start = *line_offsets.get(line.checked_sub(1)?)?;
    let start = if start == 0 && bom && offset >= 3 {
        3
    } else {
        start
    };
    let continuation_count = |end| continuation_offsets.partition_point(|&position| position < end);
    Some(TextPosition {
        line,
        column: 1 + (offset - start) - (continuation_count(offset) - continuation_count(start)),
    })
}

pub(super) fn token_range(tokens: &[CstToken], span: TextSpan) -> Range<usize> {
    tokens.partition_point(|token| token.span.end <= span.start)
        ..tokens.partition_point(|token| token.span.start < span.end)
}
