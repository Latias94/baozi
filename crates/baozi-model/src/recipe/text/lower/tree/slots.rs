use super::*;
use crate::recipe::metadata::{BareNameRule, FieldShape, MarkerPermission, ValueDimension};
use crate::recipe::text::modules::Export;
use crate::recipe::text::units;

impl Lowerer<'_, '_> {
    pub(super) fn leaf(&mut self, value: &Value, rule: Rule, id: usize) -> Result<Json, TextError> {
        let span = value.span;
        if let Some(message) = sugar::texture_slot_hint(rule.record_kind(), value, self.source) {
            return Err(TextError::coded("bzi.type_mismatch", span, message));
        }
        if let Rule::TextureFactor(factor) = rule {
            let value = self
                .eval(value)?
                .coerce(&Ty::Number(Dim::FLOAT))
                .map_err(|error| super::super::eval::typed_error(span, error))?;
            let Val::Number(amount) = value.value else {
                unreachable!("float factor")
            };
            let scalar = Json::from(factor.thousandths(amount, span)?);
            self.json_bytes.value(&scalar)?;
            return Ok(scalar);
        }
        if rule.slot().is_some_and(sugar::axis_slot)
            && let Some(axis) = sugar::signed_axis(value, self.source)
        {
            self.ledger.charge_buffer(3, size_of::<Json>())?;
            let scalar = Json::Array(axis.into_iter().map(Json::from).collect());
            self.json_bytes.value(&scalar)?;
            return Ok(scalar);
        }
        if rule.is_frame_spec() {
            let scalar = if matches!(value.kind, Form::Scalar(token) if token.kind == Kind::Ident && token.text(self.source) == "null")
            {
                Json::Null
            } else {
                let evaluated = self.eval(value)?;
                let Val::Frame(frame) = evaluated.value else {
                    return Err(TextError::coded(
                        "bzi.type_mismatch",
                        span,
                        "expected a frame value",
                    ));
                };
                self.map.set_face_span(id, frame.face_span);
                frame.json
            };
            self.json_bytes.value(&scalar)?;
            return Ok(scalar);
        }
        let scalar = match &value.kind {
            Form::Scalar(token)
                if rule.record_kind() == Some(Record::Attach)
                    && token.kind == Kind::Ident
                    && token.text(self.source) == "on_top" =>
            {
                return self.on_top_literal(token.span, id);
            }
            Form::Scalar(token) => {
                let file = self.modules.file_at(span);
                let bare = rule.bare_name();
                if token.kind == Kind::String {
                    let name = self.name(*token)?;
                    if matches!(
                        (bare, self.modules.export(file, &name)),
                        (BareNameRule::MaterialRef, Some(Export::Material))
                            | (BareNameRule::TextureRef, Some(Export::Texture))
                    ) {
                        Json::String(self.module_asset_name(file, &name, span)?)
                    } else {
                        Json::String(name)
                    }
                } else {
                    let name = token.text(self.source);
                    match bare {
                        BareNameRule::TextLiteral
                        | BareNameRule::SkeletonRef
                        | BareNameRule::TextureRef
                            if self.has_string_binding(name, span)
                                || self.is_value_path(name, span)
                                || bare == BareNameRule::TextureRef
                                    && self.modules.export(file, name) == Some(Export::Texture) =>
                        {
                            let evaluated = self.eval(value)?;
                            self.typed_json(evaluated, rule, span)?
                        }
                        BareNameRule::TextLiteral | BareNameRule::EnumToken => {
                            if matches!(name, "true" | "false" | "null") {
                                self.scalar(*token)?
                            } else {
                                Json::String(self.name(*token)?)
                            }
                        }
                        BareNameRule::DefRef | BareNameRule::MaterialRef => {
                            let field_ty = if bare == BareNameRule::DefRef {
                                Ty::Shape
                            } else {
                                Ty::Material
                            };
                            if matches!(name, "true" | "false" | "null") {
                                self.scalar(*token)?
                            } else if self.is_value_path(name, span) || file != 0 {
                                let value = self.eval(value)?;
                                self.typed_json(value, rule, span)?
                            } else {
                                let key = self.name(*token)?;
                                if let Some(value) = self.binding(&key, span)?
                                    && value.ty == field_ty
                                {
                                    self.typed_json(value, rule, span)?
                                } else {
                                    Json::String(key)
                                }
                            }
                        }
                        BareNameRule::SkeletonRef | BareNameRule::TextureRef => {
                            self.scalar(*token)?
                        }
                        BareNameRule::ValueExpr
                            if rule.width() != Some(ScalarWidth::String)
                                && self.loop_value(name).is_some() =>
                        {
                            self.scalar(*token)?
                        }
                        BareNameRule::ValueExpr
                            if rule.width().is_some()
                                || matches!(
                                    rule.shape(),
                                    Some(
                                        FieldShape::FixedArray { .. }
                                            | FieldShape::Array(_)
                                            | FieldShape::Record(
                                                Record::Profile | Record::Path | Record::Placement
                                            )
                                    )
                                ) =>
                        {
                            if name == "null" {
                                Json::Null
                            } else {
                                let value = self.eval(value)?;
                                self.typed_json(value, rule, span)?
                            }
                        }
                        _ => self.scalar(*token)?,
                    }
                }
            }
            Form::Number { token, negative } => {
                let text = token.text(self.source);
                let dim = rule
                    .physical_dim()
                    .or_else(|| match rule.value_dimension() {
                        ValueDimension::AreaSquareMeters => Some(Dim::AREA),
                        ValueDimension::Seconds => Some(Dim::TIME),
                        _ => None,
                    });
                let (digits, unit) =
                    units::split(text).map_err(|error| TextError::at(error, span))?;
                if let (Some(dim), Some(unit)) = (dim, unit) {
                    if matches!(rule, Rule::Physical(..))
                        && unit.dim() == dim
                        && let Some(number) = units::si_radian_literal(digits, *negative, unit)
                            .map_err(|error| TextError::at(error, span))?
                    {
                        Json::Number(number)
                    } else {
                        if dim == Dim::AREA && rule.physical_dim().is_none() {
                            units::check_dim(unit, dim)
                                .map_err(|error| TextError::at(error, span))?;
                        }
                        let evaluated = self.eval(value)?;
                        self.typed_json(evaluated, rule, span)?
                    }
                } else {
                    if let Some(unit) = unit {
                        units::check(unit, rule.dimension())
                            .map_err(|error| TextError::at(error, span))?;
                    }
                    units::number(text, *negative, self.ledger)
                        .map(Json::Number)
                        .map_err(|error| TextError::at(error, span))?
                }
            }
            Form::Call(name, args)
                if !(rule.record_kind() == Some(Record::Path)
                    && self.callable(*name).is_some())
                    && rule
                        .record_kind()
                        .and_then(|record| sugar::value_layouts(record, name.text(self.source)))
                        .is_some() =>
            {
                return self.value_call(*name, args, rule, id);
            }
            Form::Param(token) => {
                self.marker_allowed(rule, span, false)?;
                if token.kind == Kind::Ident
                    && let Some(index) = self.loop_value(token.text(self.source))
                {
                    iteration_json(index)
                } else {
                    self.json_bytes.add(2)?;
                    self.json_bytes.field("$param", false)?;
                    let name = Json::String(self.name(*token)?);
                    self.json_bytes.value(&name)?;
                    let mut object = Map::new();
                    self.insert_fixed(&mut object, "$param", name)?;
                    return Ok(Json::Object(object));
                }
            }
            Form::Expr(range) => {
                self.marker_allowed(rule, span, true)?;
                return self.expression(range.clone(), rule.dimension(), id, span);
            }
            _ => {
                let evaluated = self.eval(value)?;
                self.typed_json(evaluated, rule, span)?
            }
        };
        let scalar = match scalar {
            Json::String(tag) if rule.has_default_payload(&tag) => {
                self.json_bytes.add(4)?;
                self.json_bytes.field(&tag, false)?;
                let id = self.map.key(id, &tag, self.ledger)?;
                self.origin(id, span, Some(span))?;
                let mut value = Map::new();
                self.insert(&mut value, tag, Json::Object(Map::new()))?;
                return Ok(Json::Object(value));
            }
            Json::String(name) if rule.slot().is_some_and(|slot| slot.resolve_part_shape_name) => {
                Json::String(self.selector_shape_name(name, span)?)
            }
            _ => scalar,
        };
        if let Some(FieldShape::Enum(choices)) = rule.shape()
            && let Json::String(name) = &scalar
            && !choices.contains(&name.as_str())
        {
            return Err(TextError::coded(
                "bzi.unknown_enum",
                span,
                sugar::enum_message(
                    rule.descriptor().map(|field| field.name),
                    name,
                    choices.iter().copied(),
                ),
            ));
        }
        self.json_bytes
            .value(&scalar)
            .map_err(|error| TextError::at(error, span))?;
        Ok(scalar)
    }

