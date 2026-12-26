use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Number, Value};

use super::expression::{Numeric, evaluate_located};
use super::schema::{NodeFields, ROOT, Scalar, Shape};
use super::{ParamDecl, ParamValue, ResolvedRecipe, TemplateBudget, charge, invalid};
use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::metadata::RecordKind;
use crate::recipe::text::{
    PathSegment, TextError, TextResolveContext, TextSourceMap, decode, remap_material_slot,
};
use crate::recipe::{JointAuthoringDef, canonical};

#[derive(Clone, Copy)]
pub(in crate::recipe) enum Overrides<'a> {
    Typed(&'a BTreeMap<String, ParamValue>),
    Cli(&'a [(String, String)]),
}

impl Overrides<'_> {
    fn contains(self, name: &str) -> bool {
        match self {
            Self::Typed(values) => values.contains_key(name),
            Self::Cli(pairs) => pairs.iter().any(|(key, _)| key == name),
        }
    }

    pub(in crate::recipe) fn select_text(
        self,
        embedded: &mut BTreeMap<String, ParamValue>,
        declarations: BTreeMap<String, ParamDecl>,
        ledger: &mut ModelLedger,
        limits: &TemplateBudget,
        source_map: &TextSourceMap,
    ) -> Result<BTreeMap<String, ParamValue>, TextError> {
        merge_overrides(embedded, self, &declarations, ledger, limits)?;
        select_values(
            declarations,
            self,
            Overrides::Typed(embedded),
            ledger,
            limits,
            Some(source_map),
        )
    }
}

pub(in crate::recipe) fn resolve(
    bytes: &[u8],
    overrides: Overrides<'_>,
    ledger: &mut ModelLedger,
    limits: &TemplateBudget,
    legacy: bool,
) -> Result<ResolvedRecipe, ModelError> {
    let value = canonical::parse_raw(bytes, ledger)?;
    resolve_value(value, overrides, ledger, limits, legacy).map_err(TextError::into_model_error)
}

pub(in crate::recipe) fn resolve_text(
    mut value: Value,
    selected: BTreeMap<String, ParamValue>,
    ledger: &mut ModelLedger,
    limits: &TemplateBudget,
    material_slots: &[u32],
    context: TextResolveContext<'_>,
) -> Result<(ResolvedRecipe, usize), TextError> {
    let TextResolveContext {
        source_map,
        control,
        steps,
    } = context;
    let is_template = value
        .as_object_mut()
        .and_then(|root| root.remove("params"))
        .is_some();
    let mut resolver = Resolver {
        params: &selected,
        limits,
        limit_expansion: true,
        expanded: 0,
        substitutions: 0,
        steps,
        ledger,
        account_work: true,
        control,
        material_slots,
    };
    resolver
        .walk(&mut value, ROOT, false)
        .map_err(|error| error.locate(Some(source_map)))?;
    resolver.ledger.charge_work(resolver.steps - steps)?;
    let had_template_markers = is_template || resolver.substitutions != 0;
    let steps = resolver.steps;
    let recipe = decode::recipe(source_map, &value, ledger)?;
    Ok((
        ResolvedRecipe {
            recipe,
            resolved_params: selected,
            had_template_markers,
        },
        steps,
    ))
}

fn resolve_value(
    mut value: Value,
    overrides: Overrides<'_>,
    ledger: &mut ModelLedger,
    limits: &TemplateBudget,
    legacy: bool,
) -> Result<ResolvedRecipe, TextError> {
    let declarations = value
        .as_object_mut()
        .and_then(|object| object.remove("params"));
    let is_template = declarations.is_some();
    let mut decls = BTreeMap::new();
    if let Some(declarations) = declarations {
        let Value::Object(declarations) = declarations else {
            return Err(invalid("params must be an object").into());
        };
        if declarations.len() > limits.max_params {
            return Err(ModelError::new(
                ModelErrorKind::BudgetExceeded,
                "parameter declaration count exceeds limit",
            )
            .into());
        }
        for (name, declaration) in declarations {
            let decl = serde_json::from_value(declaration)
                .map_err(|err| invalid(format!("params.{name}: {err}")))?;
            decls.insert(name, decl);
        }
    }
    let selected = select_values(decls, overrides, overrides, ledger, limits, None)?;
    let mut resolver = Resolver {
        params: &selected,
        limits,
        limit_expansion: !legacy || is_template,
        expanded: 0,
        substitutions: 0,
        steps: 0,
        ledger,
        account_work: false,
        control: CsgControl::default(),
        material_slots: &[],
    };
    resolver
        .walk(&mut value, ROOT, false)
        .map_err(|error| error.locate(None))?;
    let had_template_markers = is_template || resolver.substitutions != 0;
    let recipe = canonical::finish(value)?;
    Ok(ResolvedRecipe {
        recipe,
        resolved_params: selected,
        had_template_markers,
    })
}

