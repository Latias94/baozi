use crate::recipe::metadata::{RecordKind, record};

use super::bindings::{charge_type_storage, item_span, item_span_for_statement};
use super::constants::integer_type;
use super::*;

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn warn_unlit_emissive_strength(
        &mut self,
        fields: &BTreeMap<&str, &Value>,
    ) -> Result<(), TextError> {
        if let (Some(unlit), Some(strength)) =
            (fields.get("unlit"), fields.get("emissive_strength"))
            && matches!(unlit.kind, Form::Scalar(token) if token.kind == Kind::Ident && self.text(token) == "true")
        {
            self.lint(
                "bzi.unlit_emissive_strength",
                Severity::Warning,
                strength.span,
                "unlit material sets emissive_strength",
                Some("KHR_materials_unlit ignores emissive_strength in glTF; remove emissive_strength or set unlit: false."),
            )?;
        }
        Ok(())
    }

    pub(super) fn statements(&mut self, items: &'ast [Item<Statement>]) -> Result<Fact, TextError> {
        let mut result = None;
        for (index, item) in items.iter().enumerate() {
            self.tick(item_span(item))?;
            result = match item {
                Item::Entry(statement) => self.statement(statement)?,
                Item::Let { name, ty, value } => {
                    self.let_binding(*name, ty.as_ref(), value)?;
                    None
                }
                Item::Assert { condition, message } => {
                    self.assertion(condition, message.as_ref())?;
                    None
                }
                Item::If(branch) => {
                    let constant = self.condition(&branch.condition)?;
                    let yes = self.in_branch(branch.condition.span, true, |a| {
                        a.with_scope(|a| a.statements(&branch.yes))
                    })?;
                    let no = self.in_branch(branch.condition.span, false, |a| {
                        a.with_scope(|a| a.statements(&branch.no))
                    })?;
                    if index == items.len() - 1 && self.caller.is_some() {
                        self.merge_branches(yes, no, constant, branch.condition.span)?
                    } else {
                        None
                    }
                }
                Item::For(repeat) => {
                    self.loop_body(repeat, |analysis| analysis.statements(&repeat.body))?;
                    None
                }
            };
        }
        Ok(result)
    }

    fn statement(&mut self, statement: &'ast Statement) -> Result<Fact, TextError> {
        if let Some(kind) = self.caller_kind() {
            let allowed = match statement {
                Statement::Define { .. }
                | Statement::Named {
                    collection: "materials",
                    ..
                }
                | Statement::Let { .. }
                | Statement::Assert { .. } => true,
                Statement::Expression(_) => kind != CallableKind::Assembly,
                Statement::Append {
                    collection: "roots",
                    ..
                }
                | Statement::Roots(_) => kind == CallableKind::Assembly,
                Statement::Named {
                    collection: "textures",
                    ..
                } => kind != CallableKind::Function,
                _ => false,
            };
            if !allowed {
                self.error(
                    "bzi.invalid_scope",
                    item_span_for_statement(statement),
                    "declaration is not allowed in this callable body",
                )?;
            }
        }
        match statement {
            Statement::Use { .. } => {}
            Statement::Name(value) => {
                let field = record(RecordKind::Recipe)
                    .field(None, "name")
                    .expect("Recipe.name");
                if let Form::Scalar(token) = value.kind
                    && token.kind == Kind::Ident
                    && self.lexical_role(self.text(token)) == Some(Role::Loop)
                {
                    self.lookup(self.text(token))?;
                    self.error(
                        "bzi.type_mismatch",
                        value.span,
                        "recipe name must be a string",
                    )?;
                } else if !self.is_null(value) {
                    self.slot(value, field.slot, Some(field.name))?;
                }
            }
            Statement::Define { name, stages } => {
                self.interpolation(*name)?;
                if self.in_fn() {
                    self.error(
                        "bzi.impure_fn",
                        name.span,
                        "pure functions cannot define geometry",
                    )?;
                }
                self.with_definition(name.span, |a| a.definition_pipeline(*name, stages))?;
                self.bind(*name, Role::Def, Symbol::of(Ty::Shape))?;
            }
            Statement::Named {
                collection: "params",
                name,
                value,
            } => {
                self.legacy_name(*name)?;
                self.parameter_record(value)?;
            }
            Statement::Named {
                collection,
                name,
                value,
            } => {
                let kind = match *collection {
                    "materials" => RecordKind::Material,
                    "textures" => RecordKind::Texture,
                    "skeletons" => RecordKind::Skeleton,
                    _ => return Ok(None),
                };
                self.interpolation(*name)?;
                self.record_value(value, kind)?;
                if kind == RecordKind::Material && self.in_part() {
                    self.bind(*name, Role::Material, Symbol::of(Ty::Material))?;
                } else if kind == RecordKind::Texture && self.in_part() {
                    self.bind(*name, Role::Let, Symbol::of(Ty::String))?;
                } else {
                    if kind == RecordKind::Material && self.in_fn() {
                        self.error(
                            "bzi.impure_fn",
                            name.span,
                            "pure functions cannot create materials",
                        )?;
                    }
                    self.legacy_name(*name)?;
                }
            }
            Statement::Params(value) => {
                if let Form::Record(fields) = &value.kind {
                    for field in fields {
                        self.parameter_record(&field.value)?;
                    }
                }
            }
            Statement::Override { name, .. } => self.legacy_name(*name)?,
            Statement::ChordTolerance(_) | Statement::UpAxis(_) => {}
            Statement::Append { collection, value } => {
                let kind = match *collection {
                    "roots" => RecordKind::Placement,
                    "motions" => RecordKind::Motion,
                    "animations" => RecordKind::Animation,
                    _ => return Ok(None),
                };
                self.record_value(value, kind)?;
            }
            Statement::Roots(value) => {
                let field = record(RecordKind::Recipe)
                    .field(None, "roots")
                    .expect("Recipe.roots");
                self.slot(value, field.slot, Some(field.name))?;
            }
            Statement::Let { name, ty, value } => self.let_binding(*name, ty.as_ref(), value)?,
            Statement::Assert { condition, message } => {
                self.assertion(condition, message.as_ref())?
            }
            Statement::Callable(callable) => self.callable_body(callable)?,
            Statement::Expression(value) => return self.expression(value),
        }
        Ok(None)
    }

    fn callable_body(&mut self, callable: &'ast Callable) -> Result<(), TextError> {
        let Some(id) = self.callable_id(callable.name) else {
            return Ok(());
        };
        if !std::ptr::eq(self.signatures[id].declaration, callable) {
            return Ok(());
        }
        let previous = self.caller.replace(id);
        let result = self.with_scope(|analysis| {
            for (index, parameter) in callable.parameters.iter().enumerate() {
                let ty = &analysis.signatures[id].arguments[index];
                if let Some(ty) = ty {
                    charge_type_storage(analysis.ledger, ty)?;
                }
                let fact = ty.clone().and_then(Symbol::of);
                if let Some(default) = &parameter.default {
                    let actual = analysis.natural(|analysis| analysis.expression(default))?;
                    if let Some(expected) = &fact {
                        analysis.require(&expected.ty, &actual, default.span)?;
                    }
                }
                analysis.bind(parameter.name, Role::Argument, fact)?;
            }
            let fact = analysis.statements(&callable.body)?;
            let Some(result) = &callable.result else {
                return Ok(());
            };
            let span = callable.body.last().map_or(result.span, item_span);
            if !callable.body.last().is_some_and(returns_value) {
                analysis.error(
                    "bzi.missing_return",
                    span,
                    "callable body must end with a value expression",
                )?;
            }
            if let Some(expected) = &analysis.signatures[id].result {
                charge_type_storage(analysis.ledger, expected)?;
                let expected = expected.clone();
                analysis.require(&expected, &fact, span)?;
            }
            Ok(())
        });
        self.caller = previous;
        result
    }

    pub(super) fn let_binding(
        &mut self,
        name: Token,
        ty: Option<&TypeExpr>,
        expr: &'ast Value,
    ) -> Result<(), TextError> {
        let mut fact = self.natural(|analysis| analysis.expression(expr))?;
        if let Some(annotation) = ty {
            if let Some(expected) = self.annotation(annotation)? {
                self.require(&expected, &fact, expr.span)?;
                let constant = fact
                    .as_ref()
                    .and_then(|fact| fact.constant)
                    .and_then(|constant| constant.for_type(&expected));
                let retains_integer_type = !matches!(expected, Ty::Number(_));
                let inexact_integer =
                    retains_integer_type && fact.as_ref().is_some_and(|fact| fact.inexact_integer);
                fact = Some(Symbol {
                    ty: expected,
                    constant,
                    inexact_integer,
                    collapsed_zero_vector: false,
                    dimensional_divisor: false,
                });
            }
        } else if let Some(symbol) = fact.as_mut() {
            self.charge_ty(&symbol.ty)?;
            symbol.collapsed_zero_vector |= matches!(&symbol.ty, Ty::Array(element, _)
                if matches!(**element, Ty::ZeroLiteral | Ty::ZeroFloatLiteral));
            symbol.ty = symbol.ty.binding_type();
            symbol.constant = symbol.constant.and_then(|value| value.for_type(&symbol.ty));
        }
        self.bind(name, Role::Let, fact)
    }

    pub(super) fn assertion(
        &mut self,
        condition: &'ast Value,
        message: Option<&'ast Value>,
    ) -> Result<(), TextError> {
        let fact = self.natural(|analysis| analysis.expression(condition))?;
        self.require(&Ty::Bool, &fact, condition.span)?;
        if let Some(message) = message {
            let fact = self.natural(|analysis| analysis.expression(message))?;
            self.require(&Ty::String, &fact, message.span)?;
        }
        Ok(())
    }

    pub(super) fn condition(&mut self, expression: &'ast Value) -> Result<Option<bool>, TextError> {
        let fact = self.expression(expression)?;
        self.require(&Ty::Bool, &fact, expression.span)?;
        if let Some(Constant::Bool(value)) = fact.and_then(|fact| fact.constant) {
            self.lint(
                "bzi.constant_condition",
                Severity::Warning,
                expression.span,
                "condition has a parameter-independent constant value",
                None,
            )?;
            Ok(Some(value))
        } else {
            Ok(None)
        }
    }

    pub(super) fn merge_branches(
        &mut self,
        yes: Fact,
        no: Fact,
        constant: Option<bool>,
        span: TextSpan,
    ) -> Result<Fact, TextError> {
        let (Some(yes), Some(no)) = (yes, no) else {
            return Ok(None);
        };
        self.charge_ty(&yes.ty)?;
        self.charge_ty(&no.ty)?;
        let result = match (&yes.ty, &no.ty) {
            (Ty::Array(element, Some(1..)), Ty::EmptyArray)
            | (Ty::EmptyArray, Ty::Array(element, Some(1..))) => {
                Ok(Ty::Array(element.clone(), None))
            }
            _ => yes.ty.unify(&no.ty),
        };
        let mut result = self.type_result(result, span)?;
        if let Some(result) = &mut result {
            let selected = constant.map(|condition| if condition { &yes } else { &no });
            result.constant = selected
                .and_then(|selected| selected.constant)
                .and_then(|value| value.for_type(&result.ty));
            result.inexact_integer = selected
                .map_or(yes.inexact_integer || no.inexact_integer, |symbol| {
                    symbol.inexact_integer
                });
            self.require(&result.ty, &Some(yes), span)?;
            self.require(&result.ty, &Some(no), span)?;
        }
        Ok(result)
    }

    pub(super) fn loop_body<T, R>(
        &mut self,
        repeat: &'ast Repeat<T>,
        visit: impl FnOnce(&mut Self) -> Result<R, TextError>,
    ) -> Result<(R, Option<usize>), TextError> {
        let count = self.open_loop(repeat)?;
        let result = self.with_scope(visit);
        self.close_scope(result.is_ok())?;
        let result = result?;
        Ok((result, count))
    }

    pub(super) fn open_loop<T>(
        &mut self,
        repeat: &'ast Repeat<T>,
    ) -> Result<Option<usize>, TextError> {
        match &repeat.input {
            RepeatInput::Range {
                start,
                end,
                inclusive,
            } => {
                let (ty, count) = self.range_header(start, end, *inclusive)?;
                self.open_scope()?;
                self.bind(repeat.variable, Role::Loop, ty)?;
                Ok(count)
            }
            RepeatInput::Collection { index, values } => {
                let (item, count) = match self.expression(values)? {
                    Some(Symbol {
                        ty: Ty::Array(element, len),
                        ..
                    }) => (Symbol::of(*element), len),
                    Some(Symbol {
                        ty: Ty::EmptyArray, ..
                    }) => (None, Some(0)),
                    Some(symbol) => {
                        self.error(
                            "bzi.type_mismatch",
                            values.span,
                            format!("collection loop requires an array, found {}", symbol.ty),
                        )?;
                        (None, None)
                    }
                    None => (None, None),
                };
                self.open_scope()?;
                if let Some(index) = index {
                    self.bind(*index, Role::Loop, Symbol::of(Ty::Uint))?;
                }
                self.bind(repeat.variable, Role::LoopItem, item)?;
                Ok(count)
            }
        }
    }

    fn range_header(
        &mut self,
        start: &'ast Value,
        end: &'ast Value,
        inclusive: bool,
    ) -> Result<(Fact, Option<usize>), TextError> {
        let span = TextSpan::new(start.span.start, end.span.end);
        let start = self.expression(start)?;
        let end = self.expression(end)?;
        let mut count = None;
        let int_ty = if let (Some(start), Some(end)) = (start, end) {
            match (
                start.ty.unify(&end.ty),
                integer_type(&start.ty) && integer_type(&end.ty),
            ) {
                (Ok(ty), true) => {
                    if let (Some(start), Some(end)) = (
                        start.constant.and_then(Constant::integer),
                        end.constant.and_then(Constant::integer),
                    ) {
                        count = usize::try_from((end - start + i128::from(inclusive)).max(0)).ok();
                        if count == Some(0) {
                            self.lint(
                                "bzi.empty_loop",
                                Severity::Warning,
                                span,
                                "loop has a parameter-independent empty range",
                                None,
                            )?;
                        }
                    }
                    Symbol::of(ty.collapse())
                }
                _ => {
                    self.error(
                        "bzi.loop_bounds",
                        span,
                        "loop bounds must have the same integer signedness",
                    )?;
                    None
                }
            }
        } else {
            None
        };
        Ok((int_ty, count))
    }
}

fn returns_value(item: &Item<Statement>) -> bool {
    match item {
        Item::Entry(Statement::Expression(_)) => true,
        Item::If(branch) => {
            branch.yes.last().is_some_and(returns_value)
                && branch.no.last().is_some_and(returns_value)
        }
        _ => false,
    }
}
