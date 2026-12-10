//! Lower compound values using a bounded, ledger-accounted stack.
//! The JSON nesting limit must also work on small native and WASM stacks.

use std::slice::Iter;

use super::expand::Iterations;
use super::*;
use crate::recipe::metadata::{Discriminator, ScalarWidth};
use crate::recipe::text::sugar::{self, FlattenedRecord};

mod assembly;
mod selectors;
mod slots;

pub(super) use assembly::AssemblyPrefix;
use selectors::SelectorFrame;

struct RecordFrame<'v> {
    fields: Iter<'v, Field>,
    rule: Rule,
    id: usize,
    variant: Option<&'static str>,
    fields_all: &'v [Field],
    pipe_key: Option<&'static str>,
    flat: Option<FlatFrame>,
    object: Map<String, Json>,
    pending: Option<PendingField>,
    deform_anchor: Option<&'v Value>,
}

struct PendingField {
    key: String,
    flattened: bool,
    uniform_radius: bool,
    span: TextSpan,
    key_span: TextSpan,
}

struct FlatFrame {
    rule: Rule,
    variant: Option<&'static str>,
    key: &'static str,
    id: usize,
    object: Map<String, Json>,
}

struct ArrayFrame<'v> {
    items: Iter<'v, Item<Value>>,
    nested: Vec<ArrayScope<'v>>,
    element: Rule,
    parent: usize,
    output: Vec<Json>,
    binding_mark: usize,
}

struct ArrayScope<'v> {
    repeat: Option<(&'v Repeat<Value>, Iterations)>,
    resume: Iter<'v, Item<Value>>,
    binding_mark: usize,
}

impl<'v> ArrayFrame<'v> {
    fn new(
        items: &'v [Item<Value>],
        element: Rule,
        parent: usize,
        output: Vec<Json>,
        binding_mark: usize,
    ) -> Self {
        Self {
            items: items.iter(),
            nested: Vec::new(),
            element,
            parent,
            output,
            binding_mark,
        }
    }
}

