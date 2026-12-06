use std::collections::BTreeMap;

use serde_json::{Number, Value};

use super::expression::{Numeric, evaluate};
use super::schema::{NodeFields, ROOT, Scalar, Shape};
use super::{ParamDecl, ParamValue, ResolvedRecipe, TemplateBudget, charge, invalid};
use crate::budget::{ModelBudget, ModelLedger};
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::canonical;

pub(in crate::recipe) enum Overrides<'a> {
    Typed(&'a BTreeMap<String, ParamValue>),
    Cli(&'a [(String, String)]),
}

pub(in crate::recipe) fn resolve(
    bytes: &[u8],
    overrides: Overrides<'_>,
    budget: &ModelBudget,
    limits: &TemplateBudget,
    legacy: bool,
) -> Result<ResolvedRecipe, ModelError> {
    let mut ledger = ModelLedger::new(budget);
    let mut value = canonical::parse_raw(bytes, &mut ledger)?;
    let declarations = value
        .as_object_mut()
        .and_then(|object| object.remove("params"));
    let is_template = declarations.is_some();
    let mut decls = BTreeMap::new();
    if let Some(declarations) = declarations {
        let Value::Object(declarations) = declarations else {
            return Err(invalid("params must be an object"));
        };
        if declarations.len() > limits.max_params {
            return Err(ModelError::new(
                ModelErrorKind::BudgetExceeded,
                "parameter declaration count exceeds limit",
            ));
        }
        for (name, declaration) in declarations {
            let decl: ParamDecl = serde_json::from_value(declaration)
                .map_err(|err| invalid(format!("params.{name}: {err}")))?;
            decls.insert(name, decl);
        }
    }
    let mut selected = BTreeMap::new();
    let mut override_bytes = 0;
    match overrides {
        Overrides::Typed(overrides) => {
            for (name, value) in overrides {
                charge_override(&mut override_bytes, name, value.byte_len(), limits)?;
                let decl = declaration(&decls, name)?;
                ledger.charge_memory(name.len())?;
                ledger.charge_memory(value.byte_len())?;
                let value = value.clone().normalized_for(decl.kind);
                check_override(decl, name, &value)?;
                selected.insert(name.clone(), value);
            }
        }
        Overrides::Cli(pairs) => {
            for (name, raw) in pairs {
                charge_override(&mut override_bytes, name, raw.len(), limits)?;
                if selected.contains_key(name) {
                    return Err(ModelError::new(
                        ModelErrorKind::DuplicateName,
                        format!("duplicate parameter override {name:?}"),
                    ));
                }
                let decl = declaration(&decls, name)?;
                ledger.charge_memory(name.len())?;
                ledger.charge_memory(raw.len())?;
                let value = ParamValue::parse_cli_value(decl.kind, raw)
                    .map_err(|e| at(e, &format!("params.{name}")))?;
                check_override(decl, name, &value)?;
                selected.insert(name.clone(), value);
            }
        }
    }
    for (name, decl) in decls {
        selected.entry(name).or_insert(decl.default);
    }
    let mut resolver = Resolver {
        params: &selected,
        limits,
        limit_expansion: !legacy || is_template,
        expanded: 0,
        substitutions: 0,
        steps: 0,
        ledger: &mut ledger,
    };
    resolver.walk(&mut value, ROOT, &mut String::from("$"))?;
    let had_template_markers = is_template || resolver.substitutions != 0;
    let recipe = canonical::finish(value)?;
    Ok(ResolvedRecipe {
        recipe,
        resolved_params: selected,
        had_template_markers,
    })
}

fn declaration<'a>(
    decls: &'a BTreeMap<String, ParamDecl>,
    name: &str,
) -> Result<&'a ParamDecl, ModelError> {
    decls
        .get(name)
        .ok_or_else(|| invalid(format!("params.{name}: unknown parameter override")))
}

fn check_override(decl: &ParamDecl, name: &str, value: &ParamValue) -> Result<(), ModelError> {
    decl.validate_value(value)
        .map_err(|e| at(e, &format!("params.{name}")))
}

fn charge_override(
    used: &mut usize,
    name: &str,
    len: usize,
    limits: &TemplateBudget,
) -> Result<(), ModelError> {
    charge(
        used,
        name.len(),
        limits.max_override_bytes,
        "override bytes",
    )?;
    charge(used, len, limits.max_override_bytes, "override bytes")
}

fn at(mut error: ModelError, path: &str) -> ModelError {
    error.message = format!("{path}: {}", error.message);
    error
}

struct Resolver<'a> {
    params: &'a BTreeMap<String, ParamValue>,
    limits: &'a TemplateBudget,
    limit_expansion: bool,
    expanded: usize,
    substitutions: usize,
    steps: usize,
    ledger: &'a mut ModelLedger,
}