    fn marker_allowed(
        &self,
        rule: Rule,
        span: TextSpan,
        expression: bool,
    ) -> Result<(), TextError> {
        if !self.calls.is_empty() || self.modules.file_at(span) != 0 {
            return Err(TextError::coded(
                "bzi.legacy_marker_in_expression",
                span,
                "legacy `$` markers are not allowed inside functions or parts; drop `$`",
            ));
        }
        let allowed = match rule.marker() {
            MarkerPermission::ScalarValue => true,
            MarkerPermission::WholeValueStringOnly => !expression,
            MarkerPermission::Disallowed | MarkerPermission::LeafOnly => false,
        };
        if !allowed {
            return Err(TextError::coded(
                "bzi.marker_not_allowed",
                span,
                "template marker is forbidden at this literal position",
            ));
        }
        Ok(())
    }

    pub(in crate::recipe::text::lower) fn typed_json(
        &mut self,
        value: Typed,
        rule: Rule,
        span: TextSpan,
    ) -> Result<Json, TextError> {
        match rule.shape() {
            Some(FieldShape::FixedArray { length, .. }) => {
                self.typed_array(value, rule, Some(length), span)
            }
            Some(FieldShape::Array(_)) => self.typed_array(value, rule, None, span),
            Some(FieldShape::Record(kind)) => match (kind, value.value) {
                (Record::Profile, Val::Profile(value)) | (Record::Path, Val::Path(value)) => {
                    Ok(value)
                }
                (Record::Placement, Val::Shape(name)) => {
                    let mut json = Map::new();
                    self.insert_fixed(&mut json, "source", Json::String(name))?;
                    self.ledger.charge_instances(1)?;
                    self.ledger.charge_nodes(1)?;
                    Ok(Json::Object(json))
                }
                _ => Err(TextError::coded(
                    "bzi.type_mismatch",
                    span,
                    format!("value does not match the {kind:?} slot"),
                )),
            },
            _ => {
                let width = rule.width();
                if let Some(dim) = rule.physical_dim()
                    && !Ty::Number(Dim::FLOAT).accepts(&value.ty)
                {
                    let value = value
                        .coerce(&Ty::Number(dim))
                        .map_err(|error| super::super::eval::typed_error(span, error))?;
                    let Val::Number(number) = value.value else {
                        unreachable!("physical quantity");
                    };
                    use crate::recipe::text::math::{DEG_TO_RAD, RAD_TO_DEG};
                    let canonical = match (rule, dim.ang) {
                        (Rule::Physical(..), 1) => number * DEG_TO_RAD,
                        (Rule::Physical(..), -1) => number * RAD_TO_DEG,
                        (Rule::Physical(..), power) => number * DEG_TO_RAD.powi(i32::from(power)),
                        _ => number,
                    };
                    return serde_json::Number::from_f64(canonical)
                        .map(Json::Number)
                        .ok_or_else(|| TextError::invalid(span, "unit conversion must be finite"));
                }
                let expected = match rule.bare_name() {
                    BareNameRule::DefRef => Some(Ty::Shape),
                    BareNameRule::MaterialRef => Some(Ty::Material),
                    _ => match width {
                        Some(ScalarWidth::Bool) => Some(Ty::Bool),
                        Some(ScalarWidth::String) => Some(Ty::String),
                        Some(ScalarWidth::F32 | ScalarWidth::F64) => {
                            let float = Ty::Number(Dim::FLOAT);
                            Some(
                                if rule.value_dimension() == ValueDimension::Seconds
                                    && float.accepts(&value.ty)
                                {
                                    float
                                } else {
                                    Ty::Number(rule.value_dimension().into())
                                },
                            )
                        }
                        Some(ScalarWidth::I64) => Some(Ty::Int),
                        Some(ScalarWidth::U32 | ScalarWidth::U64 | ScalarWidth::Usize) => {
                            Some(Ty::Uint)
                        }
                        _ if rule.dimension() != Dimension::Other => Some(Ty::Number(
                            super::super::parameters::dimension_type(rule.dimension()),
                        )),
                        _ => None,
                    },
                };
                let value = if let Some(expected) = expected {
                    value
                        .coerce(&expected)
                        .map_err(|error| super::super::eval::typed_error(span, error))?
                } else {
                    value
                };
                match value.value {
                    Val::String(string) | Val::Shape(string) | Val::Material(string) => {
                        Ok(Json::String(string))
                    }
                    Val::Bool(flag) => Ok(Json::Bool(flag)),
                    Val::Int(value) => Ok(Json::from(value)),
                    Val::Uint(value)
                        if width != Some(ScalarWidth::U32) || u32::try_from(value).is_ok() =>
                    {
                        Ok(Json::from(value))
                    }
                    Val::Number(number)
                        if width != Some(ScalarWidth::F32) || (number as f32).is_finite() =>
                    {
                        Ok(Json::from(number))
                    }
                    Val::Profile(value) | Val::Path(value) => Ok(value),
                    Val::Array(items) if items.is_empty() => Ok(Json::Array(Vec::new())),
                    _ => Err(TextError::coded(
                        "bzi.type_mismatch",
                        span,
                        "value cannot be represented in this Recipe v1 slot",
                    )),
                }
            }
        }
    }

    fn typed_array(
        &mut self,
        value: Typed,
        rule: Rule,
        length: Option<usize>,
        span: TextSpan,
    ) -> Result<Json, TextError> {
        let (actual, values) = match (value.ty, value.value) {
            (Ty::Array(element, actual), Val::Array(values))
                if length.is_none() || length == actual =>
            {
                (element, values)
            }
            (Ty::EmptyArray, Val::Array(_)) if length.is_none_or(|length| length == 0) => {
                return Ok(Json::Array(Vec::new()));
            }
            _ => {
                return Err(TextError::coded(
                    "bzi.type_mismatch",
                    span,
                    "expected an array of the declared length",
                ));
            }
        };
        let mut output = Vec::new();
        for (index, value) in values.into_iter().enumerate() {
            super::super::eval::charge_type(&actual, self.ledger)?;
            let rule = rule.element_at(index).unwrap_or(PLAIN);
            let item = self.typed_json(
                Typed {
                    ty: (*actual).clone(),
                    value,
                },
                rule,
                span,
            )?;
            push(&mut output, item, self.ledger)?;
        }
        Ok(Json::Array(output))
    }
}
