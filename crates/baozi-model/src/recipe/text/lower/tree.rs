//! Lower compound values using a bounded, ledger-accounted stack.
//! The JSON nesting limit must also work on small native and WASM stacks.

use std::{ops::Range, slice::Iter};

use super::*;

struct RecordFrame<'v> {
    fields: Iter<'v, Field>,
    rule: Rule,
    id: usize,
    tag: Option<Token>,
    amplitude: Dimension,
    piped: bool,
    object: Map<String, Json>,
    pending: Option<String>,
}

struct ArrayFrame<'v> {
    items: Iter<'v, Item<Value>>,
    loops: Vec<ArrayLoop<'v>>,
    element: Rule,
    parent: usize,
    output: Vec<Json>,
}

struct ArrayLoop<'v> {
    repeat: &'v Repeat<Value>,
    remaining: Range<u64>,
    resume: Iter<'v, Item<Value>>,
}

impl<'v> ArrayFrame<'v> {
    fn new(items: &'v [Item<Value>], element: Rule, parent: usize, output: Vec<Json>) -> Self {
        Self {
            items: items.iter(),
            loops: Vec::new(),
            element,
            parent,
            output,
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
    Fields(RecordFrame<'v>),
    Elements(ArrayFrame<'v>),
    ExternalTag(String),
    EndPlacement,
}

impl Lowerer<'_, '_> {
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
        let frame = ArrayFrame::new(values, element, parent, std::mem::take(output));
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
            match task {
                Task::Value {
                    value,
                    rule,
                    id,
                    key_span,
                } => {
                    self.ledger.charge_work(1)?;
                    self.origin(id, value.span, key_span)?;
                    if matches!(rule, Rule::Record(Record::Placement)) {
                        self.placement_depth += 1;
                        self.ledger
                            .check_depth(self.placement_depth)
                            .map_err(|error| TextError::at(error, value.span))?;
                        self.ledger.charge_nodes(1)?;
                        self.ledger.charge_instances(1)?;
                        push(&mut tasks, Task::EndPlacement, self.ledger)?;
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
                        Form::Tagged(tag, fields) => push(
                            &mut tasks,
                            Task::Record {
                                fields,
                                rule,
                                id,
                                tag: Some(*tag),
                                source: None,
                            },
                            self.ledger,
                        )?,
                        Form::Array(items) => {
                            self.json_bytes.add(2)?;
                            push(
                                &mut tasks,
                                Task::Elements(ArrayFrame::new(
                                    items,
                                    rule.element(),
                                    id,
                                    Vec::new(),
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
                        push(&mut tasks, Task::Fields(frame), self.ledger)?;
                    }
                }
                Task::Fields(mut frame) => {
                    if let Some(key) = frame.pending.take() {
                        self.insert(
                            &mut frame.object,
                            key,
                            result.take().expect("lowered field"),
                        )?;
                    }
                    if let Some(field) = frame.fields.next() {
                        let (key, key_span) = self.key(field, &field.value)?;
                        if frame.piped && key == "source" {
                            return Err(TextError::invalid(
                                key_span,
                                "a piped stage already has a source",
                            ));
                        }
                        self.ensure_unique(&frame.object, &key, key_span)?;
                        self.json_bytes.field(&key, !frame.object.is_empty())?;
                        let id = self.map.key(frame.id, &key, self.ledger)?;
                        let op = frame.tag.map_or("", |token| token.text(self.source));
                        let rule = frame.rule.field(&key, op, frame.amplitude);
                        frame.pending = Some(key);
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
                        let bytes = product(frame.loops.capacity(), size_of::<ArrayLoop<'_>>())?;
                        drop(frame.loops);
                        self.ledger.release_memory(bytes);
                        result = Some(Json::Array(frame.output));
                    }
                }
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

    fn leaf(&mut self, value: &Value, rule: Rule, id: usize) -> Result<Json, TextError> {
        let scalar = match &value.kind {
            Form::Scalar(token)
                if matches!(rule, Rule::Record(Record::Attach))
                    && token.kind == Kind::Ident
                    && token.text(self.source) == "on_top" =>
            {
                return self.on_top_literal(token.span, id);
            }
            Form::Scalar(token) => self.scalar(*token)?,
            Form::Number { token, negative } => {
                let raw = token.text(self.source);
                self.check_unit(*token, rule.dimension())?;
                super::super::units::number(raw, *negative, self.ledger)
                    .map(Json::Number)
                    .map_err(|error| TextError::at(error, value.span))?
            }
            Form::Call(name, args) => return self.value_call(*name, args, rule, id),
            Form::Param(token) => {
                if token.kind == Kind::Ident
                    && let Some(index) = self.loop_value(token.text(self.source))
                {
                    Json::from(index)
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
                return self.expression(range.clone(), rule.dimension(), id, value.span);
            }
            _ => unreachable!("compound value handled by work stack"),
        };
        self.json_bytes
            .value(&scalar)
            .map_err(|error| TextError::at(error, value.span))?;
        Ok(scalar)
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
        let record = match rule {
            Rule::Record(record) => Some(record),
            _ => None,
        };
        let op = tag.map_or("", |token| token.text(self.source));
        let amplitude = if matches!(record, Some(Record::Motion)) {
            self.channel_dimension(fields)?
        } else {
            Dimension::Other
        };
        if let Some(token) = tag {
            if let Some(field) = record.and_then(Record::tag) {
                self.generated_field(&mut object, id, field, op, token.span)?;
            } else if record.is_some_and(Record::external_tag) {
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
            } else if !(matches!(record, Some(Record::Placement)) && op == "root") {
                return Err(TextError::invalid(
                    token.span,
                    "tagged record is not supported here",
                ));
            }
        }
        if let Some(source) = source {
            let token = tag.expect("piped operation tag");
            self.require_pipe_source(op, token.span)?;
            self.generated_field(&mut object, id, "source", source, token.span)?;
        }
        Ok(Some(RecordFrame {
            fields: fields.iter(),
            rule,
            id,
            tag,
            amplitude,
            piped: source.is_some(),
            object,
            pending: None,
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
                        if !matches!(frame.element, Rule::Record(Record::Placement)) {
                            return Err(TextError::invalid(
                                repeat.variable.span,
                                "array loops require a placement list",
                            ));
                        }
                        let mut remaining = repeat.range.clone();
                        if let Some(index) = remaining.next() {
                            self.ledger.charge_work(1)?;
                            push(
                                &mut self.scope,
                                (repeat.variable.text(self.source), index),
                                self.ledger,
                            )?;
                            let resume = std::mem::replace(&mut frame.items, repeat.body.iter());
                            push(
                                &mut frame.loops,
                                ArrayLoop {
                                    repeat,
                                    remaining,
                                    resume,
                                },
                                self.ledger,
                            )?;
                        }
                    }
                }
            } else if let Some(active) = frame.loops.last_mut() {
                if let Some(index) = active.remaining.next() {
                    self.ledger.charge_work(1)?;
                    self.scope.last_mut().expect("active array loop").1 = index;
                    frame.items = active.repeat.body.iter();
                } else {
                    frame.items = frame.loops.pop().expect("active array loop").resume;
                    self.scope.pop();
                }
            } else {
                return Ok(None);
            }
        }
    }
}
