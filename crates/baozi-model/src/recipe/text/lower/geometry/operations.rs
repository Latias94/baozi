use super::*;
use sugar::{BooleanOperand, BooleanShortcut, TransformForm, TransformShortcut};

impl Lowerer<'_, '_> {
    pub(super) fn boolean_node(
        &mut self,
        op: BooleanShortcut,
        args: &[Value],
        upstream: Option<&str>,
        destination: Option<Destination>,
        span: TextSpan,
    ) -> Result<String, TextError> {
        let mut operands = Vec::new();
        let mut engine = None;
        if let Some(source) = upstream {
            let name = self.copy_string(source)?;
            push(&mut operands, name, self.ledger)?;
        }
        for (index, arg) in args.iter().enumerate() {
            if let Form::NamedArg(key, value) = &arg.kind {
                if key.text(self.source) != "engine" || engine.is_some() {
                    return Err(TextError::invalid(
                        key.span,
                        "Boolean accepts at most one `engine:` argument",
                    ));
                }
                engine = Some(value.as_ref());
            } else if op.operand(index, upstream.is_some()) == BooleanOperand::SingleShape {
                if matches!(arg.kind, Form::Array(_)) {
                    return Err(TextError::coded(
                        "bzi.difference_base",
                        arg.span,
                        "difference base must be a single shape, not an array or splice",
                    ));
                }
                let value = self.eval(arg)?;
                let base = shape_name(value, arg.span)?;
                push(&mut operands, base, self.ledger)?;
            } else {
                if op.operand(0, upstream.is_some()) == BooleanOperand::SingleShape
                    && operands.is_empty()
                {
                    return Err(TextError::coded(
                        "bzi.difference_base",
                        arg.span,
                        "difference needs a single shape base as argument 0",
                    ));
                }
                self.boolean_operands(arg, &mut operands)?;
            }
        }
        let count = operands.len();
        let mut operands = operands.into_iter();
        let mut left = operands.next().ok_or_else(|| {
            TextError::invalid(span, "Boolean requires at least one shape operand")
        })?;
        if count == 1 {
            return self.alias(left, destination, span);
        }
        let mut destination = destination;
        for (step, right) in operands.enumerate() {
            self.step(span)?;
            let to = if step + 2 == count {
                destination.take()
            } else {
                None
            };
            let to = if let Some(to) = to {
                to
            } else {
                let tag = self.counted_name(format_args!("bool_{step}"), span)?;
                self.destination(None, span, &tag)?
            };
            let id = self.begin_definition(&to, span)?;
            let mut map = self.node_head("boolean", id, span)?;
            self.generated_field(&mut map, id, "operation", op.operation, span)?;
            self.generated_field(&mut map, id, "left", &left, span)?;
            self.generated_field(&mut map, id, "right", &right, span)?;
            if let Some(engine) = engine {
                self.argument(&mut map, id, "engine", engine, op.engine_rule())?;
            }
            left = self.store_node(to, Json::Object(map))?;
        }
        Ok(left)
    }

    fn boolean_operands(
        &mut self,
        arg: &Value,
        operands: &mut Vec<String>,
    ) -> Result<(), TextError> {
        if let Form::Array(items) = &arg.kind {
            return self.with_scope(|this| {
                this.splice(items, &mut |this, item| {
                    let value = this.eval(item)?;
                    let name = shape_name(value, item.span)?;
                    push(operands, name, this.ledger)?;
                    Ok(())
                })
            });
        }
        let evaluated = self.eval(arg)?;
        match evaluated.value {
            Val::Shape(name) => push(operands, name, self.ledger)?,
            Val::Array(shapes) => {
                for shape in shapes {
                    let Val::Shape(name) = shape else {
                        return Err(TextError::invalid(
                            arg.span,
                            "Boolean flattens only one level of [shape]",
                        ));
                    };
                    push(operands, name, self.ledger)?;
                }
            }
            _ => {
                return Err(TextError::invalid(
                    arg.span,
                    "Boolean operand must be shape or [shape]",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn transform_node(
        &mut self,
        shortcut: TransformShortcut,
        args: &[Value],
        upstream: Option<&str>,
        destination: Option<Destination>,
        span: TextSpan,
    ) -> Result<String, TextError> {
        let (source, args) = match upstream {
            Some(source) => (self.copy_string(source)?, args),
            None => {
                let (source, args) = args.split_first().ok_or_else(|| {
                    TextError::invalid(
                        span,
                        "transform shortcut needs a pipe input or an explicit source",
                    )
                })?;
                let source = if let Form::NamedArg(key, value) = &source.kind {
                    if key.text(self.source) != "source" {
                        return Err(TextError::invalid(
                            key.span,
                            "first argument must be `source:`",
                        ));
                    }
                    value
                } else {
                    source
                };
                let value = self.eval(source)?;
                (shape_name(value, source.span)?, args)
            }
        };
        let form = shortcut
            .form(args.len())
            .ok_or_else(|| TextError::invalid(span, "invalid transform shortcut arity"))?;
        let to = self.destination(destination, span, shortcut.field.name)?;
        let id = self.begin_definition(&to, span)?;
        let mut map = self.node_head("transform", id, span)?;
        self.generated_field(&mut map, id, "source", &source, span)?;
        self.json_bytes.field("transform", true)?;
        self.json_bytes.add(2)?;
        let mut transform = Map::new();
        let nested_id = self.map.key(id, "transform", self.ledger)?;
        self.origin(nested_id, span, None)?;
        let field = shortcut.field.name;
        match form {
            TransformForm::Vector => self.argument(
                &mut transform,
                nested_id,
                field,
                &args[0],
                shortcut.vector_rule(),
            )?,
            TransformForm::VectorOrUniform => {
                self.json_bytes.field(field, false)?;
                let id = self.map.key(nested_id, field, self.ledger)?;
                let value = self.eval(&args[0])?;
                let values = if matches!(value.value, Val::Array(_)) {
                    self.typed_json(value, shortcut.vector_rule(), args[0].span)?
                } else {
                    let item = self.typed_json(value, shortcut.component_rule(), args[0].span)?;
                    self.ledger.charge_buffer(3, size_of::<Json>())?;
                    Json::Array(vec![item.clone(), item.clone(), item])
                };
                self.json_bytes.value(&values)?;
                self.origin(id, args[0].span, None)?;
                self.insert_fixed(&mut transform, field, values)?;
            }
            TransformForm::Components | TransformForm::Axis(_) => {
                self.json_bytes.field(field, false)?;
                self.json_bytes.add(2)?;
                let id = self.map.key(nested_id, field, self.ledger)?;
                let mut vector = Vec::new();
                for index in 0..3 {
                    self.json_bytes.add(usize::from(index != 0))?;
                    let item_id = self.map.index(id, index, self.ledger)?;
                    let arg = match form {
                        TransformForm::Components => args.get(index),
                        TransformForm::Axis(axis) if index == axis => args.first(),
                        _ => None,
                    };
                    let value = if let Some(arg) = arg {
                        self.value(arg, shortcut.component_rule(), item_id, None)?
                    } else {
                        self.json_bytes.add(1)?;
                        Json::from(0)
                    };
                    push(&mut vector, value, self.ledger)?;
                }
                self.insert_fixed(&mut transform, field, Json::Array(vector))?;
            }
        }
        self.insert_fixed(&mut map, "transform", Json::Object(transform))?;
        self.store_node(to, Json::Object(map))
    }
}
