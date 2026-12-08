use super::*;

impl<'a> Lowerer<'a, '_> {
    pub(in crate::recipe::text::lower) fn binding(
        &mut self,
        name: &str,
        span: TextSpan,
    ) -> Result<Option<Typed>, TextError> {
        if let Some(index) = self.loop_value(name) {
            return Ok(Some(match index {
                LoopIterValue::Signed(index) => Typed {
                    ty: Ty::Int,
                    value: Val::Int(index),
                },
                LoopIterValue::Unsigned(index) => Typed {
                    ty: Ty::Uint,
                    value: Val::Uint(index),
                },
            }));
        }
        let file = self.modules.file_at(span);
        if let Some(value) = scope_binding(
            &self.bindings[self.binding_base..],
            self.globals.get(&file),
            name,
        ) {
            charge_type(&value.ty, self.ledger)?;
            charge_value(&value.value, self.ledger)?;
            return Ok(Some(value.clone()));
        }
        if file != 0 {
            return Ok(None);
        }
        let Some(param) = self.selected.get(name) else {
            return Ok(None);
        };
        let ty = self.param_types[name].clone();
        let value = match param {
            ParamValue::Int(value) => Val::Int(*value),
            ParamValue::Uint(value) => Val::Uint(*value),
            ParamValue::Float(value) => Val::Number(*value),
            ParamValue::Bool(value) => Val::Bool(*value),
            ParamValue::String(value) => {
                self.ledger
                    .charge_memory(value.len())
                    .map_err(|error| TextError::at(error, span))?;
                Val::String(value.clone())
            }
        };
        Ok(Some(Typed { ty, value }))
    }

    pub(in crate::recipe::text::lower) fn has_string_binding(
        &self,
        name: &str,
        span: TextSpan,
    ) -> bool {
        let file = self.modules.file_at(span);
        self.loop_value(name).is_none()
            && scope_binding(
                &self.bindings[self.binding_base..],
                self.globals.get(&file),
                name,
            )
            .map_or_else(
                || file == 0 && self.param_types.get(name) == Some(&Ty::String),
                |value| value.ty == Ty::String,
            )
    }

    pub(in crate::recipe::text::lower) fn is_value_path(&self, name: &str, span: TextSpan) -> bool {
        self.modules.qualified(span, name).is_some()
            || name.split_once('.').is_some_and(|(base, _)| {
                let file = self.modules.file_at(span);
                scope_binding(
                    &self.bindings[self.binding_base..],
                    self.globals.get(&file),
                    base,
                )
                .is_some_and(|value| matches!(value.ty, Ty::Record(_)))
            })
    }

    pub(in crate::recipe::text::lower) fn selector_shape_name(
        &mut self,
        name: String,
        span: TextSpan,
    ) -> Result<String, TextError> {
        if self.in_part()
            && self.loop_value(&name).is_none()
            && let Some(Val::Shape(definition)) =
                local_binding(&self.bindings[self.binding_base..], &name)
                    .map(|binding| &binding.value)
        {
            self.ledger
                .charge_memory(definition.len())
                .map_err(|error| TextError::at(error, span))?;
            Ok(definition.clone())
        } else {
            Ok(name)
        }
    }

    pub(in crate::recipe::text::lower) fn call(
        &mut self,
        head: Token,
        args: &[Value],
        span: TextSpan,
    ) -> Result<Typed, TextError> {
        let name = head.text(self.source);
        let callable = self.callable(head).ok_or_else(|| {
            TextError::coded(
                "bzi.unknown_callable",
                head.span,
                format!("unknown callable {name:?}"),
            )
        })?;
        let file = self.modules.file_at(callable.name.span);
        let local_name = callable.name.text(self.source);
        if self
            .calls
            .iter()
            .any(|frame| frame.file == file && frame.name == local_name)
        {
            return Err(TextError::coded(
                "bzi.recursive_call",
                head.span,
                format!("recursive call to {name:?}"),
            ));
        }
        if callable.is_part && self.calls.last().is_some_and(|frame| !frame.is_part) {
            return Err(TextError::invalid(
                head.span,
                "pure functions cannot call parts",
            ));
        }
        check_limit(
            self.calls.len() + 1,
            self.limits.max_call_depth.min(256),
            "BZI call depth",
        )
        .map_err(|error| TextError::at(error, span))?;
        let (count, limit, resource) = if callable.is_part {
            (
                &mut self.stats.part_instantiations,
                self.limits.max_part_instantiations,
                "BZI part instantiations",
            )
        } else {
            (
                &mut self.stats.fn_calls,
                self.limits.max_fn_calls,
                "BZI function calls",
            )
        };
        check_limit(count.checked_add(1).ok_or_else(overflow)?, limit, resource)
            .map_err(|error| TextError::at(error, span))?;
        *count += 1;
        if args.len() != callable.parameters.len() {
            return Err(TextError::invalid(
                span,
                format!(
                    "call to {name:?} expects {} arguments",
                    callable.parameters.len()
                ),
            ));
        }
        let mut bound = Vec::new();
        for (arg, (param, ty)) in args.iter().zip(&callable.parameters) {
            let expected = boundary_type(self.source, ty)?;
            let value = self.eval(arg)?;
            charge_type(&expected, self.ledger)?;
            let value = value
                .coerce(&expected)
                .map_err(|error| typed_error(arg.span, error))?;
            let key = self.copy_string(param.text(self.source))?;
            push(&mut bound, (key, value), self.ledger)?;
        }
        let frame = CallFrame {
            name: local_name,
            file,
            site: self.site_ordinal(syntax::SiteKind::Call, span)?,
            span,
            is_part: callable.is_part,
            loop_depth: self.scope.len(),
        };
        push(&mut self.calls, frame, self.ledger)?;
        let previous_base = self.binding_base;
        let previous_loop_base = self.loop_base;
        self.binding_base = self.bindings.len();
        self.loop_base = self.scope.len();
        let result = (|| {
            for (name, value) in bound {
                push(&mut self.bindings, (name, value), self.ledger)?;
            }
            let value = self.body(&callable.body)?.ok_or_else(|| {
                TextError::invalid(
                    callable.name.span,
                    format!("callable {name:?} has no result expression"),
                )
            })?;
            let expected = boundary_type(self.source, &callable.result)?;
            charge_type(&expected, self.ledger)?;
            value
                .coerce(&expected)
                .map_err(|error| typed_error(span, error))
        })()
        .map_err(|error| self.locate_loop(error));
        self.bindings.truncate(self.binding_base);
        self.binding_base = previous_base;
        self.loop_base = previous_loop_base;
        self.calls.pop();
        result
    }

    fn body(&mut self, body: &[Item<Statement>]) -> Result<Option<Typed>, TextError> {
        let mut result = None;
        for item in body {
            self.control.check()?;
            result = match item {
                Item::Entry(Statement::Expression(value)) => Some(self.eval(value)?),
                Item::Entry(Statement::Define { name, stages }) if self.in_part() => {
                    self.definition(*name, stages)?;
                    None
                }
                Item::Entry(Statement::Named {
                    collection: "materials",
                    name,
                    value,
                }) if self.in_part() => {
                    self.private_material(*name, value)?;
                    None
                }
                Item::Entry(Statement::Let { name, ty, value }) | Item::Let { name, ty, value } => {
                    self.let_binding(*name, ty.as_ref(), value)?;
                    None
                }
                Item::Entry(Statement::Assert { condition, message })
                | Item::Assert { condition, message } => {
                    self.assertion(condition, message.as_ref())?;
                    None
                }
                Item::For(repeat) => {
                    self.expand(repeat, |this, body| this.body(body).map(|_| ()))?;
                    None
                }
                Item::If(branch) => {
                    let selected = self.active_branch(branch)?;
                    self.with_scope(|this| this.body(selected))?
                }
                Item::Entry(_) => {
                    return Err(TextError::invalid(
                        self.calls
                            .last()
                            .map_or(TextSpan::new(0, 0), |frame| frame.span),
                        "document declaration is not allowed in a callable",
                    ));
                }
            };
        }
        Ok(result)
    }

    pub(in crate::recipe::text::lower) fn in_part(&self) -> bool {
        self.calls.last().is_some_and(|frame| frame.is_part)
    }
}

fn local_binding<'a>(bindings: &'a [(String, Typed)], name: &str) -> Option<&'a Typed> {
    bindings
        .iter()
        .rev()
        .find_map(|(key, value)| (key == name).then_some(value))
}

fn scope_binding<'a>(
    bindings: &'a [(String, Typed)],
    globals: Option<&'a BTreeMap<String, Typed>>,
    name: &str,
) -> Option<&'a Typed> {
    local_binding(bindings, name).or_else(|| globals?.get(name))
}