impl Resolver<'_> {
    fn bytes(&mut self, count: usize) -> Result<(), ModelError> {
        charge(
            &mut self.expanded,
            count,
            if self.limit_expansion {
                self.limits.max_expanded_bytes
            } else {
                usize::MAX
            },
            "expanded recipe bytes",
        )
    }

    fn string(&mut self, text: &str) -> Result<(), ModelError> {
        self.bytes(2)?;
        for byte in text.bytes() {
            self.bytes(match byte {
                b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 8 | 12 => 2,
                0..=31 => 6,
                _ => 1,
            })?;
        }
        Ok(())
    }

    fn walk(
        &mut self,
        value: &mut Value,
        shape: Shape,
        path: &mut String,
    ) -> Result<(), ModelError> {
        if let Some(object) = value.as_object()
            && let Some(scalar) = shape.marker_scalar(object)
        {
            return self.marker(value, scalar).map_err(|e| at(e, path));
        }
        match value {
            Value::Object(object) => {
                self.bytes(2)?;
                let node = matches!(shape, Shape::Node).then(|| {
                    NodeFields::new(object.get("op").and_then(Value::as_str).unwrap_or_default())
                });
                if matches!(shape, Shape::Literal) && object.keys().any(|k| k.starts_with('$')) {
                    return Err(at(
                        invalid("template marker is forbidden at this literal position"),
                        path,
                    ));
                }
                for (index, (key, item)) in object.iter_mut().enumerate() {
                    self.bytes(1 + usize::from(index != 0))?;
                    self.string(key)?;
                    let len = path.len();
                    path.push('.');
                    path.push_str(key);
                    let child = match &node {
                        Some(node) => node.field(key),
                        None => shape.field(key),
                    };
                    self.walk(item, child, path)?;
                    path.truncate(len);
                }
            }
            Value::Array(array) => {
                self.bytes(2)?;
                let child = match shape {
                    Shape::Array(child) => *child,
                    _ => Shape::Literal,
                };
                for (index, item) in array.iter_mut().enumerate() {
                    self.bytes(usize::from(index != 0))?;
                    let len = path.len();
                    use std::fmt::Write;
                    write!(path, "[{index}]").expect("writing to String");
                    self.walk(item, child, path)?;
                    path.truncate(len);
                }
            }
            Value::String(text) => self.string(text)?,
            Value::Number(number) => self.bytes(number.to_string().len())?,
            Value::Bool(flag) => self.bytes(if *flag { 4 } else { 5 })?,
            Value::Null => self.bytes(4)?,
        }
        Ok(())
    }

    fn marker(&mut self, value: &mut Value, scalar: Scalar) -> Result<(), ModelError> {
        let object = value.as_object().expect("marker object");
        if object.len() != 1 {
            return Err(invalid("scalar marker must contain exactly one key"));
        }
        let (key, text) = object.iter().next().expect("one marker key");
        let text = text
            .as_str()
            .ok_or_else(|| invalid("scalar marker value must be a string"))?;
        if !matches!(key.as_str(), "$param" | "$expr") {
            return Err(invalid(format!("unknown scalar marker {key:?}")));
        }
        // Legacy documents are exempt until a real marker makes them templates.
        self.limit_expansion = true;
        self.bytes(0)?;
        charge(
            &mut self.substitutions,
            1,
            self.limits.max_substitutions,
            "template substitutions",
        )?;
        let result = match key.as_str() {
            "$param" => {
                let param = self
                    .params
                    .get(text)
                    .ok_or_else(|| invalid(format!("unknown parameter {text:?}")))?;
                match (scalar, param) {
                    (Scalar::String, ParamValue::String(text)) => {
                        self.string(text)?;
                        self.ledger.charge_memory(text.len())?;
                        *value = Value::String(text.clone());
                        return Ok(());
                    }
                    (Scalar::Bool, ParamValue::Bool(flag)) => Value::Bool(*flag),
                    _ => number(Numeric::from_param(param)?, scalar)?,
                }
            }
            "$expr" => number(
                evaluate(
                    text,
                    self.params,
                    self.limits,
                    &mut self.steps,
                    matches!(scalar, Scalar::U64),
                )?,
                scalar,
            )?,
            _ => unreachable!(),
        };
        self.bytes(match &result {
            Value::Number(n) => n.to_string().len(),
            Value::Bool(true) => 4,
            Value::Bool(false) => 5,
            _ => unreachable!(),
        })?;
        *value = result;
        Ok(())
    }
}

fn number(n: Numeric, scalar: Scalar) -> Result<Value, ModelError> {
    match scalar {
        Scalar::Float | Scalar::Float32 => {
            let value = n.float()?;
            if matches!(scalar, Scalar::Float32) && !(value as f32).is_finite() {
                return Err(invalid("float cannot be narrowed to finite f32"));
            }
            Number::from_f64(value)
                .map(Value::Number)
                .ok_or_else(|| invalid("expected finite float"))
        }
        Scalar::U32 | Scalar::U64 | Scalar::Usize => {
            let integer = match n {
                Numeric::Int(n) => u64::try_from(n).ok(),
                Numeric::Uint(n) => Some(n),
                Numeric::Float(n) if n >= 0.0 && n.fract() == 0.0 && n < 2.0_f64.powi(64) => {
                    Some(n as u64)
                }
                _ => None,
            }
            .ok_or_else(|| invalid("expected exact nonnegative integer"))?;
            if (matches!(scalar, Scalar::U32) && u32::try_from(integer).is_err())
                || (matches!(scalar, Scalar::Usize) && usize::try_from(integer).is_err())
            {
                return Err(invalid("integer is outside target range"));
            }
            Ok(Value::from(integer))
        }
        _ => Err(invalid("numeric parameter cannot replace this scalar type")),
    }
}