fn select_values(
    decls: BTreeMap<String, ParamDecl>,
    overrides: Overrides<'_>,
    effective_overrides: Overrides<'_>,
    ledger: &mut ModelLedger,
    limits: &TemplateBudget,
    source_map: Option<&TextSourceMap>,
) -> Result<BTreeMap<String, ParamValue>, TextError> {
    let mut selected = BTreeMap::new();
    let mut override_bytes = 0;
    match effective_overrides {
        Overrides::Typed(effective) => {
            for (name, value) in effective {
                charge_override(&mut override_bytes, name, value.byte_len(), limits)?;
                let locate = |error| match source_map {
                    Some(map) if !overrides.contains(name) => map.located_error(
                        error,
                        vec![
                            PathSegment::Key("overrides".into()),
                            PathSegment::Key(name.clone()),
                        ],
                        None,
                        false,
                    ),
                    _ => TextError::from(error),
                };
                let decl = declaration(&decls, name)?;
                ledger.charge_memory(name.len())?;
                ledger.charge_memory(value.byte_len())?;
                if source_map.is_some() {
                    ledger.charge_buffer(12, size_of::<(String, ParamValue, usize)>())?;
                }
                let value = match (source_map, decl.kind, value) {
                    (Some(_), super::ParamKind::Float, ParamValue::Float(number)) => {
                        ParamValue::Float(*number)
                    }
                    _ => value.clone().normalized_for(decl.kind),
                };
                check_override(decl, name, &value).map_err(locate)?;
                selected.insert(name.clone(), value);
            }
        }
        Overrides::Cli(pairs) => {
            for (name, raw) in pairs {
                charge_override(&mut override_bytes, name, raw.len(), limits)?;
                if selected.contains_key(name) {
                    return Err(duplicate_override(name).into());
                }
                let decl = declaration(&decls, name)?;
                ledger.charge_memory(name.len())?;
                ledger.charge_memory(raw.len())?;
                let value = parse_cli_override(decl, name, raw)?;
                check_override(decl, name, &value)?;
                selected.insert(name.clone(), value);
            }
        }
    }
    for (name, decl) in decls {
        if source_map.is_some() && !selected.contains_key(&name) {
            ledger.charge_buffer(12, size_of::<(String, ParamValue, usize)>())?;
        }
        selected.entry(name).or_insert(decl.default);
    }
    Ok(selected)
}

fn merge_overrides(
    embedded: &mut BTreeMap<String, ParamValue>,
    external: Overrides<'_>,
    decls: &BTreeMap<String, ParamDecl>,
    ledger: &mut ModelLedger,
    limits: &TemplateBudget,
) -> Result<(), TextError> {
    let mut bytes = 0;
    match external {
        Overrides::Typed(values) => {
            for (name, value) in values {
                charge_override(&mut bytes, name, value.byte_len(), limits)?;
                declaration(decls, name)?;
                ledger.charge_memory(value.byte_len())?;
                insert_override(embedded, name, value.clone(), ledger)?;
            }
        }
        Overrides::Cli(pairs) => {
            let entry_bytes = 12 * size_of::<(&str, usize)>();
            let mut seen = BTreeSet::new();
            for (name, raw) in pairs {
                charge_override(&mut bytes, name, raw.len(), limits)?;
                if seen.contains(name.as_str()) {
                    return Err(duplicate_override(name).into());
                }
                let decl = declaration(decls, name)?;
                ledger.charge_memory(entry_bytes)?;
                seen.insert(name.as_str());
                ledger.charge_memory(raw.len())?;
                let value = parse_cli_override(decl, name, raw)?;
                insert_override(embedded, name, value, ledger)?;
            }
            let seen_len = seen.len();
            drop(seen);
            ledger.release_memory(seen_len * entry_bytes);
        }
    }
    Ok(())
}

