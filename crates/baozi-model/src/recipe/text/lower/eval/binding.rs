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
        let result = callable.result.as_ref().ok_or_else(|| {
            TextError::coded(
                "bzi.assembly_placement",
                span,
                "an assembly call belongs in a placement's `assembly` field",
            )
        })?;
        self.with_call(callable, head, args, span, |this| {
            let value = this.body(&callable.body, None)?.ok_or_else(|| {
                TextError::invalid(
                    callable.name.span,
                    format!("callable {name:?} has no result expression"),
                )
            })?;
            let expected = boundary_type(this.source, result)?;
            charge_type(&expected, this.ledger)?;
            value
                .coerce(&expected)
                .map_err(|error| typed_error(span, error))
        })
    }

    pub(in crate::recipe::text::lower) fn call_assembly(
        &mut self,
        head: Token,
        args: &[Value],
        span: TextSpan,
        parent: usize,
    ) -> Result<Vec<Json>, TextError> {
        self.step(span)?;
        let callable = self
            .callable(head)
            .filter(|callable| callable.kind == CallableKind::Assembly)
            .ok_or_else(|| {
                TextError::coded("bzi.unknown_assembly", head.span, "unknown assembly")
            })?;
        let mut roots = AssemblyRoots {
            parent,
            nodes: Vec::new(),
        };
        self.with_call(callable, head, args, span, |this| {
            this.body(&callable.body, Some(&mut roots))?;
            Ok(())
        })?;
        Ok(roots.nodes)
    }

    fn with_call<T>(
        &mut self,
        callable: &Callable,
        head: Token,
        args: &[Value],
        span: TextSpan,
        evaluate_body: impl FnOnce(&mut Self) -> Result<T, TextError>,
    ) -> Result<T, TextError> {
        let name = head.text(self.source);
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
        if callable.kind != CallableKind::Function && self.in_fn() {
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
        let (count, limit, resource) = if callable.kind != CallableKind::Function {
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
        let arguments = callable.arguments(self.source, args, head.span, self.ledger)?;
        let mut bound = Vec::new();
        for (arg, param) in arguments.iter().zip(&callable.parameters) {
            let value = arg
                .map(|arg| self.call_argument(arg, &param.ty))
                .transpose()?;
            push(&mut bound, value, self.ledger)?;
        }
        self.ledger
            .release_memory(product(arguments.capacity(), size_of::<Option<&Value>>())?);
        drop(arguments);
        let bound_bytes = product(bound.capacity(), size_of::<Option<Typed>>())?;
        let frame = CallFrame {
            name: local_name,
            file,
            site: self.site_ordinal(syntax::SiteKind::Call, span)?,
            span,
            kind: callable.kind,
            loop_depth: self.scope.len(),
        };
        push(&mut self.calls, frame, self.ledger)?;
        let previous_base = self.binding_base;
        let previous_loop_base = self.loop_base;
        self.binding_base = self.bindings.len();
        self.loop_base = self.scope.len();
        let result = (|| {
            for (value, param) in bound.into_iter().zip(&callable.parameters) {
                let value = match value {
                    Some(value) => value,
                    None => self.call_argument(
                        param.default.as_ref().expect("validated default"),
                        &param.ty,
                    )?,
                };
                let name = self.copy_string(param.name.text(self.source))?;
                push(&mut self.bindings, (name, value), self.ledger)?;
            }
            evaluate_body(self)
        })()
        .map_err(|error| self.locate_loop(error));
        self.bindings.truncate(self.binding_base);
        self.binding_base = previous_base;
        self.loop_base = previous_loop_base;
        self.calls.pop();
        self.ledger.release_memory(bound_bytes);
        result
    }

    fn call_argument(&mut self, arg: &Value, ty: &TypeExpr) -> Result<Typed, TextError> {
        let expected = boundary_type(self.source, ty)?;
        let value = self.eval(arg)?;
        charge_type(&expected, self.ledger)?;
        value
            .coerce(&expected)
            .map_err(|error| typed_error(arg.span, error))
    }

    fn body(
        &mut self,
        body: &[Item<Statement>],
        mut roots: Option<&mut AssemblyRoots>,
    ) -> Result<Option<Typed>, TextError> {
        let mut result = None;
        for item in body {
            self.control.check()?;
            result = match item {
                Item::Entry(Statement::Expression(value)) if roots.is_none() => {
                    Some(self.eval(value)?)
                }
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
                Item::Entry(Statement::Named {
                    collection: "textures",
                    name,
                    value,
                }) if self.in_part() => {
                    self.private_texture(*name, value)?;
                    None
                }
                Item::Entry(Statement::Append {
                    collection: "roots",
                    value,
                }) if roots.is_some() => {
                    let roots = roots.as_deref_mut().expect("assembly roots");
                    self.append_value(value, "roots", roots.parent, &mut roots.nodes)?;
                    None
                }
                Item::Entry(Statement::Roots(value)) if roots.is_some() => {
                    let roots = roots.as_deref_mut().expect("assembly roots");
                    self.append_roots(value, roots.parent, &mut roots.nodes)?;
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
                    self.expand(repeat, |this, body| {
                        this.body(body, roots.as_deref_mut()).map(|_| ())
                    })?;
                    None
                }
                Item::If(branch) => {
                    let selected = self.active_branch(branch)?;
                    self.with_scope(|this| this.body(selected, roots.as_deref_mut()))?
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
        self.calls
            .last()
            .is_some_and(|frame| frame.kind != CallableKind::Function)
    }

    pub(super) fn in_fn(&self) -> bool {
        self.calls
            .last()
            .is_some_and(|frame| frame.kind == CallableKind::Function)
    }
}

struct AssemblyRoots {
    parent: usize,
    nodes: Vec<Json>,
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
