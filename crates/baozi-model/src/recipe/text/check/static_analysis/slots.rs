use std::ops::{Bound, RangeBounds};

use crate::recipe::metadata::{
    BareNameRule, FieldDescriptor, FieldShape, MarkerPermission, RecordKind, ScalarWidth,
    SlotDescriptor, ValueConstraint, ValueDimension, VariantDescriptor,
};
use crate::recipe::text::sugar::{Rule, enum_message, variant_message};

use super::constants::bare_number;
use super::record_splices::{Element, SpliceTask};
use super::records::{RecordStack, RecordTask};
use super::*;

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn external_token(&mut self, token: Token, rule: Rule) -> Result<(), TextError> {
        self.legacy_name(token)?;
        self.interpolation(token)?;
        let tag = self.decoded_name(token)?;
        let record = rule.record_descriptor().expect("externally tagged record");
        let accepts_bare = |variant: &VariantDescriptor| {
            variant.fields.is_empty() || rule.has_default_payload(variant.name)
        };
        if token.kind != Kind::Number && record.variant(&tag).is_some_and(accepts_bare) {
            return Ok(());
        }
        self.error(
            "bzi.unknown_enum",
            token.span,
            variant_message(record, &tag, accepts_bare),
        )
    }

    pub(super) fn queue_field(
        &mut self,
        fields: &[Field],
        keys: &[Cow<'ast, str>],
        value: &'ast Value,
        field: &'static FieldDescriptor,
        (parent, variant): (Rule, Option<&str>),
        stack: &mut RecordStack<'ast>,
    ) -> Result<(), TextError> {
        if field.nullable && self.is_null(value) {
            return Ok(());
        }
        let sibling = match field.dimension_dispatch {
            Some(rule) => self.field_at(fields, keys, rule.sibling_path)?,
            None => None,
        };
        let rule = Rule::from_field(field, sibling.as_deref()).in_record(parent, variant);
        let slot = rule.slot().expect("field slot");
        if let Some(dim) = rule.physical_dim() {
            self.physical_slot(value, slot, dim)
        } else if matches!(rule, Rule::Actuator(..)) {
            self.nested(value.span, |this| {
                this.queue(stack, RecordTask::Value(value, rule))
            })
        } else {
            self.queue(stack, RecordTask::Slot(value, slot, Some(field.name)))
        }
    }

    pub(super) fn apply_rule(&mut self, value: &'ast Value, rule: Rule) -> Result<(), TextError> {
        if let Rule::TextureFactor(factor) = rule {
            let fact = self.expression(value)?;
            let float = Ty::Number(Dim::FLOAT);
            self.require(&float, &fact, value.span)?;
            if let Some(fact) = fact
                && float.accepts(&fact.ty)
                && let Some(amount) = fact.constant.and_then(Constant::number)
                && let Err(error) = factor.thousandths(amount, value.span)
            {
                self.out.error(error, self.ledger)?;
            }
        } else if let Some(slot) = rule.slot() {
            if !self.is_null(value)
                || !rule
                    .descriptor()
                    .is_some_and(|descriptor| descriptor.nullable)
            {
                if let Some(dim) = rule.physical_dim() {
                    self.physical_slot(value, slot, dim)?;
                } else {
                    self.slot(value, slot, rule.descriptor().map(|field| field.name))?;
                }
            }
        } else {
            self.expression(value)?;
        }
        Ok(())
    }

    pub(super) fn physical_slot(
        &mut self,
        value: &'ast Value,
        slot: SlotDescriptor,
        dim: Dim,
    ) -> Result<(), TextError> {
        if matches!(value.kind, Form::Param(_) | Form::Expr(_)) {
            return self.marker(value, slot);
        }
        let fact = self.expression(value)?;
        let float = Ty::Number(Dim::FLOAT);
        let expected = if fact.as_ref().is_some_and(|value| float.accepts(&value.ty)) {
            float
        } else {
            Ty::Number(dim)
        };
        self.require(&expected, &fact, value.span)
    }

    pub(super) fn slot(
        &mut self,
        value: &'ast Value,
        slot: SlotDescriptor,
        field: Option<&'static str>,
    ) -> Result<(), TextError> {
        self.record_walk(RecordTask::Slot(value, slot, field))
    }

    pub(super) fn slot_inner(
        &mut self,
        value: &'ast Value,
        slot: SlotDescriptor,
        field: Option<&'static str>,
        stack: &mut RecordStack<'ast>,
    ) -> Result<(), TextError> {
        let dimension = slot.dimension;
        if crate::recipe::text::sugar::axis_slot(slot)
            && crate::recipe::text::sugar::signed_axis(value, self.source).is_some()
        {
            return Ok(());
        }
        if slot.is_frame_spec() {
            return self.frame_slot(value, stack);
        }
        if matches!(value.kind, Form::Param(_) | Form::Expr(_)) {
            return self.marker(value, slot);
        }
        match (slot.shape, &value.kind) {
            (
                FieldShape::FixedArray { element, .. } | FieldShape::Array(element),
                Form::Array(items),
            ) => {
                let element = Element::Slot(element);
                if let FieldShape::FixedArray { length, .. } = slot.shape {
                    self.queue_splice(
                        stack,
                        SpliceTask::RequireCount(value.span, length, element),
                    )?;
                }
                return self.queue_splice(stack, SpliceTask::Scoped(items, element));
            }
            (FieldShape::Record(kind), _) => {
                return self.queue(stack, RecordTask::Value(value, Rule::Record(kind)));
            }
            (FieldShape::Map(element), Form::Record(fields)) => {
                for field in fields.iter().rev() {
                    if let Key::Token(token) = field.key {
                        self.interpolation(token)?;
                    }
                    self.queue(stack, RecordTask::Slot(&field.value, *element, None))?;
                }
                return Ok(());
            }
            (FieldShape::Null, _) if self.is_null(value) => return Ok(()),
            _ => {}
        }
        if let Form::Scalar(token) = value.kind {
            let path = self.is_value_path(token);
            match slot.bare_name {
                BareNameRule::TextLiteral
                | BareNameRule::SkeletonRef
                | BareNameRule::TextureRef
                    if path
                        || token.kind == Kind::Ident
                            && self.has_string_binding(self.text(token)) => {}
                BareNameRule::TextLiteral | BareNameRule::EnumToken
                    if matches!(token.kind, Kind::Ident | Kind::String) =>
                {
                    self.text_slot(token, slot, field)?;
                    return Ok(());
                }
                BareNameRule::DefRef | BareNameRule::MaterialRef if path => {}
                BareNameRule::DefRef | BareNameRule::MaterialRef
                    if matches!(token.kind, Kind::Ident | Kind::String) =>
                {
                    self.ref_slot(token, slot.bare_name)?;
                    return Ok(());
                }
                BareNameRule::SkeletonRef | BareNameRule::TextureRef
                    if matches!(token.kind, Kind::Ident | Kind::String) =>
                {
                    self.legacy_name(token)?;
                    self.interpolation(token)?;
                    return Ok(());
                }
                _ => {}
            }
        }
        let mut expected = self.slot_type(slot, dimension)?;
        if matches!(
            slot.bare_name,
            BareNameRule::SkeletonRef | BareNameRule::TextureRef
        ) {
            expected = Some(Ty::String);
        }
        if matches!(
            dimension,
            ValueDimension::LengthMeters
                | ValueDimension::AngleDegrees
                | ValueDimension::AreaSquareMeters
        ) {
            if bare_number(value, self.source) {
                let fact = self.expression(value)?;
                self.field_range(field, slot.constraint, &fact, value.span)?;
                if dimension != ValueDimension::AreaSquareMeters
                    && fact
                        .as_ref()
                        .and_then(|fact| fact.constant)
                        .is_some_and(nonzero)
                {
                    self.lint(
                        "bzi.implicit_unit_literal",
                        Severity::Info,
                        value.span,
                        "bare literal in a physical slot uses its canonical unit",
                        Some("Add an explicit m or deg suffix."),
                    )?;
                }
                return Ok(());
            }
            if let Form::Scalar(token) = value.kind
                && self.lexical_role(self.text(token)) == Some(Role::Loop)
            {
                self.legacy_name(token)?;
                self.lookup(self.text(token))?;
                return Ok(());
            }
        }
        if let Form::Scalar(token) = value.kind
            && matches!(expected, Some(Ty::Uint))
            && self.lexical_role(self.text(token)) == Some(Role::Loop)
        {
            self.legacy_name(token)?;
            self.lookup(self.text(token))?;
            return Ok(());
        }
        let actual = self.expression(value)?;
        if let Some(expected) = expected {
            let expected = if dimension == ValueDimension::Seconds
                && let Some(actual) = &actual
                && let Some(float) = self.slot_type(slot, ValueDimension::Unitless)?
                && float.accepts(&actual.ty)
            {
                float
            } else {
                expected
            };
            if matches!(value.kind, Form::Number { .. })
                && actual
                    .as_ref()
                    .is_some_and(|actual| actual.ty == Ty::Number(Dim::MASS))
                && expected != Ty::Number(Dim::MASS)
            {
                return self.error(
                    "bzi.dimension_mismatch",
                    value.span,
                    "mass unit suffix requires a mass field",
                );
            }
            self.require(&expected, &actual, value.span)?;
            if actual
                .as_ref()
                .is_some_and(|fact| expected.accepts(&fact.ty))
            {
                self.field_range(field, slot.constraint, &actual, value.span)?;
            }
        } else if actual.is_some() {
            self.error(
                "bzi.type_mismatch",
                value.span,
                "expression is not supported in this Recipe slot",
            )?;
        }
        Ok(())
    }

    fn slot_type(
        &mut self,
        slot: SlotDescriptor,
        dimension: ValueDimension,
    ) -> Result<Option<Ty>, TextError> {
        let scalar = match (slot.shape, slot.bare_name) {
            (FieldShape::Scalar(ScalarWidth::String), BareNameRule::DefRef) => Ty::Shape,
            (FieldShape::Scalar(ScalarWidth::String), BareNameRule::MaterialRef) => Ty::Material,
            (FieldShape::Scalar(ScalarWidth::String) | FieldShape::Enum(_), _) => Ty::String,
            (FieldShape::Scalar(ScalarWidth::Bool), _) => Ty::Bool,
            (FieldShape::Scalar(ScalarWidth::I64), _) => Ty::Int,
            (FieldShape::Scalar(ScalarWidth::U32 | ScalarWidth::U64 | ScalarWidth::Usize), _) => {
                Ty::Uint
            }
            (FieldShape::Scalar(ScalarWidth::F64 | ScalarWidth::F32), _) => {
                Ty::Number(dimension.into())
            }
            (FieldShape::Record(RecordKind::Profile), _) => Ty::Profile,
            (FieldShape::Record(RecordKind::Path), _) => Ty::Path,
            (FieldShape::FixedArray { length, element }, _) => {
                return self.array_type(*element, Some(length), dimension);
            }
            (FieldShape::Array(element), _) => return self.array_type(*element, None, dimension),
            _ => return Ok(None),
        };
        Ok(Some(scalar))
    }

    fn array_type(
        &mut self,
        element: SlotDescriptor,
        length: Option<usize>,
        dimension: ValueDimension,
    ) -> Result<Option<Ty>, TextError> {
        let dimension = if element.dimension == ValueDimension::Seconds {
            dimension
        } else {
            element.dimension
        };
        let Some(element) = self.slot_type(element, dimension)? else {
            return Ok(None);
        };
        self.ledger.charge_memory(size_of::<Ty>())?;
        Ok(Some(Ty::Array(Box::new(element), length)))
    }

    pub(super) fn marker(
        &mut self,
        value: &'ast Value,
        slot: SlotDescriptor,
    ) -> Result<(), TextError> {
        if self.markers_forbidden() {
            return self.marker_error(value.span);
        }
        match slot.marker {
            MarkerPermission::Disallowed | MarkerPermission::LeafOnly => {
                return self.error(
                    "bzi.marker_not_allowed",
                    value.span,
                    "template marker is not allowed in this Recipe slot",
                );
            }
            MarkerPermission::WholeValueStringOnly if matches!(value.kind, Form::Expr(_)) => {
                return self.error(
                    "bzi.marker_not_allowed",
                    value.span,
                    "this slot only accepts string-valued template parameters",
                );
            }
            _ => {}
        }
        if let Form::Param(token) = value.kind {
            self.interpolation(token)?;
            let name = self.name(token);
            if token.kind == Kind::Ident && self.lexical_role(name) == Some(Role::Loop) {
                self.lookup(name)?;
                if !marker_type_matches(slot, &Ty::Int) {
                    self.error(
                        "bzi.type_mismatch",
                        value.span,
                        "this slot cannot use an integer loop variable as a template parameter",
                    )?;
                }
                return Ok(());
            }
            if let Some(ty) = self.parameters.get(name) {
                if !marker_type_matches(slot, ty) {
                    self.error(
                        "bzi.type_mismatch",
                        value.span,
                        "template parameter type is not compatible with this Recipe slot",
                    )?;
                }
                if let Some(binding) = self.declared_parameters.get_mut(name) {
                    binding.mark_used();
                }
            } else if !name.contains('{') && !name.contains('\\') {
                self.error(
                    "bzi.unknown_parameter",
                    token.span,
                    "unknown template parameter",
                )?;
            }
        } else if marker_type_matches(slot, &Ty::Int) {
            self.legacy_expression_references(value.span)?;
        } else {
            self.error(
                "bzi.type_mismatch",
                value.span,
                "legacy numeric expression is not allowed in a nonnumeric slot",
            )?;
        }
        Ok(())
    }

    fn text_slot(
        &mut self,
        token: Token,
        slot: SlotDescriptor,
        field: Option<&str>,
    ) -> Result<(), TextError> {
        if token.kind == Kind::Ident {
            self.legacy_name(token)?;
            if self.has_scalar_binding(self.text(token)) {
                self.lint(
                    "bzi.unquoted_name_shadow",
                    Severity::Warning,
                    token.span,
                    "bare name here is literal text, not a variable",
                    Some("Quote the name for literal text, or interpolate a string binding or loop index with \"{name}\"."),
                )?;
            }
        }
        self.interpolation(token)?;
        let name = self.decoded_name(token)?;
        if let FieldShape::Enum(choices) = slot.shape
            && !choices.contains(&name.as_ref())
            && !name.contains(['{', '}'])
        {
            self.error(
                "bzi.unknown_enum",
                token.span,
                enum_message(field, &name, choices.iter().copied()),
            )?;
        }
        Ok(())
    }

    fn field_range(
        &mut self,
        field: Option<&str>,
        constraint: ValueConstraint,
        fact: &Fact,
        span: TextSpan,
    ) -> Result<(), TextError> {
        if let (
            Some(field),
            ValueConstraint::Number {
                min,
                max,
                allow_zero,
            },
        ) = (field, constraint)
            && let Some(value) = fact
                .as_ref()
                .and_then(|fact| fact.constant)
                .and_then(Constant::number)
            && !(allow_zero && value == 0.0 || (min, max).contains(&value))
        {
            let range = match (min, max) {
                (Bound::Included(min), Bound::Included(max)) => format!("in {min}..={max}"),
                (Bound::Excluded(min), Bound::Included(max)) => {
                    format!("greater than {min} and at most {max}")
                }
                (Bound::Included(min), Bound::Unbounded) => format!("at least {min}"),
                (Bound::Excluded(min), Bound::Unbounded) => format!("greater than {min}"),
                _ => format!("in the range {min:?} to {max:?}"),
            };
            let zero = if allow_zero { "zero or " } else { "" };
            self.error(
                "bzi.field_out_of_range",
                span,
                format!("`{field}` must be {zero}{range}, found {value}"),
            )?;
        }
        Ok(())
    }

    fn ref_slot(&mut self, token: Token, rule: BareNameRule) -> Result<(), TextError> {
        self.legacy_name(token)?;
        self.interpolation(token)?;
        let name = self.name(token);
        let (ty, role) = if rule == BareNameRule::DefRef {
            (Ty::Shape, Role::Def)
        } else {
            (Ty::Material, Role::Material)
        };
        let authored = self.file == 0 && self.globals.contains_key(&(name, role));
        if token.kind == Kind::Ident
            && let Some(lexical) = self.lexical_role(name)
            && lexical != Role::Parameter
            && (self.in_part() || lexical == Role::LoopItem || (!authored && lexical == Role::Let))
            && let Some((_, fact)) = self.lookup(name)?
        {
            self.require(&ty, &fact, token.span)?;
            return Ok(());
        }
        if self.file != 0 && !name.contains(['{', '}']) {
            if let Some((_, fact)) = self.lookup(name)? {
                return self.require(&ty, &fact, token.span);
            }
            return self.error(
                "bzi.unknown_binding",
                token.span,
                format!("unknown module binding `{name}`"),
            );
        }
        self.mark_global(name, role);
        if role == Role::Def {
            self.definition_reference(token)?;
        }
        Ok(())
    }

    pub(super) fn is_null(&self, value: &Value) -> bool {
        matches!(value.kind, Form::Scalar(token) if token.kind == Kind::Ident && self.text(token) == "null")
    }
}

fn nonzero(value: Constant) -> bool {
    match value {
        Constant::Number(value) => value != 0.0,
        value => value.integer().is_some_and(|value| value != 0),
    }
}

fn marker_type_matches(slot: SlotDescriptor, ty: &Ty) -> bool {
    if slot.marker == MarkerPermission::WholeValueStringOnly {
        return *ty == Ty::String;
    }
    match slot.shape {
        FieldShape::Scalar(ScalarWidth::String) | FieldShape::Enum(_) => *ty == Ty::String,
        FieldShape::Scalar(ScalarWidth::Bool) => *ty == Ty::Bool,
        FieldShape::Scalar(_) => matches!(ty, Ty::Number(_) | Ty::Int | Ty::Uint),
        _ => false,
    }
}