fn insert_override(
    overrides: &mut BTreeMap<String, ParamValue>,
    name: &str,
    value: ParamValue,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    if let Some(previous) = overrides.get_mut(name) {
        *previous = value;
    } else {
        ledger.charge_memory(name.len())?;
        ledger.charge_buffer(12, size_of::<(String, ParamValue, usize)>())?;
        overrides.insert(name.to_owned(), value);
    }
    Ok(())
}

fn parse_cli_override(decl: &ParamDecl, name: &str, raw: &str) -> Result<ParamValue, ModelError> {
    ParamValue::parse_cli_value(decl.kind, raw)
        .map_err(|error| at(error, &format!("params.{name}")))
}

fn duplicate_override(name: &str) -> ModelError {
    ModelError::new(
        ModelErrorKind::DuplicateName,
        format!("duplicate parameter override {name:?}"),
    )
}

fn declaration<'a>(
    decls: &'a BTreeMap<String, ParamDecl>,
    name: &str,
) -> Result<&'a ParamDecl, TextError> {
    decls
        .get(name)
        .ok_or_else(|| TextError::unknown_override(name))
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
    account_work: bool,
    control: CsgControl<'a>,
    material_slots: &'a [u32],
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
        material_selector: bool,
    ) -> Result<(), Box<ResolveError>> {
        if self.account_work {
            self.control.check()?;
            self.ledger.charge_work(1)?;
        }
        if let Some(object) = value.as_object()
            && let Some(scalar) = shape.marker_scalar(object)
        {
            return self
                .marker(value, scalar, material_selector)
                .map_err(|mut failure| {
                    if matches!(failure.site, ResolveSite::Value) {
                        failure.site = ResolveSite::Marker;
                    }
                    failure
                });
        }
        match value {
            Value::Object(object) => {
                self.bytes(2)?;
                let node = matches!(shape, Shape::Node).then(|| {
                    NodeFields::new(object.get("op").and_then(Value::as_str).unwrap_or_default())
                });
                if matches!(shape, Shape::Literal) && object.keys().any(|k| k.starts_with('$')) {
                    let mut error = Box::new(ResolveError::from(invalid(
                        "template marker is forbidden at this literal position",
                    )));
                    error.site = ResolveSite::Marker;
                    return Err(error);
                }
                // Resolve a templated joint discriminator before choosing the limits shape.
                // Its field and value are billed here, then skipped in the field walk.
                let resolved_kind = if shape == Shape::Record(RecordKind::KinematicJoint)
                    && let Some(kind) = object.get_mut("kind")
                    && kind
                        .as_object()
                        .is_some_and(|marker| marker.keys().any(|key| key.starts_with('$')))
                {
                    self.walk_field("kind", kind, Shape::Scalar(Scalar::String), false, false)?;
                    true
                } else {
                    false
                };
                let variant = shape.joint_variant(object);
                let mut needs_comma = resolved_kind;
                for (key, item) in object {
                    if resolved_kind && key == "kind" {
                        continue;
                    }
                    let child = match &node {
                        Some(node) => node.field(key),
                        None => shape.field(key, variant),
                    };
                    let material_selector = matches!(shape, Shape::Selector) && key == "material";
                    self.walk_field(key, item, child, material_selector, needs_comma)?;
                    needs_comma = true;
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
                    self.walk(item, child, false).map_err(|mut error| {
                        error.path.push(PathSegment::Index(index));
                        error
                    })?;
                }
            }
            Value::String(text) => self.string(text)?,
            Value::Number(number) => self.bytes(number.to_string().len())?,
            Value::Bool(flag) => self.bytes(if *flag { 4 } else { 5 })?,
            Value::Null => self.bytes(4)?,
        }
        if self.account_work && shape == Shape::Record(RecordKind::KinematicJoint) {
            self.validate_joint_settings(value)?;
        }
        Ok(())
    }

    #[inline(never)]
    fn validate_joint_settings(&mut self, value: &Value) -> Result<(), Box<ResolveError>> {
        if value.get("actuator").is_some_and(Value::is_object)
            || value.get("mimic").is_some_and(Value::is_object)
        {
            // Validate resolved settings while the joint's source path is still available.
            decode::charge_decode(self.ledger, value)?;
            if let Ok(joint) = JointAuthoringDef::deserialize(value) {
                joint.validate_settings()?;
            }
        }
        Ok(())
    }

    fn walk_field(
        &mut self,
        key: &str,
        value: &mut Value,
        shape: Shape,
        material_selector: bool,
        needs_comma: bool,
    ) -> Result<(), Box<ResolveError>> {
        self.bytes(1 + usize::from(needs_comma))?;
        self.string(key)?;
        self.walk(value, shape, material_selector)
            .map_err(|mut error| {
                error.path.push(PathSegment::Key(key.to_owned()));
                error
            })
    }

    #[inline(never)]
    fn marker(
        &mut self,
        value: &mut Value,
        scalar: Scalar,
        material_selector: bool,
    ) -> Result<(), Box<ResolveError>> {
        let object = value.as_object().expect("marker object");
        if object.len() != 1 {
            return Err(Box::new(
                invalid("scalar marker must contain exactly one key").into(),
            ));
        }
        let (key, text) = object.iter().next().expect("one marker key");
        let text = text
            .as_str()
            .ok_or_else(|| invalid("scalar marker value must be a string"))?;
        if !matches!(key.as_str(), "$param" | "$expr") {
            return Err(Box::new(
                invalid(format!("unknown scalar marker {key:?}")).into(),
            ));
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
        let mut result = match key.as_str() {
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
                evaluate_located(
                    text,
                    self.params,
                    self.limits,
                    &mut self.steps,
                    matches!(scalar, Scalar::U64),
                )
                .map_err(|(error, expression_offset, code)| {
                    Box::new(ResolveError {
                        site: ResolveSite::Expression {
                            offset: expression_offset,
                            code,
                        },
                        ..ResolveError::from(error)
                    })
                })?,
                scalar,
            )?,
            _ => unreachable!(),
        };
        self.bytes(match &mut result {
            Value::Number(number) => {
                if material_selector {
                    remap_material_slot(number, self.material_slots);
                }
                number.to_string().len()
            }
            Value::Bool(true) => 4,
            Value::Bool(false) => 5,
            _ => unreachable!(),
        })?;
        *value = result;
        Ok(())
    }
}

