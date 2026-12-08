use super::*;
use crate::recipe::text::modules::Export;
use crate::recipe::text::parser::TypeExpr;
use crate::recipe::text::{decode, sugar, types, units};
use std::borrow::Cow;

mod binding;
mod frames;
mod sketch;

impl<'a> Lowerer<'a, '_> {
    pub(super) fn step(&mut self, span: TextSpan) -> Result<(), TextError> {
        self.control.check()?;
        let count = self.stats.eval_steps.checked_add(1).ok_or_else(overflow)?;
        check_limit(
            count,
            self.limits
                .max_eval_steps
                .min(self.template_limits.max_eval_steps),
            "BZI evaluation steps",
        )
        .map_err(|error| TextError::at(error, span))?;
        self.ledger.charge_work(1)?;
        self.stats.eval_steps = count;
        Ok(())
    }

    pub(super) fn eval(&mut self, expr: &Value) -> Result<Typed, TextError> {
        let span = expr.span;
        self.step(span)?;
        match &expr.kind {
            Form::Scalar(token) => self.eval_scalar(*token),
            Form::Number { token, negative } => self.eval_number(*token, *negative),
            Form::Unary(op, value) => {
                let operand = self.eval(value)?;
                types::eval_unary(operator(*op), operand).map_err(|error| typed_error(span, error))
            }
            Form::Binary(op, left, right) => {
                let first = self.eval(left)?;
                if matches!(op, Kind::AndAnd | Kind::OrOr) {
                    let flag = boolean(&first, left.span)?;
                    if (*op == Kind::AndAnd && !flag) || (*op == Kind::OrOr && flag) {
                        return Ok(first);
                    }
                }
                let second = self.eval(right)?;
                types::eval_binary(operator(*op), first, second)
                    .map_err(|error| typed_error(span, error))
            }
            Form::Index(array, index) => {
                let input = self.eval(array)?;
                let position = self.eval(index)?;
                let index = match position.value {
                    Val::Int(index) => usize::try_from(index).ok(),
                    Val::Uint(index) => usize::try_from(index).ok(),
                    _ => return Err(TextError::invalid(span, "array index must be int or uint")),
                };
                let (Ty::Array(element, _), Val::Array(values)) = (input.ty, input.value) else {
                    return Err(TextError::coded(
                        "bzi.index_out_of_bounds",
                        span,
                        "expected a nonempty array",
                    ));
                };
                let value = index
                    .and_then(|index| values.into_iter().nth(index))
                    .ok_or_else(|| {
                        TextError::coded(
                            "bzi.index_out_of_bounds",
                            span,
                            "array index is out of bounds",
                        )
                    })?;
                Ok(Typed {
                    ty: *element,
                    value,
                })
            }
            Form::Access(base, fields) => {
                let value = self.eval(base)?;
                self.record_access(
                    value,
                    types::record_access_name(self.source, base),
                    fields.text(self.source),
                    fields.span,
                )
            }
            Form::Array(items) => self.array(items, span),
            Form::If(branch) => {
                if branch.no.is_empty() {
                    return Err(TextError::invalid(span, "an if value needs an else branch"));
                }
                let active = self.active_branch(branch)?;
                let value = self.with_scope(|this| {
                    let mut values = Vec::new();
                    this.splice(active, &mut |this, value| {
                        let value = this.eval(value)?;
                        push(&mut values, value, this.ledger)?;
                        Ok(())
                    })?;
                    let [value]: [Typed; 1] = values.try_into().map_err(|_| {
                        TextError::invalid(span, "an if value needs one result in each branch")
                    })?;
                    Ok(value)
                })?;
                if let Some(ty) = self.expression_types.get(&(span.start, span.end)) {
                    charge_type(ty, self.ledger)?;
                    value.coerce(ty).map_err(|error| typed_error(span, error))
                } else {
                    Ok(value)
                }
            }
            Form::Call(head, args) if types::is_builtin(head.text(self.source)) => {
                self.eval_builtin_call(*head, args, None, span)
            }
            Form::Call(head, args) if sugar::frame_kind(head.text(self.source)).is_some() => {
                self.eval_frame(*head, args, None, span)
            }
            Form::Call(head, args)
                if sugar::path_constructor(head.text(self.source)).is_some()
                    && self.callable(*head).is_none() =>
            {
                self.eval_path(*head, args, span)
            }
            Form::Call(head, args) if self.callable(*head).is_some() => {
                self.call(*head, args, span)
            }
            Form::Tagged(token, fields)
                if matches!(token.text(self.source), "profile" | "path") =>
            {
                let (ty, record) = if token.text(self.source) == "profile" {
                    (Ty::Profile, Record::Profile)
                } else {
                    (Ty::Path, Record::Path)
                };
                let value = self.record_value(fields, record, span)?;
                let value = if ty == Ty::Profile {
                    Val::Profile(sketch::normalize_literal(
                        &value,
                        span,
                        self.ledger,
                        self.control,
                    )?)
                } else {
                    Val::Path(value)
                };
                Ok(Typed { ty, value })
            }
            Form::Pipe(stages) => self.pipe_expression(stages, span),
            Form::Call(_, _) | Form::Tagged(_, _) => {
                let name = self.geometry(expr, None, None)?;
                Ok(Typed {
                    ty: Ty::Shape,
                    value: Val::Shape(name),
                })
            }
            Form::Param(_) | Form::Expr(_) => Err(TextError::coded(
                "bzi.legacy_marker_in_expression",
                span,
                "legacy `$` markers are not allowed in natural expressions; drop `$` and use the parameter name",
            )),
            Form::Record(fields) => self.immutable_record(fields),
            Form::NamedArg(_, _) | Form::ParamType(_) => {
                Err(TextError::invalid(span, "expected a typed expression"))
            }
        }
    }

    pub(super) fn eval_builtin_call(
        &mut self,
        head: Token,
        args: &[Value],
        profile: Option<Json>,
        span: TextSpan,
    ) -> Result<Typed, TextError> {
        let name = head.text(self.source);
        let args = types::builtin_arguments(name, args, profile.is_some(), self.source, head.span)?;
        self.eval_builtin_arguments(name, args, profile, span)
    }

    pub(super) fn eval_builtin_arguments<'v>(
        &mut self,
        name: &str,
        args: impl Iterator<Item = &'v Value>,
        profile: Option<Json>,
        span: TextSpan,
    ) -> Result<Typed, TextError> {
        let mut values = Vec::new();
        if let Some(profile) = profile {
            push(
                &mut values,
                Typed {
                    ty: Ty::Profile,
                    value: Val::Profile(profile),
                },
                self.ledger,
            )?;
        }
        for arg in args {
            let value = self.eval(arg)?;
            push(&mut values, value, self.ledger)?;
        }
        if let Some(profile) = sketch::eval(name, &values, span, self.ledger, self.control)? {
            Ok(profile)
        } else {
            types::eval_builtin(name, values).map_err(|error| typed_error(span, error))
        }
    }

    pub(super) fn eval_node_call(
        &mut self,
        token: Token,
        args: &[Value],
        id: usize,
        source: Option<&str>,
    ) -> Result<Json, TextError> {
        let mut value = self.node_call(token, args, id, source)?;
        let node = value.as_object_mut().expect("node call lowers to a record");
        if node["op"] == "array_radial" && !node.contains_key("angle_deg") {
            self.generated_argument(node, id, "angle_deg", Json::from(360.0), token.span)?;
        }
        Ok(value)
    }

    pub(super) fn generated_argument(
        &mut self,
        node: &mut Map<String, Json>,
        id: usize,
        key: &str,
        value: Json,
        span: TextSpan,
    ) -> Result<(), TextError> {
        self.ensure_unique(node, key, span)?;
        self.json_bytes.field(key, !node.is_empty())?;
        self.json_bytes.value(&value)?;
        let child = self.map.key(id, key, self.ledger)?;
        self.origin(child, span, None)?;
        Ok(self.insert_fixed(node, key, value)?)
    }

    pub(super) fn active_branch<'v, T>(
        &mut self,
        branch: &'v Conditional<T>,
    ) -> Result<&'v [Item<T>], TextError> {
        let condition = self.eval(&branch.condition)?;
        Ok(if boolean(&condition, branch.condition.span)? {
            &branch.yes
        } else {
            &branch.no
        })
    }

    pub(super) fn with_scope<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, TextError>,
    ) -> Result<T, TextError> {
        let saved = self.bindings.len();
        self.local_depth += 1;
        let result = operation(self);
        self.local_depth -= 1;
        self.bindings.truncate(saved);
        result
    }

    pub(super) fn splice<'v, T>(
        &mut self,
        items: &'v [Item<T>],
        result: &mut impl FnMut(&mut Self, &'v T) -> Result<(), TextError>,
    ) -> Result<(), TextError> {
        for item in items {
            self.control.check()?;
            match item {
                Item::Entry(value) => result(self, value)?,
                Item::For(repeat) => {
                    self.expand(repeat, |this, items| this.splice(items, result))?
                }
                Item::If(branch) => {
                    let selected = self.active_branch(branch)?;
                    self.with_scope(|this| this.splice(selected, result))?;
                }
                Item::Let { name, ty, value } => self.let_binding(*name, ty.as_ref(), value)?,
                Item::Assert { condition, message } => {
                    self.assertion(condition, message.as_ref())?
                }
            }
        }
        Ok(())
    }

    fn eval_scalar(&mut self, token: Token) -> Result<Typed, TextError> {
        if token.kind == Kind::String {
            return Ok(Typed {
                ty: Ty::String,
                value: Val::String(self.name(token)?),
            });
        }
        let name = token.text(self.source);
        if let Some((file, path)) = self.modules.qualified(token.span, name) {
            let (name, fields) = path
                .split_once('.')
                .map_or((path, None), |(name, fields)| (name, Some(fields)));
            let value = if self.modules.export(file, name) == Some(Export::Constant) {
                let value = self
                    .globals
                    .get(&file)
                    .and_then(|globals| globals.get(name))
                    .ok_or_else(|| {
                        TextError::coded(
                            "bzi.unknown_binding",
                            token.span,
                            format!("module constant `{name}` is not initialized"),
                        )
                    })?;
                charge_type(&value.ty, self.ledger)?;
                charge_value(&value.value, self.ledger)?;
                value.clone()
            } else if let Some(value) = self.module_asset_value(file, name, token.span)? {
                value
            } else {
                return Err(self.modules.missing_export(file, name, token.span));
            };
            return if let Some(fields) = fields {
                self.record_access(value, name, fields, token.span)
            } else {
                Ok(value)
            };
        }
        if matches!(name, "true" | "false") {
            return Ok(Typed {
                ty: Ty::Bool,
                value: Val::Bool(name == "true"),
            });
        }
        let name = if name.contains(['{', '}']) {
            Cow::Owned(self.name(token)?)
        } else {
            Cow::Borrowed(name)
        };
        if let Some(value) = self.binding(&name, token.span)? {
            return Ok(value);
        }
        if name == "pi" {
            return Ok(Typed {
                ty: Ty::Number(Dim::FLOAT),
                value: Val::Number(super::super::math::PI),
            });
        }
        let file = self.modules.file_at(token.span);
        if let Some(value) = self.module_asset_value(file, &name, token.span)? {
            return Ok(value);
        }
        let ty = if file == 0
            && (self.defs.contains_key(name.as_ref())
                || self.authored_defs.contains_key(name.as_ref()))
        {
            Ty::Shape
        } else if file == 0 && self.authored_materials.contains_key(name.as_ref()) {
            Ty::Material
        } else {
            if let Some((base, fields)) = name.split_once('.')
                && let Some(value) = self.binding(base, token.span)?
            {
                return self.record_access(value, base, fields, token.span);
            }
            return Err(TextError::coded(
                "bzi.unknown_binding",
                token.span,
                format!("unknown binding {name:?}"),
            ));
        };
        let name = match name {
            Cow::Borrowed(name) => self.copy_string(name)?,
            Cow::Owned(name) => name,
        };
        let value = if ty == Ty::Shape {
            Val::Shape(name)
        } else {
            Val::Material(name)
        };
        Ok(Typed { ty, value })
    }

    fn module_asset_value(
        &mut self,
        file: usize,
        name: &str,
        span: TextSpan,
    ) -> Result<Option<Typed>, TextError> {
        let value = match self.modules.export(file, name) {
            Some(Export::Material) => Typed {
                ty: Ty::Material,
                value: Val::Material(self.module_asset_name(file, name, span)?),
            },
            Some(Export::Texture) => Typed {
                ty: Ty::String,
                value: Val::String(self.module_asset_name(file, name, span)?),
            },
            _ => return Ok(None),
        };
        Ok(Some(value))
    }

    fn immutable_record(&mut self, fields: &[Field]) -> Result<Typed, TextError> {
        let mut field_types = BTreeMap::new();
        let mut field_values = BTreeMap::new();
        for field in fields {
            let span = field.value.span;
            let name = types::record_key(field.key, self.source, span)?;
            if field_types.contains_key(name) {
                return Err(TextError::coded(
                    "bzi.duplicate_field",
                    span,
                    format!("duplicate record field `{name}`"),
                ));
            }
            let value = self.eval(&field.value)?;
            charge_map_entry::<String, Ty>(self.ledger)?;
            charge_map_entry::<String, Val>(self.ledger)?;
            field_types.insert(self.copy_string(name)?, value.ty);
            field_values.insert(self.copy_string(name)?, value.value);
        }
        Ok(Typed {
            ty: Ty::Record(field_types),
            value: Val::Record(field_values),
        })
    }

    fn record_access<'record>(
        &mut self,
        mut value: Typed,
        mut record: &'record str,
        fields: &'record str,
        span: TextSpan,
    ) -> Result<Typed, TextError> {
        for field in fields.split('.') {
            self.step(span)?;
            value = value
                .field(field, record)
                .map_err(|error| typed_error(span, error))?;
            record = field;
        }
        Ok(value)
    }

    fn eval_number(&mut self, token: Token, negative: bool) -> Result<Typed, TextError> {
        let raw = token.text(self.source);
        let (digits, unit) = units::split(raw).map_err(|error| TextError::at(error, token.span))?;
        if unit.is_none() && !digits.contains(['.', 'e', 'E']) {
            let unsigned: u64 = digits.parse().map_err(|_| {
                TextError::coded(
                    "bzi.integer_overflow",
                    token.span,
                    "integer literal exceeds u64",
                )
            })?;
            if negative {
                let signed = i64::try_from(-i128::from(unsigned)).map_err(|_| {
                    TextError::coded(
                        "bzi.integer_overflow",
                        token.span,
                        "negative integer literal exceeds i64",
                    )
                })?;
                return Ok(Typed {
                    ty: Ty::Int,
                    value: Val::Int(signed),
                });
            }
            return Ok(if unsigned == 0 {
                Typed {
                    ty: Ty::ZeroLiteral,
                    value: Val::Int(0),
                }
            } else if let Ok(signed) = i64::try_from(unsigned) {
                Typed {
                    ty: Ty::PosIntLiteral,
                    value: Val::Int(signed),
                }
            } else {
                Typed {
                    ty: Ty::Uint,
                    value: Val::Uint(unsigned),
                }
            });
        }
        let number = units::decimal(digits, negative, unit, self.ledger)
            .map_err(|error| TextError::at(error, token.span))?;
        Ok(Typed {
            ty: units::literal_type(digits, unit),
            value: Val::Number(number),
        })
    }

    fn array(&mut self, items: &[Item<Value>], span: TextSpan) -> Result<Typed, TextError> {
        let mut values = Vec::new();
        let (mut ty, len) = match self.expression_types.get(&(span.start, span.end)) {
            Some(Ty::Array(element, len)) => {
                charge_type(element, self.ledger)?;
                (Some((**element).clone()), *len)
            }
            _ => (
                None,
                items
                    .iter()
                    .all(|item| matches!(item, Item::Entry(_)))
                    .then_some(items.len()),
            ),
        };
        let analyzed = ty.is_some();
        self.with_scope(|this| {
            this.splice(items, &mut |this, item| {
                let value = this.eval(item)?;
                if !analyzed {
                    ty = Some(match &ty {
                        None => {
                            charge_type(&value.ty, this.ledger)?;
                            value.ty.clone()
                        }
                        Some(previous) => {
                            charge_type(previous, this.ledger)?;
                            previous
                                .unify(&value.ty)
                                .map_err(|error| typed_error(item.span, error))?
                        }
                    });
                }
                push(&mut values, value, this.ledger)?;
                Ok(())
            })
        })?;
        let Some(ty) = ty else {
            return Ok(Typed {
                ty: Ty::EmptyArray,
                value: Val::Array(Vec::new()),
            });
        };
        let mut output = Vec::new();
        for value in values {
            charge_type(&ty, self.ledger)?;
            let value = value
                .coerce(&ty)
                .map_err(|error| typed_error(span, error))?
                .value;
            push(&mut output, value, self.ledger)?;
        }
        self.ledger.charge_memory(size_of::<Ty>())?;
        Ok(Typed {
            ty: Ty::Array(Box::new(ty), len),
            value: Val::Array(output),
        })
    }

    fn record_value(
        &mut self,
        fields: &[Field],
        record: Record,
        span: TextSpan,
    ) -> Result<Json, TextError> {
        let counter = self.json_bytes.len;
        let key = format!("__value_{}", span.start);
        self.ledger.charge_memory(key.len())?;
        let id = self.map.key(0, &key, self.ledger)?;
        self.origin(id, span, None)?;
        let value = self.record(fields, Rule::Record(record), id, None, None)?;
        self.json_bytes.len = counter;
        Ok(value)
    }

    pub(super) fn let_binding(
        &mut self,
        name: Token,
        annotation: Option<&TypeExpr>,
        expr: &Value,
    ) -> Result<(), TextError> {
        let name_text = name.text(self.source);
        self.check_new_name(name)?;
        let value = self.eval(expr)?;
        charge_type(&value.ty, self.ledger)?;
        let expected = annotation.map_or_else(
            || Ok(value.ty.binding_type()),
            |ty| boundary_type(self.source, ty),
        )?;
        charge_type(&expected, self.ledger)?;
        if self.in_fn() && expected.contains_shape() {
            return Err(TextError::invalid(
                expr.span,
                "pure functions cannot bind shape values",
            ));
        }
        let value = value
            .coerce(&expected)
            .map_err(|error| typed_error(expr.span, error))?;
        let key = self.copy_string(name_text)?;
        if self.local_depth == 0 && self.calls.is_empty() {
            let file = self.modules.file_at(name.span);
            if !self.globals.contains_key(&file) {
                charge_map_entry::<usize, BTreeMap<String, Typed>>(self.ledger)?;
            }
            charge_map_entry::<String, Typed>(self.ledger)?;
            if self
                .globals
                .entry(file)
                .or_default()
                .insert(key, value)
                .is_some()
            {
                return Err(duplicate(name_text, name.span));
            }
        } else {
            push(&mut self.bindings, (key, value), self.ledger)?;
        }
        Ok(())
    }

    pub(super) fn assertion(
        &mut self,
        condition: &Value,
        message: Option<&Value>,
    ) -> Result<(), TextError> {
        let value = self.eval(condition)?;
        if boolean(&value, condition.span)? {
            return Ok(());
        }
        let message = match message {
            Some(value) => match self.eval(value)?.value {
                Val::String(message) => message,
                _ => {
                    return Err(TextError::invalid(
                        value.span,
                        "assertion message must be a string",
                    ));
                }
            },
            None => "assertion failed".into(),
        };
        Err(TextError::coded(
            "bzi.assertion_failed",
            condition.span,
            message,
        ))
    }

    pub(super) fn check_new_name(&self, token: Token) -> Result<(), TextError> {
        if token.text(self.source).contains("__") {
            return Err(TextError::invalid(
                token.span,
                "new declarations cannot contain `__`",
            ));
        }
        Ok(())
    }
}