enum Task<'v> {
    Value {
        value: &'v Value,
        rule: Rule,
        id: usize,
        key_span: Option<TextSpan>,
    },
    Record {
        fields: &'v [Field],
        rule: Rule,
        id: usize,
        tag: Option<Token>,
        source: Option<&'v str>,
    },
    Fields(Box<RecordFrame<'v>>),
    Elements(ArrayFrame<'v>),
    SelectorTerms(SelectorFrame<'v>),
    ExternalTag(String),
    EndPlacement,
}

impl<'a> Lowerer<'a, '_> {
    pub(super) fn append_value(
        &mut self,
        value: &Value,
        collection: &str,
        parent: usize,
        output: &mut Vec<Json>,
    ) -> Result<(), TextError> {
        self.json_bytes.add(usize::from(!output.is_empty()))?;
        let id = self.map.index(parent, output.len(), self.ledger)?;
        let item = self.value(value, Rule::for_collection(collection), id, None)?;
        Ok(push(output, item, self.ledger)?)
    }

    pub(super) fn append_roots(
        &mut self,
        value: &Value,
        parent: usize,
        output: &mut Vec<Json>,
    ) -> Result<(), TextError> {
        let Form::Array(values) = &value.kind else {
            return Err(TextError::invalid(
                value.span,
                "expected an array of root placements",
            ));
        };
        self.origin(parent, value.span, None)?;
        self.elements(values, Rule::for_collection("roots"), parent, output)
    }

    pub(super) fn value(
        &mut self,
        value: &Value,
        rule: Rule,
        id: usize,
        key_span: Option<TextSpan>,
    ) -> Result<Json, TextError> {
        self.tree(Task::Value {
            value,
            rule,
            id,
            key_span,
        })
    }

    pub(super) fn record(
        &mut self,
        fields: &[Field],
        rule: Rule,
        id: usize,
        tag: Option<Token>,
        source: Option<&str>,
    ) -> Result<Json, TextError> {
        self.tree(Task::Record {
            fields,
            rule,
            id,
            tag,
            source,
        })
    }

    pub(super) fn elements(
        &mut self,
        values: &[Item<Value>],
        element: Rule,
        parent: usize,
        output: &mut Vec<Json>,
    ) -> Result<(), TextError> {
        let frame = ArrayFrame::new(
            values,
            element,
            parent,
            std::mem::take(output),
            self.bindings.len(),
        );
        self.local_depth += 1;
        let Json::Array(array) = self.tree(Task::Elements(frame))? else {
            unreachable!()
        };
        *output = array;
        Ok(())
    }

    fn tree(&mut self, initial: Task<'_>) -> Result<Json, TextError> {
        let mut tasks = Vec::new();
        push(&mut tasks, initial, self.ledger)?;
        let mut result = None;
        while let Some(task) = tasks.pop() {
            self.control.check()?;
            match task {
                Task::Value {
                    value,
                    rule,
                    id,
                    key_span,
                } => {
                    self.ledger.charge_work(1)?;
                    let mut value = value;
                    if rule.record_kind() == Some(Record::Placement) {
                        while let Form::If(branch) = &value.kind {
                            value = self.placement_branch(branch, value.span)?;
                        }
                        if let Form::Record(fields) | Form::Tagged(_, fields) = &value.kind
                            && let Some(call) = self.assembly_field(fields, "assembly")?
                        {
                            self.origin(id, value.span, key_span)?;
                            result = Some(self.assembly_placement(fields, call, id, value.span)?);
                            continue;
                        }
                        self.placement_depth += 1;
                        self.ledger
                            .check_depth(self.placement_depth)
                            .map_err(|error| TextError::at(error, value.span))?;
                        self.ledger.charge_nodes(1)?;
                        self.ledger.charge_instances(1)?;
                        push(&mut tasks, Task::EndPlacement, self.ledger)?;
                    }
                    self.origin(id, value.span, key_span)?;
                    if matches!(rule, Rule::TextureFactor(_)) {
                        result = Some(self.leaf(value, rule, id)?);
                        continue;
                    }
                    if rule.is_selector()
                        && let Some(selector) = sugar::selector_expression(value, self.source)
                    {
                        self.selector(selector, rule, id, value.span, &mut tasks)?;
                        continue;
                    }
                    match &value.kind {
                        Form::Record(fields) => push(
                            &mut tasks,
                            Task::Record {
                                fields,
                                rule,
                                id,
                                tag: None,
                                source: None,
                            },
                            self.ledger,
                        )?,
                        Form::Tagged(tag, fields)
                            if !matches!(
                                rule.bare_name(),
                                crate::recipe::metadata::BareNameRule::DefRef
                            ) =>
                        {
                            push(
                                &mut tasks,
                                Task::Record {
                                    fields,
                                    rule,
                                    id,
                                    tag: Some(*tag),
                                    source: None,
                                },
                                self.ledger,
                            )?
                        }
                        Form::Array(items) => {
                            self.json_bytes.add(2)?;
                            self.local_depth += 1;
                            push(
                                &mut tasks,
                                Task::Elements(ArrayFrame::new(
                                    items,
                                    rule.element(),
                                    id,
                                    Vec::new(),
                                    self.bindings.len(),
                                )),
                                self.ledger,
                            )?;
                        }
                        _ => result = Some(self.leaf(value, rule, id)?),
                    }
                }
                Task::Record {
                    fields,
                    rule,
                    id,
                    tag,
                    source,
                } => {
                    let frame = self.record_frame(fields, rule, id, tag, source, &mut tasks)?;
                    if let Some(frame) = frame {
                        push(&mut tasks, Task::Fields(Box::new(frame)), self.ledger)?;
                    }
                }
                Task::Fields(mut frame) => {
                    if let Some(pending) = frame.pending.take() {
                        let object = if pending.flattened {
                            &mut frame.flat.as_mut().expect("flattened field").object
                        } else {
                            &mut frame.object
                        };
                        self.insert(object, pending.key, result.take().expect("lowered field"))?;
                        if pending.uniform_radius {
                            self.copy_uniform_radius(
                                object,
                                frame.id,
                                pending.span,
                                pending.key_span,
                            )?;
                        }
                    }
                    if let Some(field) = frame.fields.next() {
                        let (mut key, key_span) = self.key(field, &field.value)?;
                        let record = frame.rule.record_kind();
                        if key == "anchor"
                            && (record == Some(Record::Deform)
                                || frame.flat.as_ref().is_some_and(|flat| {
                                    flat.rule.record_kind() == Some(Record::Deform)
                                }))
                        {
                            if frame.deform_anchor.replace(&field.value).is_some() {
                                return Err(duplicate(&key, key_span));
                            }
                            push(&mut tasks, Task::Fields(frame), self.ledger)?;
                            continue;
                        }
                        let factor = record
                            .and_then(|kind| sugar::texture_factor(kind, frame.variant, &key));
                        let uniform = record
                            .is_some_and(|kind| sugar::uniform_radius(kind, frame.variant, &key));
                        let canonical = record
                            .and_then(|kind| sugar::field_alias(kind, frame.variant, &key))
                            .or_else(|| {
                                let flat = frame.flat.as_ref()?;
                                sugar::field_alias(flat.rule.record_kind()?, flat.variant, &key)
                            });
                        if let Some(canonical) = factor.map(|factor| factor.wire_key).or(canonical)
                        {
                            key = self.copy_string(canonical)?;
                        }
                        if frame.rule.is_frame_spec() && frame.variant == Some("explicit") {
                            let canonical = sugar::frame_field_alias(&key);
                            if canonical != key {
                                key = self.copy_string(canonical)?;
                            }
                        }
                        if frame.pipe_key == Some(key.as_str()) {
                            return Err(TextError::invalid(
                                key_span,
                                "a piped stage already has a source",
                            ));
                        }
                        let flat_rule = frame.flat.as_ref().and_then(|flat| {
                            let rule = flat.rule.field_with_sibling(&key, flat.variant, |_| None);
                            rule.descriptor().map(|_| rule)
                        });
                        let (object, parent, rule) = if let Some(rule) = flat_rule {
                            let flat = frame.flat.as_ref().expect("flattened field");
                            (&flat.object, flat.id, rule)
                        } else {
                            let rule = if frame.variant.is_none()
                                && matches!(frame.rule, Rule::Parameter(_))
                            {
                                frame.rule.field(&key, "float", Dimension::Other)
                            } else if let Some(rule) = frame.rule.map_value() {
                                rule
                            } else {
                                frame.rule.field_with_sibling(&key, frame.variant, |path| {
                                    self.sibling(frame.fields_all, path)
                                })
                            };
                            (&frame.object, frame.id, rule)
                        };
                        let rule = factor.map_or(rule, Rule::TextureFactor);
                        if rule.descriptor().is_none()
                            && let Some(kind) = record
                            && (kind == Record::AxisAlign
                                || (kind == Record::Node && frame.variant == Some("align")))
                        {
                            return Err(TextError::coded(
                                "bzi.unknown_field",
                                key_span,
                                sugar::unknown_record_field(kind, frame.variant, &key),
                            ));
                        }
                        if self.in_part()
                            && frame.rule.record_kind() == Some(Record::FaceSelector)
                            && key == "material"
                        {
                            return Err(TextError::coded(
                                "bzi.private_material_selector",
                                key_span,
                                "numeric material selectors are not allowed in a part; use a face tag",
                            ));
                        }
                        self.ensure_unique(object, &key, key_span)?;
                        if uniform {
                            self.ensure_unique(object, "radius_top", key_span)?;
                        }
                        self.json_bytes.field(&key, !object.is_empty())?;
                        let id = self.map.key(parent, &key, self.ledger)?;
                        frame.pending = Some(PendingField {
                            key,
                            flattened: flat_rule.is_some(),
                            uniform_radius: uniform,
                            span: field.value.span,
                            key_span,
                        });
                        if matches!(frame.rule, Rule::Parameter(_))
                            && rule.descriptor().is_some_and(|field| field.name == "type")
                            && match field.value.kind {
                                Form::ParamType(_) => true,
                                Form::Scalar(token) => {
                                    Dim::named(token.text(self.source).trim_matches('"')).is_some()
                                }
                                _ => false,
                            }
                        {
                            self.origin(id, field.value.span, Some(key_span))?;
                            self.json_bytes.value("float")?;
                            result = Some(Json::String(self.copy_string("float")?));
                            push(&mut tasks, Task::Fields(frame), self.ledger)?;
                            continue;
                        }
                        push(&mut tasks, Task::Fields(frame), self.ledger)?;
                        push(
                            &mut tasks,
                            Task::Value {
                                value: &field.value,
                                rule,
                                id,
                                key_span: Some(key_span),
                            },
                            self.ledger,
                        )?;
                    } else {
                        if let Some(mut flat) = frame.flat.take() {
                            if let Some(anchor) = frame.deform_anchor {
                                self.lower_deform_anchor(&mut flat.object, anchor)?;
                            }
                            self.insert_fixed(
                                &mut frame.object,
                                flat.key,
                                Json::Object(flat.object),
                            )?;
                        } else if let Some(anchor) = frame.deform_anchor {
                            self.lower_deform_anchor(&mut frame.object, anchor)?;
                        }
                        result = Some(Json::Object(frame.object));
                    }
                }
                Task::Elements(mut frame) => {
                    if let Some(item) = result.take() {
                        push(&mut frame.output, item, self.ledger)?;
                    }
                    if let Some(value) = self.next_element(&mut frame)? {
                        self.json_bytes.add(usize::from(!frame.output.is_empty()))?;
                        let id = self
                            .map
                            .index(frame.parent, frame.output.len(), self.ledger)?;
                        let rule = frame.element;
                        push(&mut tasks, Task::Elements(frame), self.ledger)?;
                        push(
                            &mut tasks,
                            Task::Value {
                                value,
                                rule,
                                id,
                                key_span: None,
                            },
                            self.ledger,
                        )?;
                    } else {
                        let bytes = product(frame.nested.capacity(), size_of::<ArrayScope<'_>>())?;
                        drop(frame.nested);
                        self.ledger.release_memory(bytes);
                        self.local_depth -= 1;
                        self.bindings.truncate(frame.binding_mark);
                        result = Some(Json::Array(frame.output));
                    }
                }
                Task::SelectorTerms(frame) => self.selector_term(frame, &mut result, &mut tasks)?,
                Task::ExternalTag(key) => {
                    let mut object = Map::new();
                    self.insert(
                        &mut object,
                        key,
                        result.take().expect("lowered tagged record"),
                    )?;
                    result = Some(Json::Object(object));
                }
                Task::EndPlacement => self.placement_depth -= 1,
            }
        }
        let bytes = product(tasks.capacity(), size_of::<Task<'_>>())?;
        drop(tasks);
        self.ledger.release_memory(bytes);
        Ok(result.expect("lowered value"))
    }

    fn placement_branch<'v>(
        &mut self,
        mut branch: &'v Conditional<Value>,
        span: TextSpan,
    ) -> Result<&'v Value, TextError> {
        loop {
            match self.active_branch(branch)? {
                [Item::Entry(value)] => return Ok(value),
                [Item::If(nested)] => branch = nested,
                _ => {
                    return Err(TextError::invalid(
                        span,
                        "expected one placement per branch",
                    ));
                }
            }
        }
    }

    fn record_frame<'v>(
        &mut self,
        fields: &'v [Field],
        rule: Rule,
        id: usize,
        tag: Option<Token>,
        source: Option<&str>,
        tasks: &mut Vec<Task<'v>>,
    ) -> Result<Option<RecordFrame<'v>>, TextError> {
        self.json_bytes.add(2)?;
        let mut object = Map::new();
        let record = rule.record_kind();
        let op = tag.map_or("", |token| {
            sugar::record_tag_alias(record, token.text(self.source))
        });
        let tag = tag.filter(|_| {
            !(record == Some(Record::Path) && sugar::record_literal_tag(Record::Path) == Some(op))
        });
        let variant = if tag.is_some() {
            rule.record_descriptor()
                .and_then(|record| record.variant(op))
                .map(|variant| variant.name)
        } else {
            let variant = self.authored_variant(rule, fields);
            if rule.is_frame_spec() && self.sibling(fields, &["kind"]).is_none() {
                let span = fields
                    .first()
                    .map_or(TextSpan::new(0, 0), |field| field.value.span);
                self.generated_field(&mut object, id, "kind", "explicit", span)?;
                Some("explicit")
            } else {
                variant
            }
        };
        if let Some(token) = tag {
            if let Some(field) = rule.tag() {
                self.generated_field(&mut object, id, field, op, token.span)?;
            } else if rule.external_tag() {
                self.json_bytes.field(op, false)?;
                let id = self.map.key(id, op, self.ledger)?;
                self.origin(id, token.span, Some(token.span))?;
                let key = self.copy_string(op)?;
                push(tasks, Task::ExternalTag(key), self.ledger)?;
                push(
                    tasks,
                    Task::Record {
                        fields,
                        rule: rule.field(op, "", Dimension::Other),
                        id,
                        tag: None,
                        source: None,
                    },
                    self.ledger,
                )?;
                return Ok(None);
            } else if !record.is_some_and(|record| sugar::accepts_literal_tag(record, op)) {
                return Err(TextError::invalid(
                    token.span,
                    "tagged record is not supported here",
                ));
            }
        }
        let pipe_key = if let Some(source) = source {
            let token = tag.expect("piped operation tag");
            self.require_pipe_source(op, token.span)?;
            let key = sugar::pipe_input(op).expect("validated pipe input").name;
            self.generated_field(&mut object, id, key, source, token.span)?;
            Some(key)
        } else {
            None
        };
        let flat = if let Some(flat) =
            record.and_then(|record| sugar::flattened_record(record, variant))
        {
            let needed = flat
                .uses_flat_fields(fields.iter().map(|field| self.raw_key(field)))
                .map_err(|_| {
                    TextError::invalid(
                        tag.map_or_else(
                            || {
                                fields
                                    .first()
                                    .map_or(TextSpan::new(0, 0), |field| field.value.span)
                            },
                            |tag| tag.span,
                        ),
                        "cannot mix flattened and nested record fields",
                    )
                })?;
            if needed {
                Some(self.flat_frame(flat, fields, &object, id)?)
            } else {
                None
            }
        } else {
            None
        };
        Ok(Some(RecordFrame {
            fields: fields.iter(),
            rule,
            id,
            variant,
            fields_all: fields,
            pipe_key,
            flat,
            object,
            pending: None,
            deform_anchor: None,
        }))
    }

    fn next_element<'v>(
        &mut self,
        frame: &mut ArrayFrame<'v>,
    ) -> Result<Option<&'v Value>, TextError> {
        loop {
            if let Some(item) = frame.items.next() {
                self.ledger.charge_work(1)?;
                match item {
                    Item::Entry(value) => return Ok(Some(value)),
                    Item::For(repeat) => {
                        let mut remaining = self.iterations(repeat)?;
                        let binding_mark = self.bindings.len();
                        if self.next_iteration(repeat, &mut remaining)? {
                            let resume = std::mem::replace(&mut frame.items, repeat.body.iter());
                            push(
                                &mut frame.nested,
                                ArrayScope {
                                    repeat: Some((repeat, remaining)),
                                    resume,
                                    binding_mark,
                                },
                                self.ledger,
                            )?;
                        }
                    }
                    Item::If(branch) => {
                        let selected = self.active_branch(branch)?;
                        let resume = std::mem::replace(&mut frame.items, selected.iter());
                        push(
                            &mut frame.nested,
                            ArrayScope {
                                repeat: None,
                                resume,
                                binding_mark: self.bindings.len(),
                            },
                            self.ledger,
                        )?;
                    }
                    Item::Let { name, ty, value } => self.let_binding(*name, ty.as_ref(), value)?,
                    Item::Assert { condition, message } => {
                        self.assertion(condition, message.as_ref())?
                    }
                }
            } else if let Some(active) = frame.nested.last_mut() {
                self.bindings.truncate(active.binding_mark);
                if let Some((repeat, remaining)) = &mut active.repeat {
                    self.pop_iteration();
                    if self.next_iteration(repeat, remaining)? {
                        frame.items = repeat.body.iter();
                        continue;
                    }
                }
                let scope = frame.nested.pop().expect("active array scope");
                frame.items = scope.resume;
            } else {
                return Ok(None);
            }
        }
    }

    fn raw_key(&self, field: &Field) -> &'a str {
        match field.key {
            Key::Fixed(key) => key,
            Key::Token(key) => key.text(self.source).trim_matches('"'),
        }
    }

    fn authored_variant(&self, rule: Rule, fields: &[Field]) -> Option<&'static str> {
        let descriptor = rule.record_descriptor()?;
        let Discriminator::Internal(tag) = descriptor.discriminator else {
            return None;
        };
        let variant = self.sibling(fields, &[tag.name])?;
        let variant = if matches!(rule, Rule::Parameter(_)) && Dim::named(variant).is_some() {
            "float"
        } else {
            variant
        };
        Some(descriptor.variant(variant)?.name)
    }

    fn sibling(&self, fields: &[Field], path: &[&str]) -> Option<&'a str> {
        let (key, rest) = path.split_first()?;
        let value = &fields
            .iter()
            .find(|field| self.raw_key(field) == *key)?
            .value;
        match (&value.kind, rest) {
            (Form::Scalar(token), []) => Some(token.text(self.source).trim_matches('"')),
            (Form::Tagged(token, _), [key]) if *key == "kind" => Some(token.text(self.source)),
            (Form::Record(fields) | Form::Tagged(_, fields), _) => self.sibling(fields, rest),
            _ => None,
        }
    }

    fn flat_frame(
        &mut self,
        flat: FlattenedRecord,
        fields: &[Field],
        object: &Map<String, Json>,
        parent: usize,
    ) -> Result<FlatFrame, TextError> {
        let key = flat.outer.name;
        let rule = Rule::Record(flat.inner);
        self.json_bytes.field(key, !object.is_empty())?;
        self.json_bytes.add(2)?;
        let id = self.map.key(parent, key, self.ledger)?;
        Ok(FlatFrame {
            rule,
            variant: self.authored_variant(rule, fields),
            key,
            id,
            object: Map::new(),
        })
    }
}
