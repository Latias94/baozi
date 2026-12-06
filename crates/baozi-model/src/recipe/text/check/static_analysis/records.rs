use crate::recipe::metadata::{
    BareNameRule, Discriminator, FieldDescriptor, FieldShape, RecordKind, SlotDescriptor, record,
};
use crate::recipe::text::sugar::{
    accepts_inline_shape, flattened_record, record_literal_tag, value_layouts,
};

use super::*;
use crate::recipe::text::sugar::Rule;

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn parameter_record(&mut self, value: &'ast Value) -> Result<(), TextError> {
        if let Form::Record(fields) = &value.kind {
            let descriptor = record(RecordKind::Parameter);
            for field in fields {
                let name = self.key(field.key);
                if let Some(descriptor) = descriptor.field(None, name)
                    && name == "description"
                {
                    self.field(&field.value, descriptor, None)?;
                } else if matches!(field.value.kind, Form::Param(_) | Form::Expr(_)) {
                    self.error(
                        "bzi.marker_not_allowed",
                        field.value.span,
                        "parameter declarations cannot contain a template marker",
                    )?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn record_value(
        &mut self,
        value: &'ast Value,
        kind: RecordKind,
    ) -> Result<(), TextError> {
        match &value.kind {
            Form::Record(fields) => self.record_fields(fields, kind, None, None, value.span),
            Form::Tagged(token, fields) => {
                self.record_fields(fields, kind, Some(*token), None, value.span)
            }
            Form::Call(name, args) if value_layouts(kind, self.text(*name)).is_some() => {
                let call =
                    value_layouts(kind, self.text(*name)).expect("checked positional layout");
                self.positional(*name, args, call, None)
            }
            Form::Scalar(token) if record(kind).discriminator == Discriminator::External => {
                self.legacy_name(*token)?;
                let tag = self.name(*token);
                if token.kind != Kind::Number
                    && record(kind)
                        .variant(tag)
                        .is_some_and(|variant| variant.fields.is_empty())
                {
                    Ok(())
                } else {
                    self.error(
                        "bzi.unknown_enum",
                        token.span,
                        "expected a unit variant of this Recipe enum",
                    )
                }
            }
            Form::Scalar(token) if kind == RecordKind::Attach && self.name(*token) == "on_top" => {
                Ok(())
            }
            Form::Param(_) | Form::Expr(_) => self.marker(value, SlotDescriptor::for_record(kind)),
            _ => {
                let expected = match kind {
                    RecordKind::Profile => Ty::Profile,
                    RecordKind::Path => Ty::Path,
                    _ => {
                        return self.error(
                            "bzi.type_mismatch",
                            value.span,
                            "expected a Recipe record",
                        );
                    }
                };
                let fact = self.expression(value)?;
                self.require(&expected, &fact, value.span)
            }
        }
    }

    pub(super) fn record_fields(
        &mut self,
        fields: &'ast [Field],
        kind: RecordKind,
        tag: Option<Token>,
        injected: Option<&str>,
        span: TextSpan,
    ) -> Result<(), TextError> {
        let descriptor = record(kind);
        let tag_name = tag.map(|token| self.name(token));
        if let Discriminator::External = descriptor.discriminator {
            return self.external_record(fields, kind, tag_name, span);
        }
        let variant = match descriptor.discriminator {
            Discriminator::Internal(field) => {
                tag_name.or_else(|| self.field_at(fields, &[field.name]))
            }
            Discriminator::None => {
                if tag_name.is_some() && tag_name != record_literal_tag(kind) {
                    self.error(
                        "bzi.invalid_record_tag",
                        span,
                        "this record does not allow that tag",
                    )?;
                }
                None
            }
            Discriminator::External => unreachable!("handled above"),
        };
        if let Some(variant) = variant
            && descriptor.variant(variant).is_none()
        {
            self.error("bzi.unknown_variant", span, "unknown Recipe record variant")?;
        }
        let flat = flattened_record(kind, variant);
        let using_flat = if let Some(flat) = flat {
            match flat.uses_flat_fields(fields.iter().map(|field| self.key(field.key))) {
                Ok(flat) => flat,
                Err(_) => {
                    self.error(
                        "bzi.mixed_record_forms",
                        span,
                        "cannot mix flattened and nested record fields",
                    )?;
                    true
                }
            }
        } else {
            false
        };
        let inner = flat.filter(|_| using_flat);
        let inner_variant = inner.and_then(|flat| match record(flat.inner).discriminator {
            Discriminator::Internal(field) => self.field_at(fields, &[field.name]),
            _ => None,
        });
        let mut seen = BTreeMap::new();
        for field in fields {
            self.tick(field.value.span)?;
            let name = self.key(field.key);
            if name.contains(['{', '\\']) {
                if let Key::Token(token) = field.key {
                    self.interpolation(token)?;
                }
                continue;
            }
            if seen.contains_key(name) {
                self.error(
                    "bzi.duplicate_field",
                    field.value.span,
                    "duplicate Recipe field",
                )?;
            } else {
                charge_map_entry::<&str, &Value>(self.ledger)?;
                seen.insert(name, &field.value);
            }
            if injected == Some(name) {
                self.error(
                    "bzi.pipe_source",
                    field.value.span,
                    "piped stage already receives its input",
                )?;
            }
            if tag.is_some()
                && matches!(descriptor.discriminator, Discriminator::Internal(discriminator) if discriminator.name == name)
            {
                self.error(
                    "bzi.duplicate_field",
                    field.value.span,
                    "tag already chooses this record variant",
                )?;
            }
            if let Some(metadata) = descriptor
                .field(variant, name)
                .or_else(|| descriptor.field(None, name))
            {
                if metadata.slot.bare_name == BareNameRule::DefRef
                    && !accepts_inline_shape(kind, variant, name)
                    && !matches!(field.value.kind, Form::Scalar(_) | Form::Param(_))
                {
                    self.error(
                        "bzi.inline_shape",
                        field.value.span,
                        "inline shape is not supported in this field",
                    )?;
                }
                self.field(&field.value, metadata, self.sibling(fields, metadata))?;
            } else if let Some(metadata) =
                inner.and_then(|flat| record(flat.inner).field(inner_variant, name))
            {
                self.field(&field.value, metadata, self.sibling(fields, metadata))?;
            } else if !matches!(descriptor.discriminator, Discriminator::Internal(_))
                || variant.is_some()
            {
                self.error(
                    "bzi.unknown_field",
                    field.value.span,
                    "field is not part of the Recipe record",
                )?;
                self.scan_unknown(&field.value)?;
            } else {
                self.scan_unknown(&field.value)?;
            }
        }
        let from_tag = tag.and(match descriptor.discriminator {
            Discriminator::Internal(field) => Some(field.name),
            _ => None,
        });
        self.required_fields(
            descriptor.fields,
            &seen,
            injected,
            inner.map(|flat| flat.outer.name),
            span,
        )?;
        if let Some(variant) = variant.and_then(|tag| descriptor.variant(tag)) {
            self.required_fields(
                variant.fields,
                &seen,
                injected,
                inner.map(|flat| flat.outer.name),
                span,
            )?;
        }
        if let Some(flat) = inner {
            let inner_record = record(flat.inner);
            self.required_fields(inner_record.fields, &seen, None, None, span)?;
            if let Some(variant) = inner_variant.and_then(|tag| inner_record.variant(tag)) {
                self.required_fields(variant.fields, &seen, None, None, span)?;
            }
            if let Discriminator::Internal(field) = inner_record.discriminator
                && !seen.contains_key(field.name)
            {
                self.error(
                    "bzi.missing_field",
                    span,
                    "flattened record is missing its discriminator",
                )?;
            }
        }
        if let Discriminator::Internal(field) = descriptor.discriminator
            && Rule::from_field(field, None).required()
            && from_tag != Some(field.name)
            && !seen.contains_key(field.name)
        {
            self.error(
                "bzi.missing_field",
                span,
                "record is missing its discriminator",
            )?;
        }
        Ok(())
    }

    fn external_record(
        &mut self,
        fields: &'ast [Field],
        kind: RecordKind,
        tag: Option<&str>,
        span: TextSpan,
    ) -> Result<(), TextError> {
        let descriptor = record(kind);
        if let Some(tag) = tag {
            if let Some(field) = descriptor.field(Some(tag), tag)
                && let FieldShape::Record(inner) = field.slot.shape
            {
                return self.record_fields(fields, inner, None, None, span);
            }
            self.error(
                "bzi.invalid_record_tag",
                span,
                "tag does not identify a record-valued variant",
            )?;
        } else if fields.len() != 1 {
            self.error(
                "bzi.invalid_record_tag",
                span,
                "externally tagged enum needs exactly one field",
            )?;
        }
        for field in fields {
            let name = self.key(field.key);
            if let Some(metadata) = descriptor.field(None, name) {
                if kind == RecordKind::FaceSelector && name == "material" && self.in_part() {
                    self.lint(
                        "bzi.private_material_slot",
                        Severity::Error,
                        field.value.span,
                        "numeric face material selectors are not allowed inside a part",
                        Some("Tag faces before selecting them inside a part."),
                    )?;
                }
                self.field(&field.value, metadata, None)?;
            } else {
                self.error(
                    "bzi.unknown_variant",
                    field.value.span,
                    "unknown externally tagged Recipe variant",
                )?;
                self.scan_unknown(&field.value)?;
            }
        }
        Ok(())
    }

    fn required_fields(
        &mut self,
        fields: &[FieldDescriptor],
        seen: &BTreeMap<&str, &Value>,
        injected: Option<&str>,
        flattened: Option<&str>,
        span: TextSpan,
    ) -> Result<(), TextError> {
        for field in fields {
            if field.required
                && injected != Some(field.name)
                && flattened != Some(field.name)
                && !seen.contains_key(field.name)
            {
                self.ledger.charge_memory(30 + field.name.len())?;
                self.error(
                    "bzi.missing_field",
                    span,
                    format!("missing required field `{}`", field.name),
                )?;
            }
        }
        Ok(())
    }

    fn field(
        &mut self,
        value: &'ast Value,
        field: &'static FieldDescriptor,
        sibling: Option<&str>,
    ) -> Result<(), TextError> {
        if field.nullable && self.is_null(value) {
            return Ok(());
        }
        self.slot(value, field.slot, field.dimension_with_sibling(sibling))
    }

    fn sibling(&self, fields: &[Field], field: &FieldDescriptor) -> Option<&'ast str> {
        field
            .dimension_dispatch
            .and_then(|rule| self.field_at(fields, rule.sibling_path))
    }

    fn field_at(&self, mut fields: &[Field], path: &[&str]) -> Option<&'ast str> {
        for (index, key) in path.iter().enumerate() {
            let field = fields.iter().find(|field| self.key(field.key) == *key)?;
            match &field.value.kind {
                Form::Record(inner) => fields = inner,
                Form::Tagged(tag, inner) => {
                    if index + 2 == path.len() {
                        return Some(self.name(*tag));
                    }
                    fields = inner;
                }
                Form::Scalar(token) if index + 1 == path.len() => return Some(self.name(*token)),
                _ => return None,
            }
        }
        None
    }

    fn scan_unknown(&mut self, value: &'ast Value) -> Result<(), TextError> {
        match &value.kind {
            Form::Record(fields) => {
                for field in fields {
                    self.tick(field.value.span)?;
                    self.scan_unknown(&field.value)?;
                }
            }
            Form::Scalar(_) | Form::Number { .. } => {}
            _ => {
                self.expression(value)?;
            }
        }
        Ok(())
    }
}