pub(super) fn charge_type(ty: &Ty, ledger: &mut ModelLedger) -> Result<(), ModelError> {
    ty.charge_storage(ledger)
}

pub(super) fn charge_value(value: &Val, ledger: &mut ModelLedger) -> Result<(), ModelError> {
    match value {
        Val::Array(items) => {
            ledger.charge_buffer(items.len(), size_of::<Val>())?;
            for item in items {
                charge_value(item, ledger)?;
            }
            Ok(())
        }
        Val::Record(fields) => {
            for (name, field) in fields {
                charge_map_entry::<String, Val>(ledger)?;
                ledger.charge_memory(name.len())?;
                charge_value(field, ledger)?;
            }
            Ok(())
        }
        Val::String(name) | Val::Shape(name) | Val::Material(name) => {
            ledger.charge_memory(name.len())
        }
        Val::Profile(value) | Val::Path(value) => decode::charge_decode(ledger, value),
        Val::Frame(value) => decode::charge_decode(ledger, &value.json),
        _ => Ok(()),
    }
}

pub(super) fn boolean(value: &Typed, span: TextSpan) -> Result<bool, TextError> {
    match value.value {
        Val::Bool(flag) => Ok(flag),
        _ => Err(TextError::coded(
            "bzi.type_mismatch",
            span,
            "expected a bool condition",
        )),
    }
}

pub(super) fn typed_error(span: TextSpan, error: types::TypeError) -> TextError {
    TextError::coded(error.code, span, error.message)
}

pub(super) fn operator(kind: Kind) -> &'static str {
    match kind {
        Kind::Plus => "+",
        Kind::Minus => "-",
        Kind::Star => "*",
        Kind::Slash => "/",
        Kind::Percent => "%",
        Kind::EqualEqual => "==",
        Kind::NotEqual => "!=",
        Kind::Less => "<",
        Kind::LessEqual => "<=",
        Kind::Greater => ">",
        Kind::GreaterEqual => ">=",
        Kind::AndAnd => "&&",
        Kind::OrOr => "||",
        Kind::Bang => "!",
        _ => "",
    }
}
