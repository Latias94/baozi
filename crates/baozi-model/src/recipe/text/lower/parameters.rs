use super::*;
use crate::recipe::text::units;

impl Lowerer<'_, '_> {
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
        let mut dimension = Dimension::Other;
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
            let rule = Rule::Record(Record::Parameter(self.parameters[&key]));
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
                    "float" => ParamValue::Float(
                        units::decimal(digits, *negative, unit, self.ledger)
                            .map_err(|error| TextError::at(error, value.span))?,
                    ),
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

    pub(super) fn channel_dimension(&mut self, fields: &[Field]) -> Result<Dimension, TextError> {
        let mut channel = None;
        for field in fields {
            let (key, _) = self.key(field, &field.value)?;
            if key == "channel" {
                channel = Some(&field.value.kind);
                break;
            }
        }
        let kind = match channel {
            Some(Form::Tagged(token, _)) => token.text(self.source),
            Some(Form::Record(fields)) => {
                for field in fields {
                    let (key, _) = self.key(field, &field.value)?;
                    if key == "kind"
                        && let Form::Scalar(token) = field.value.kind
                    {
                        let kind = self.name(token)?;
                        return Ok(channel_units(&kind));
                    }
                }
                ""
            }
            _ => "",
        };
        Ok(channel_units(kind))
    }
}

fn channel_units(kind: &str) -> Dimension {
    match kind {
        "rotate" => Dimension::Angle,
        "translate" => Dimension::Length,
        _ => Dimension::Other,
    }
}
