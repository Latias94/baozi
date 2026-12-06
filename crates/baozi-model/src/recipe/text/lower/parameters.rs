use super::*;
use crate::recipe::text::{decode, units};
use crate::recipe::{ParamDecl, ParamKind};

impl<'a> Lowerer<'a, '_> {
    pub(super) fn hoist(
        &mut self,
        statements: &'a [Item<Statement>],
        root: &mut Map<String, Json>,
        external: Overrides<'_>,
    ) -> Result<BTreeMap<String, ParamValue>, TextError> {
        self.hoist_items(statements)?;
        let mut embedded = BTreeMap::new();
        for item in statements {
            self.control.check()?;
            match item {
                Item::Entry(Statement::Named {
                    collection: "params",
                    name,
                    value,
                }) => {
                    let key = self.name(*name)?;
                    let rule = Rule::Parameter(self.parameters[&key]);
                    self.named(root, "params", key, Some(name.span), value, rule)?;
                }
                Item::Entry(Statement::Params(value)) => self.params(root, value)?,
                Item::Entry(Statement::Override { name, value }) => {
                    self.param_override(&mut embedded, *name, value)?;
                }
                _ => {}
            }
        }
        let mut declarations = BTreeMap::new();
        if let Some(params) = root.get("params").and_then(Json::as_object) {
            check_limit(
                params.len(),
                self.template_limits.max_params,
                "parameter declarations",
            )?;
            for (name, value) in params {
                self.control.check()?;
                decode::charge_decode(self.ledger, value)?;
                let decl = decode::declaration(&self.map, name, value)?;
                let ty = match decl.kind {
                    ParamKind::Float => Ty::Number(dimension_type(self.parameters[name])),
                    ParamKind::Int => Ty::Int,
                    ParamKind::Uint => Ty::Uint,
                    ParamKind::Bool => Ty::Bool,
                    ParamKind::String => Ty::String,
                };
                charge_map_entry::<String, Ty>(self.ledger)?;
                charge_map_entry::<String, ParamDecl>(self.ledger)?;
                let key = self.copy_string(name)?;
                self.param_types.insert(key, ty);
                declarations.insert(self.copy_string(name)?, decl);
            }
        }
        let mut cli = BTreeMap::new();
        let overrides = match external {
            Overrides::Cli(pairs) => {
                let mut bytes = 0usize;
                for (name, raw) in pairs {
                    self.control.check()?;
                    bytes = bytes
                        .checked_add(name.len())
                        .and_then(|n| n.checked_add(raw.len()))
                        .ok_or_else(overflow)?;
                    check_limit(
                        bytes,
                        self.template_limits.max_override_bytes,
                        "override bytes",
                    )?;
                    if cli.contains_key(name) {
                        return Err(ModelError::new(
                            ModelErrorKind::DuplicateName,
                            format!("duplicate parameter override {name:?}"),
                        )
                        .into());
                    }
                    let declaration = declarations.get(name).ok_or_else(|| {
                        ModelError::new(
                            ModelErrorKind::InvalidRecipe,
                            format!("params.{name}: unknown parameter override"),
                        )
                    })?;
                    self.ledger.charge_memory(raw.len())?;
                    let value = if declaration.kind == ParamKind::Float {
                        parse_cli_float(raw, self.parameters[name], self.ledger)
                    } else {
                        ParamValue::parse_cli_value(declaration.kind, raw)
                    }
                    .map_err(|mut error| {
                        error.message = format!("params.{name}: {}", error.message);
                        error
                    })?;
                    charge_map_entry::<String, ParamValue>(self.ledger)?;
                    let key = self.copy_string(name)?;
                    cli.insert(key, value);
                }
                Overrides::Typed(&cli)
            }
            typed => typed,
        };
        self.selected = overrides.select_text(
            &mut embedded,
            declarations,
            self.ledger,
            self.template_limits,
            &self.map,
        )?;
        Ok(embedded)
    }

    pub(super) fn collect_parameters(
        &mut self,
        statements: &[Item<Statement>],
    ) -> Result<(), TextError> {
        for item in statements {
            match item {
                Item::Entry(Statement::Named {
                    collection: "params",
                    name,
                    value,
                }) => {
                    let key = self.name(*name)?;
                    self.declare_parameter(key, name.span, value)?;
                }
                Item::Entry(Statement::Params(value)) => {
                    let Form::Record(fields) = &value.kind else {
                        unreachable!()
                    };
                    for field in fields {
                        let (key, span) = self.key(field, &field.value)?;
                        self.declare_parameter(key, span, &field.value)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn declare_parameter(
        &mut self,
        name: String,
        span: TextSpan,
        declaration: &Value,
    ) -> Result<(), TextError> {
        let Form::Record(fields) = &declaration.kind else {
            return Err(TextError::invalid(
                declaration.span,
                "expected a parameter declaration record",
            ));
        };
        let declared = fields.iter().find_map(|field| {
            let key = match field.key {
                Key::Fixed(key) => key,
                Key::Token(key) => key.text(self.source),
            };
            match (&field.value.kind, key) {
                (Form::Scalar(token), "type" | "\"type\"") => match token.text(self.source) {
                    "length" | "\"length\"" => Some(Dimension::Length),
                    "angle" | "\"angle\"" => Some(Dimension::Angle),
                    _ => None,
                },
                _ => None,
            }
        });
        let mut dimension = declared.unwrap_or(Dimension::Other);
        for field in fields {
            let Form::Number { token, .. } = &field.value.kind else {
                continue;
            };
            let (key, _) = self.key(field, &field.value)?;
            if matches!(key.as_str(), "default" | "min" | "max") {
                let (_, unit) = units::split(token.text(self.source))
                    .map_err(|error| TextError::at(error, token.span))?;
                if let Some(unit) = unit {
                    if dimension == Dimension::Other {
                        dimension = unit.dimension();
                    } else {
                        units::check(unit, dimension)
                            .map_err(|error| TextError::at(error, token.span))?;
                    }
                }
            }
        }
        match self.parameters.entry(name) {
            Entry::Occupied(old) => Err(duplicate(old.key(), span)),
            Entry::Vacant(entry) => {
                charge_map_entry::<String, Dimension>(self.ledger)?;
                entry.insert(dimension);
                Ok(())
            }
        }
    }

    pub(super) fn params(
        &mut self,
        root: &mut Map<String, Json>,
        value: &Value,
    ) -> Result<(), TextError> {
        let Form::Record(fields) = &value.kind else {
            unreachable!()
        };
        let id = self.map.key(0, "params", self.ledger)?;
        self.origin(id, value.span, None)?;
        self.collection(root, "params", Json::Object(Map::new()))?;
        for field in fields {
            let (key, span) = self.key(field, &field.value)?;
            let rule = Rule::Parameter(self.parameters[&key]);
            self.named(root, "params", key, Some(span), &field.value, rule)?;
        }
        Ok(())
    }

    pub(super) fn param_override(
        &mut self,
        overrides: &mut BTreeMap<String, ParamValue>,
        name: Token,
        value: &Value,
    ) -> Result<(), TextError> {
        let key = self.name(name)?;
        let dimension =
            self.parameters.get(&key).copied().ok_or_else(|| {
                TextError::invalid(name.span, format!("unknown parameter {key:?}"))
            })?;
        if overrides.contains_key(&key) {
            return Err(duplicate(&key, name.span));
        }
        let parent = self.map.key(0, "overrides", self.ledger)?;
        let id = self.map.key(parent, &key, self.ledger)?;
        self.origin(id, value.span, Some(name.span))?;
        let lowered = match &value.kind {
            Form::Call(func, args) => {
                let [arg] = args.as_slice() else {
                    return Err(TextError::invalid(
                        value.span,
                        "typed override expects one argument",
                    ));
                };
                self.typed_value(func.text(self.source), arg, dimension)?
            }
            _ => self.override_scalar(value, dimension)?,
        };
        charge_map_entry::<String, ParamValue>(self.ledger)?;
        overrides.insert(key, lowered);
        Ok(())
    }

    fn typed_value(
        &mut self,
        kind: &str,
        value: &Value,
        dimension: Dimension,
    ) -> Result<ParamValue, TextError> {
        let mismatch =
            || TextError::invalid(value.span, format!("expected a {kind} override literal"));
        Ok(match (kind, &value.kind) {
            ("int" | "uint" | "float", Form::Number { token, negative }) => {
                let (digits, unit) = units::split(token.text(self.source))
                    .map_err(|error| TextError::at(error, value.span))?;
                if let Some(unit) = unit {
                    units::check(unit, dimension)
                        .map_err(|error| TextError::at(error, value.span))?;
                }
                match kind {
                    "float" => {
                        let number = units::decimal(digits, *negative, unit, self.ledger)
                            .map_err(|error| TextError::at(error, value.span))?;
                        if number == 0.0 && nonzero_significand(digits) {
                            return Err(TextError::invalid(
                                value.span,
                                "float literal underflows to zero",
                            ));
                        }
                        ParamValue::Float(number)
                    }
                    "uint" if unit.is_none() && !negative => {
                        ParamValue::Uint(digits.parse().map_err(|_| mismatch())?)
                    }
                    "int" if unit.is_none() => {
                        let digits = i128::from(digits.parse::<u64>().map_err(|_| mismatch())?);
                        let signed = i64::try_from(if *negative { -digits } else { digits })
                            .map_err(|_| mismatch())?;
                        ParamValue::Int(signed)
                    }
                    _ => return Err(mismatch()),
                }
            }
            ("bool" | "string", _) => {
                let result = self.override_scalar(value, dimension)?;
                match (&result, kind) {
                    (ParamValue::Bool(_), "bool") | (ParamValue::String(_), "string") => result,
                    _ => return Err(mismatch()),
                }
            }
            _ => return Err(mismatch()),
        })
    }

    fn override_scalar(
        &mut self,
        value: &Value,
        dimension: Dimension,
    ) -> Result<ParamValue, TextError> {
        let raw = match value.kind {
            Form::Scalar(token) => self.scalar(token)?,
            Form::Number { token, negative } => {
                self.check_unit(token, dimension)?;
                Json::Number(
                    units::number(token.text(self.source), negative, self.ledger)
                        .map_err(|error| TextError::at(error, value.span))?,
                )
            }
            _ => {
                return Err(TextError::invalid(
                    value.span,
                    "override must be a scalar literal",
                ));
            }
        };
        Ok(match raw {
            Json::String(s) => ParamValue::String(s),
            Json::Bool(flag) => ParamValue::Bool(flag),
            Json::Number(n) if n.is_i64() => ParamValue::Int(n.as_i64().expect("signed integer")),
            Json::Number(n) if n.is_u64() => {
                ParamValue::Uint(n.as_u64().expect("unsigned integer"))
            }
            Json::Number(n) => ParamValue::Float(n.as_f64().expect("finite float")),
            _ => return Err(TextError::invalid(value.span, "override cannot be null")),
        })
    }

    fn hoist_items(&mut self, statements: &'a [Item<Statement>]) -> Result<(), TextError> {
        self.collect_parameters(statements)?;
        for item in statements {
            self.control.check()?;
            match item {
                Item::Entry(Statement::Callable(callable)) => {
                    let name = callable.name.text(self.source);
                    if name.contains("__") || !super::super::lexer::plain_ident(name) {
                        return Err(TextError::invalid(
                            callable.name.span,
                            "callable name must be a plain identifier without `__`",
                        ));
                    }
                    if self.callables.contains_key(name) {
                        return Err(duplicate(name, callable.name.span));
                    }
                    charge_map_entry::<&str, &Callable>(self.ledger)?;
                    self.callables.insert(name, callable);
                }
                Item::Entry(Statement::Define { name, .. }) => {
                    let raw = name.text(self.source);
                    if !raw.contains(['{', '}']) {
                        let key = self.name(*name)?;
                        if !self.authored_defs.contains_key(&key) {
                            charge_map_entry::<String, TextSpan>(self.ledger)?;
                            self.authored_defs.insert(key, name.span);
                        }
                    }
                }
                Item::Entry(Statement::Named {
                    collection: "materials",
                    name,
                    ..
                }) if !name.text(self.source).contains(['{', '}']) => {
                    let key = self.name(*name)?;
                    if !self.authored_materials.contains_key(&key) {
                        charge_map_entry::<String, TextSpan>(self.ledger)?;
                        self.authored_materials.insert(key, name.span);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

pub(super) fn dimension_type(dimension: Dimension) -> Dim {
    match dimension {
        Dimension::Length => Dim::LENGTH,
        Dimension::Angle => Dim::ANGLE,
        Dimension::Other => Dim::FLOAT,
    }
}

fn nonzero_significand(raw: &str) -> bool {
    raw.split_once(['e', 'E'])
        .map_or(raw, |(digits, _)| digits)
        .bytes()
        .any(|digit| matches!(digit, b'1'..=b'9'))
}

fn parse_cli_float(
    raw: &str,
    dimension: Dimension,
    ledger: &mut ModelLedger,
) -> Result<ParamValue, ModelError> {
    let (raw, negative) = raw
        .strip_prefix('-')
        .map_or((raw, false), |digits| (digits, true));
    let (digits, unit) = units::split(raw)?;
    if let Some(unit) = unit {
        units::check(unit, dimension)?;
    }
    let number = units::decimal(digits, negative, unit, ledger)?;
    if number == 0.0 && nonzero_significand(digits) {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRecipe,
            "float literal underflows to zero",
        ));
    }
    Ok(ParamValue::Float(number))
}
