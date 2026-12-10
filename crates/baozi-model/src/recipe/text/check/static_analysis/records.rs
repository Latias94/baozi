use crate::recipe::ALIGN_AXES_REQUIRED;
use crate::recipe::metadata::{
    BareNameRule, Discriminator, FieldDescriptor, FieldShape, MutualExclusionGroup, RecordKind,
    SlotDescriptor,
};
use crate::recipe::text::sugar::{
    ALIGN_AXES, Selector, accepts_inline_shape, accepts_literal_tag, bzi_record as record,
    field_alias, flattened_record, inferred_segments, place_on_top_field, record_literal_tag,
    selector_expression, socket_gap_field, texture_factor, texture_slot_hint, uniform_radius,
    unknown_record_field, value_layouts, variant_message,
};

use crate::recipe::text::sugar::Rule;

use super::record_splices::{Element, SpliceTask};
use super::*;

pub(super) enum RecordTask<'a> {
    Value(&'a Value, Rule),
    Fields(&'a [Field], Rule, Option<Token>, Option<&'a str>, TextSpan),
    Slot(&'a Value, SlotDescriptor, Option<&'static str>),
    Splice(SpliceTask<'a>),
    Unknown(&'a Value),
    Dynamic(&'a Value),
}

pub(super) type RecordStack<'a> = Vec<(usize, RecordTask<'a>)>;

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn parameter_record(&mut self, value: &'ast Value) -> Result<(), TextError> {
        if let Form::Record(fields) = &value.kind {
            let descriptor = record(RecordKind::Parameter);
            for field in fields {
                let name = self.decoded_key(field.key)?;
                if let Some(descriptor) = descriptor.field(None, &name)
                    && name == "description"
                {
                    if !descriptor.nullable || !self.is_null(&field.value) {
                        self.slot(&field.value, descriptor.slot, Some(descriptor.name))?;
                    }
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
        self.record_walk(RecordTask::Value(value, Rule::Record(kind)))
    }

    pub(super) fn record_fields(
        &mut self,
        fields: &'ast [Field],
        kind: RecordKind,
        tag: Option<Token>,
        injected: Option<&'ast str>,
        span: TextSpan,
    ) -> Result<(), TextError> {
        self.record_walk(RecordTask::Fields(
            fields,
            Rule::Record(kind),
            tag,
            injected,
            span,
        ))
    }

    pub(super) fn record_walk(&mut self, initial: RecordTask<'ast>) -> Result<(), TextError> {
        let depth = self.depth;
        let scope_mark = self.scopes.len();
        let mut stack = Vec::new();
        let mut count = None;
        push(&mut stack, (depth, initial), self.ledger)?;
        let result = (|| {
            while let Some((depth, task)) = stack.pop() {
                self.depth = depth;
                match task {
                    RecordTask::Value(value, rule) => {
                        self.record_value_inner(value, rule, &mut stack)?
                    }
                    RecordTask::Fields(fields, rule, tag, injected, span) => {
                        self.check_fields(fields, rule, tag, injected, span, &mut stack)?;
                    }
                    RecordTask::Slot(value, slot, field) => {
                        self.nested(value.span, |a| a.slot_inner(value, slot, field, &mut stack))?;
                    }
                    RecordTask::Splice(task) => self.splice_task(task, &mut count, &mut stack)?,
                    RecordTask::Dynamic(value) => {
                        self.nested(value.span, |a| a.dynamic_value(value, &mut stack))?;
                    }
                    RecordTask::Unknown(value) => {
                        self.tick(value.span)?;
                        match &value.kind {
                            Form::Record(fields) => {
                                for field in fields.iter().rev() {
                                    self.queue(&mut stack, RecordTask::Unknown(&field.value))?;
                                }
                            }
                            Form::Scalar(token) if token.kind == Kind::String => {
                                self.interpolation(*token)?
                            }
                            Form::Scalar(_) | Form::Number { .. } => {}
                            _ => {
                                self.expression(value)?;
                            }
                        }
                    }
                }
            }
            Ok(())
        })();
        self.depth = depth;
        self.scopes.truncate(scope_mark);
        self.ledger
            .release_memory(stack.capacity() * size_of::<(usize, RecordTask<'_>)>());
        result
    }

    pub(super) fn queue(
        &mut self,
        stack: &mut RecordStack<'ast>,
        task: RecordTask<'ast>,
    ) -> Result<(), TextError> {
        Ok(push(stack, (self.depth, task), self.ledger)?)
    }

    pub(super) fn decoded_key(&mut self, key: Key) -> Result<Cow<'ast, str>, TextError> {
        match key {
            Key::Token(token) => self.decoded_name(token),
            Key::Fixed(name) => Ok(Cow::Borrowed(name)),
        }
    }

    fn dynamic_field(
        &mut self,
        field: &'ast Field,
        stack: &mut RecordStack<'ast>,
    ) -> Result<(), TextError> {
        if let Key::Token(token) = field.key {
            self.interpolation(token)?;
        }
        self.queue(stack, RecordTask::Dynamic(&field.value))
    }

    // A computed key determines its slot during lowering. Conservatively treat a
    // bare loop index here as a possible expression without imposing a slot type.
    fn dynamic_value(
        &mut self,
        value: &'ast Value,
        stack: &mut RecordStack<'ast>,
    ) -> Result<(), TextError> {
        match &value.kind {
            Form::Scalar(token) | Form::Param(token)
                if token.kind == Kind::Ident
                    && self.lexical_role(self.text(*token)) == Some(Role::Loop) =>
            {
                self.lookup_lexical(self.text(*token)).map(|_| ())
            }
            Form::Scalar(token) | Form::Param(token) => self.interpolation(*token),
            Form::Expr(_) => self.legacy_expression_references(value.span),
            Form::Record(fields) | Form::Tagged(_, fields) => {
                for field in fields.iter().rev() {
                    self.dynamic_field(field, stack)?;
                }
                Ok(())
            }
            Form::Array(items) => {
                self.queue_splice(stack, SpliceTask::Scoped(items, Element::Dynamic))
            }
            Form::If(branch) => {
                self.condition(&branch.condition)?;
                for items in [&branch.no, &branch.yes] {
                    self.queue_splice(stack, SpliceTask::Scoped(items, Element::Dynamic))?;
                }
                Ok(())
            }
            Form::Call(token, _)
                if is_builtin(self.text(*token)) || self.callable_id(*token).is_some() =>
            {
                self.expression(value).map(|_| ())
            }
            Form::Call(_, args) => {
                for arg in args.iter().rev() {
                    self.queue(stack, RecordTask::Dynamic(arg))?;
                }
                Ok(())
            }
            Form::NamedArg(_, inner) => self.queue(stack, RecordTask::Dynamic(inner)),
            Form::Unary(..)
            | Form::Binary(..)
            | Form::Index(..)
            | Form::Access(..)
            | Form::Pipe(_) => self.expression(value).map(|_| ()),
            Form::Number { .. } | Form::ParamType(_) => Ok(()),
        }
    }

    fn record_value_inner(
        &mut self,
        value: &'ast Value,
        rule: Rule,
        stack: &mut RecordStack<'ast>,
    ) -> Result<(), TextError> {
        self.tick(value.span)?;
        let kind = rule.record_kind().expect("Recipe record rule");
        if rule.is_selector()
            && let Some(selector) = selector_expression(value, self.source)
        {
            return match selector {
                Selector::Not(value) => self.queue(stack, RecordTask::Value(value, rule)),
                Selector::Many(_, terms) => {
                    terms.visit_reverse(|value| self.queue(stack, RecordTask::Value(value, rule)))
                }
            };
        }
        match &value.kind {
            Form::Record(fields) => self.check_fields(fields, rule, None, None, value.span, stack),
            Form::Tagged(token, fields) => {
                self.check_fields(fields, rule, Some(*token), None, value.span, stack)
            }
            Form::If(branch) if kind == RecordKind::Placement => {
                self.condition(&branch.condition)?;
                for items in [&branch.no, &branch.yes] {
                    self.queue_splice(
                        stack,
                        SpliceTask::RequireCount(value.span, 1, Element::Placement),
                    )?;
                    self.queue_splice(stack, SpliceTask::Scoped(items, Element::Placement))?;
                }
                Ok(())
            }
            Form::Call(name, args)
                if !(kind == RecordKind::Path && self.callable_id(*name).is_some())
                    && value_layouts(kind, self.text(*name)).is_some() =>
            {
                let call =
                    value_layouts(kind, self.text(*name)).expect("checked positional layout");
                self.call_fields(*name, args, call, None)
            }
            Form::Scalar(token) if record(kind).discriminator == Discriminator::External => {
                self.external_token(*token, rule)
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
                        let message = texture_slot_hint(Some(kind), value, self.source)
                            .unwrap_or_else(|| "expected a Recipe record".into());
                        return self.error("bzi.type_mismatch", value.span, message);
                    }
                };
                let fact = self.expression(value)?;
                self.require(&expected, &fact, value.span)
            }
        }
    }

    fn check_fields(
        &mut self,
        fields: &'ast [Field],
        rule: Rule,
        tag: Option<Token>,
        injected: Option<&'ast str>,
        span: TextSpan,
        stack: &mut RecordStack<'ast>,
    ) -> Result<(), TextError> {
        self.tick(span)?;
        let kind = rule.record_kind().expect("Recipe record rule");
        let descriptor = record(kind);
        let tag_name = tag.map(|token| self.decoded_name(token)).transpose()?;
        let tag_name = tag_name
            .as_deref()
            .map(|name| super::super::super::sugar::record_tag_alias(Some(kind), name));
        let tag =
            tag.filter(|_| !(kind == RecordKind::Path && tag_name == record_literal_tag(kind)));
        let mut keys = Vec::new();
        for field in fields {
            self.tick(field.value.span)?;
            push(&mut keys, self.decoded_key(field.key)?, self.ledger)?;
        }
        let assembly = kind == RecordKind::Placement && keys.iter().any(|name| name == "assembly");
        if let Discriminator::External = descriptor.discriminator {
            return self.external_record(fields, &keys, kind, tag_name, span, stack);
        }
        let variant = match descriptor.discriminator {
            Discriminator::Internal(field) => match tag.and(tag_name) {
                Some(name) => Some(Cow::Borrowed(name)),
                None => self.field_at(fields, &keys, &[field.name])?,
            },
            Discriminator::None => {
                if tag_name.is_some_and(|tag| !accepts_literal_tag(kind, tag)) {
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
        let variant = variant.as_deref();
        if kind == RecordKind::Node
            && let Some(op) = variant
        {
            self.check_node_axis(op, tag.map_or(span, |token| token.span))?;
        }
        let align = kind == RecordKind::Node && variant == Some("align");
        if let Some(variant) = variant
            && descriptor.variant(variant).is_none()
        {
            return self.error(
                "bzi.unknown_variant",
                tag.map_or(span, |token| token.span),
                variant_message(descriptor, variant, |_| true),
            );
        }
        let flat = flattened_record(kind, variant);
        let using_flat = if let Some(flat) = flat {
            match flat.uses_flat_fields(keys.iter().map(Cow::as_ref)) {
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
        let inner_variant = match inner.map(|flat| record(flat.inner).discriminator) {
            Some(Discriminator::Internal(field)) => self.field_at(fields, &keys, &[field.name])?,
            _ => None,
        };
        let inner_variant = inner_variant.as_deref();
        let is_deform_record = kind == RecordKind::Deform
            || inner.is_some_and(|flat| flat.inner == RecordKind::Deform);
        if is_deform_record
            && let Some((field, _)) = fields.iter().zip(&keys).find(|(_, key)| *key == "anchor")
        {
            self.check_deform_anchor(inner_variant.or(variant), &field.value)?;
        }
        let mut uniform_index = None;
        for (index, key) in keys.iter_mut().enumerate() {
            if uniform_radius(kind, variant, key) {
                uniform_index.get_or_insert(index);
            }
            if let Some(canonical) = field_alias(kind, variant, key)
                .or_else(|| field_alias(inner?.inner, inner_variant, key))
            {
                *key = Cow::Borrowed(canonical);
            }
        }
        let mut seen = BTreeMap::new();
        let pending = stack.len();
        for (index, (field, name)) in fields.iter().zip(&keys).enumerate() {
            let factor = texture_factor(kind, variant, name);
            let name = factor.map_or(name.as_ref(), |factor| factor.wire_key);
            if name.contains(['{', '}']) {
                self.dynamic_field(field, stack)?;
                continue;
            }
            let key_span = match field.key {
                Key::Token(token) => token.span,
                Key::Fixed(_) => field.value.span,
            };
            self.seen_field(&mut seen, name, &field.value, key_span)?;
            if is_deform_record && name == "anchor" {
                continue;
            }
            if assembly && self.assembly_placement_field(name, &field.value)? {
                continue;
            }
            if let Some(factor) = factor {
                self.apply_rule(&field.value, Rule::TextureFactor(factor))?;
                continue;
            }
            if uniform_index == Some(index) {
                self.seen_field(&mut seen, "radius_top", &field.value, key_span)?;
            }
            if injected == Some(name) {
                self.error(
                    "bzi.pipe_source",
                    if align { key_span } else { field.value.span },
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
            if kind == RecordKind::AxisAlign
                && name == "offset"
                && let Form::Number { token, negative } = field.value.kind
                && let Err(error) = units::number(self.text(token), negative, self.ledger)
            {
                if error.kind != crate::error::ModelErrorKind::InvalidRecipe {
                    return Err(TextError::at(error, field.value.span));
                }
                self.error("bzi.invalid_number", field.value.span, error.message)?;
                continue;
            }
            if let Some(metadata) = descriptor
                .field(variant, name)
                .or_else(|| place_on_top_field(kind, variant, name))
                .or_else(|| socket_gap_field(kind, variant, name))
                .or_else(|| {
                    descriptor
                        .untagged_fields
                        .is_none()
                        .then(|| descriptor.field(None, name))
                        .flatten()
                })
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
                self.queue_field(
                    fields,
                    &keys,
                    &field.value,
                    metadata,
                    (rule, variant),
                    stack,
                )?;
            } else if let Some(metadata) =
                inner.and_then(|flat| record(flat.inner).field(inner_variant, name))
            {
                self.queue_field(
                    fields,
                    &keys,
                    &field.value,
                    metadata,
                    (
                        Rule::Record(inner.expect("inner field").inner),
                        inner_variant,
                    ),
                    stack,
                )?;
            } else {
                if !matches!(descriptor.discriminator, Discriminator::Internal(_))
                    || variant.is_some()
                    || descriptor.untagged_fields.is_some()
                {
                    self.error(
                        "bzi.unknown_field",
                        if align || kind == RecordKind::AxisAlign {
                            key_span
                        } else {
                            field.value.span
                        },
                        unknown_record_field(kind, variant, name),
                    )?;
                }
                self.queue(stack, RecordTask::Unknown(&field.value))?;
            }
        }
        stack[pending..].reverse();
        if kind == RecordKind::Material {
            self.warn_unlit_emissive_strength(&seen)?;
        }
        if align
            && ALIGN_AXES
                .iter()
                .all(|axis| seen.get(axis).is_none_or(|value| self.is_null(value)))
        {
            self.error("bzi.missing_field", span, ALIGN_AXES_REQUIRED)?;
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
            None,
            span,
        )?;
        let local_fields = match variant {
            Some(tag) => descriptor.variant(tag).map(|variant| variant.fields),
            None => descriptor.untagged_fields,
        };
        if let Some(local_fields) = local_fields {
            self.required_fields(
                local_fields,
                &seen,
                injected,
                inner.map(|flat| flat.outer.name),
                variant.filter(|_| kind == RecordKind::Node),
                span,
            )?;
        }
        if let Some(flat) = inner {
            let inner_record = record(flat.inner);
            self.required_fields(inner_record.fields, &seen, None, None, None, span)?;
            if let Some(variant) = inner_variant.and_then(|tag| inner_record.variant(tag)) {
                self.required_fields(variant.fields, &seen, None, None, None, span)?;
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

    fn seen_field<'key>(
        &mut self,
        seen: &mut BTreeMap<&'key str, &'ast Value>,
        name: &'key str,
        value: &'ast Value,
        span: TextSpan,
    ) -> Result<(), TextError> {
        if seen.contains_key(name) {
            self.ledger.charge_memory(name.len())?;
            self.error(
                "bzi.duplicate_field",
                span,
                format!("duplicate field `{name}`"),
            )
        } else {
            charge_map_entry::<&str, &Value>(self.ledger)?;
            seen.insert(name, value);
            Ok(())
        }
    }

    fn external_record(
        &mut self,
        fields: &'ast [Field],
        keys: &[Cow<'ast, str>],
        kind: RecordKind,
        tag: Option<&str>,
        span: TextSpan,
        stack: &mut RecordStack<'ast>,
    ) -> Result<(), TextError> {
        let descriptor = record(kind);
        if let Some(tag) = tag {
            if let Some(field) = descriptor.field(Some(tag), tag)
                && let FieldShape::Record(inner) = field.slot.shape
            {
                return self.queue(
                    stack,
                    RecordTask::Fields(fields, Rule::Record(inner), None, None, span),
                );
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
        for (field, name) in fields.iter().zip(keys).rev() {
            let name = name.as_ref();
            if name.contains(['{', '}']) {
                self.dynamic_field(field, stack)?;
                continue;
            }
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
                self.queue_field(
                    fields,
                    keys,
                    &field.value,
                    metadata,
                    (Rule::Record(kind), None),
                    stack,
                )?;
            } else {
                self.error(
                    "bzi.unknown_variant",
                    field.value.span,
                    variant_message(descriptor, name, |_| true),
                )?;
                self.queue(stack, RecordTask::Unknown(&field.value))?;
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
        node_variant: Option<&str>,
        span: TextSpan,
    ) -> Result<(), TextError> {
        for (index, field) in fields.iter().enumerate() {
            if field.required
                && injected != Some(field.name)
                && flattened != Some(field.name)
                && !inferred_segments(RecordKind::Node, node_variant, field.name)
                && !seen.contains_key(field.name)
            {
                self.ledger.charge_memory(30 + field.name.len())?;
                self.error(
                    "bzi.missing_field",
                    span,
                    format!("missing required field `{}`", field.name),
                )?;
            }
            if let Some(
                group @ (MutualExclusionGroup::ExactlyOne(_) | MutualExclusionGroup::AtMostOne(_)),
            ) = field.mutual_exclusion_group
                && !fields[..index]
                    .iter()
                    .any(|f| f.mutual_exclusion_group == field.mutual_exclusion_group)
            {
                let count = fields
                    .iter()
                    .filter(|f| {
                        f.mutual_exclusion_group == field.mutual_exclusion_group
                            && (injected == Some(f.name)
                                || seen.get(f.name).is_some_and(|v| !self.is_null(v)))
                    })
                    .count();
                if let MutualExclusionGroup::ExactlyOne(group) = group
                    && count != 1
                {
                    self.ledger.charge_memory(45 + group.len())?;
                    self.error(
                        "bzi.exactly_one_field",
                        span,
                        format!("exactly one non-null field is required in `{group}`"),
                    )?;
                }
                if let MutualExclusionGroup::AtMostOne(group) = group
                    && count > 1
                {
                    self.ledger.charge_memory(40 + group.len())?;
                    self.error(
                        "bzi.mutually_exclusive_fields",
                        span,
                        format!("at most one non-null field is allowed in `{group}`"),
                    )?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn field_at(
        &mut self,
        mut fields: &[Field],
        keys: &[Cow<'ast, str>],
        path: &[&str],
    ) -> Result<Option<Cow<'ast, str>>, TextError> {
        for (index, key) in path.iter().enumerate() {
            let field = if index == 0 {
                fields
                    .iter()
                    .zip(keys)
                    .find(|(_, name)| name.as_ref() == *key)
                    .map(|(field, _)| field)
            } else {
                let mut found = None;
                for field in fields {
                    self.tick(field.value.span)?;
                    if self.decoded_key(field.key)? == *key {
                        found = Some(field);
                        break;
                    }
                }
                found
            };
            let Some(field) = field else {
                return Ok(None);
            };
            match &field.value.kind {
                Form::Record(inner) => fields = inner,
                Form::Tagged(tag, inner) => {
                    if index + 2 == path.len() {
                        return Ok(Some(self.decoded_name(*tag)?));
                    }
                    fields = inner;
                }
                Form::Scalar(token) if index + 1 == path.len() => {
                    return Ok(Some(self.decoded_name(*token)?));
                }
                _ => return Ok(None),
            }
        }
        Ok(None)
    }
}