struct ResolveError {
    error: ModelError,
    path: Vec<PathSegment>,
    site: ResolveSite,
}

enum ResolveSite {
    Value,
    Marker,
    Expression {
        offset: usize,
        code: Option<&'static str>,
    },
}

impl From<ModelError> for ResolveError {
    fn from(error: ModelError) -> Self {
        Self {
            error,
            path: Vec::new(),
            site: ResolveSite::Value,
        }
    }
}

impl From<ModelError> for Box<ResolveError> {
    fn from(error: ModelError) -> Self {
        Self::new(ResolveError::from(error))
    }
}

impl ResolveError {
    fn locate(mut self, source_map: Option<&TextSourceMap>) -> TextError {
        self.path.reverse();
        if !matches!(self.site, ResolveSite::Value) {
            let mut path = String::from("$");
            for segment in &self.path {
                match segment {
                    PathSegment::Key(key) => {
                        path.push('.');
                        path.push_str(key);
                    }
                    PathSegment::Index(index) => {
                        use std::fmt::Write;
                        write!(path, "[{index}]").expect("writing to String");
                    }
                }
            }
            self.error = at(self.error, &path);
        }
        let (offset, code) = match self.site {
            ResolveSite::Expression { offset, code } => (Some(offset), code),
            _ => (None, None),
        };
        let error = match source_map {
            Some(map) => map.located_error(self.error, self.path, offset, false),
            None => self.error.into(),
        };
        match code {
            Some(code) => error.with_code(code),
            None => error,
        }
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
