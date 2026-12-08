use std::ops::Range;

use super::*;
use crate::recipe::text::lexer::plain_ident;
use crate::recipe::text::{
    ExpressionTokenSpan, MAX_LOOP_ITERATIONS, MAX_TOTAL_LOOP_ITERATIONS, units,
};

struct LoopRange {
    next: i128,
    end: i128,
    unsigned: bool,
}

impl Iterator for LoopRange {
    type Item = LoopIterValue;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next >= self.end {
            return None;
        }
        let value = self.next;
        self.next += 1;
        Some(if self.unsigned {
            LoopIterValue::Unsigned(value as u64)
        } else {
            LoopIterValue::Signed(value as i64)
        })
    }
}

pub(super) struct Iterations {
    range: LoopRange,
    items: Option<(Box<Ty>, std::vec::IntoIter<Val>)>,
}

pub(super) struct Iteration<'a> {
    index: Option<&'a str>,
    item_binding: Option<usize>,
    pub(super) label: &'a str,
    pub(super) value: LoopIterValue,
}

impl<'a> Lowerer<'a, '_> {
    pub(super) fn expand<'v, T>(
        &mut self,
        repeat: &'v Repeat<T>,
        mut expand: impl FnMut(&mut Self, &'v [Item<T>]) -> Result<(), TextError>,
    ) -> Result<(), TextError> {
        let mut iterations = self.iterations(repeat)?;
        let mark = self.bindings.len();
        while self.next_iteration(repeat, &mut iterations)? {
            let result = self
                .with_scope(|this| expand(this, &repeat.body))
                .map_err(|error| self.locate_loop(error));
            self.pop_iteration();
            self.bindings.truncate(mark);
            result?;
        }
        Ok(())
    }

    pub(super) fn loop_value(&self, name: &str) -> Option<LoopIterValue> {
        self.scope[self.loop_base..]
            .iter()
            .rev()
            .find_map(|frame| (frame.index == Some(name)).then_some(frame.value))
    }

    pub(super) fn is_collection_item(&self, name: &str) -> bool {
        let Some(index) = self.bindings[self.binding_base..]
            .iter()
            .rposition(|(key, _)| key == name)
        else {
            return false;
        };
        let binding = self.binding_base + index;
        self.scope[self.loop_base..]
            .iter()
            .any(|frame| frame.item_binding == Some(binding))
    }

    pub(super) fn iterations<T>(&mut self, repeat: &Repeat<T>) -> Result<Iterations, TextError> {
        self.check_loop_binding(repeat.variable)?;
        let span = repeat.variable.span;
        let (range, items) = match &repeat.input {
            RepeatInput::Range {
                start,
                end,
                inclusive,
            } => (self.loop_range(start, end, *inclusive, span)?, None),
            RepeatInput::Collection { index, values } => {
                if let Some(index) = index {
                    self.check_loop_binding(*index)?;
                }
                let input = self.eval(values)?;
                let (count, items) = match (input.ty, input.value) {
                    (Ty::Array(element, _), Val::Array(values)) => {
                        (values.len(), Some((element, values.into_iter())))
                    }
                    (Ty::EmptyArray, Val::Array(_)) => (0, None),
                    _ => {
                        return Err(TextError::coded(
                            "bzi.type_mismatch",
                            values.span,
                            "collection loop requires an array",
                        ));
                    }
                };
                (
                    LoopRange {
                        next: 0,
                        end: count as i128,
                        unsigned: true,
                    },
                    items,
                )
            }
        };
        self.charge_iterations((range.end - range.next).max(0), span)?;
        Ok(Iterations { range, items })
    }

    fn check_loop_binding(&self, token: Token) -> Result<(), TextError> {
        let name = token.text(self.source);
        if (self.modules.file_at(token.span) == 0 && self.parameters.contains_key(name))
            || self.loop_value(name).is_some()
        {
            return Err(TextError::invalid(
                token.span,
                format!("loop variable {name:?} shadows an existing name"),
            ));
        }
        Ok(())
    }

    fn loop_range(
        &mut self,
        start: &Value,
        end: &Value,
        inclusive: bool,
        span: TextSpan,
    ) -> Result<LoopRange, TextError> {
        let start = self.eval(start)?;
        let end = self.eval(end)?;
        let ty = start
            .ty
            .unify(&end.ty)
            .map_err(|_| {
                TextError::invalid(span, "loop bounds require integers of the same signedness")
            })?
            .collapse();
        let start = start
            .coerce(&ty)
            .map_err(|error| super::eval::typed_error(span, error))?;
        let end = end
            .coerce(&ty)
            .map_err(|error| super::eval::typed_error(span, error))?;
        let (first, last, unsigned) = match (start.value, end.value) {
            (Val::Int(first), Val::Int(last)) => (i128::from(first), i128::from(last), false),
            (Val::Uint(first), Val::Uint(last)) => (i128::from(first), i128::from(last), true),
            _ => {
                return Err(TextError::invalid(
                    span,
                    "loop bounds require integers of the same signedness",
                ));
            }
        };
        Ok(LoopRange {
            next: first,
            // i128 also represents the exclusive sentinel after i64::MAX or u64::MAX.
            end: last + i128::from(inclusive),
            unsigned,
        })
    }

    fn charge_iterations(&mut self, count: i128, span: TextSpan) -> Result<(), TextError> {
        let single = self.limits.max_loop_iterations.min(MAX_LOOP_ITERATIONS);
        let total = self
            .limits
            .max_total_loop_iterations
            .min(MAX_TOTAL_LOOP_ITERATIONS);
        let remaining = total.saturating_sub(self.stats.loop_iterations);
        if count > single as i128 || count > remaining as i128 {
            let resource = if count > single as i128 {
                "iterations in one loop"
            } else {
                "total loop iterations"
            };
            return Err(TextError::at(
                ModelError::new(
                    ModelErrorKind::BudgetExceeded,
                    format!(
                        "{resource}: {count} exceeds remaining limit {}",
                        single.min(remaining)
                    ),
                ),
                span,
            ));
        }
        let count = usize::try_from(count).map_err(|_| overflow())?;
        self.ledger.charge_work(count)?;
        self.stats.loop_iterations += count;
        Ok(())
    }

    pub(super) fn next_iteration<T>(
        &mut self,
        repeat: &Repeat<T>,
        iterations: &mut Iterations,
    ) -> Result<bool, TextError> {
        let Some(value) = iterations.range.next() else {
            return Ok(false);
        };
        self.control.check()?;
        let token = repeat.variable;
        let variable = token.text(self.source);
        let index = match &repeat.input {
            RepeatInput::Range { .. } => Some(variable),
            RepeatInput::Collection { index, .. } => index.map(|token| token.text(self.source)),
        };
        let item_binding = if let Some((ty, items)) = &mut iterations.items {
            let value = items.next().expect("one item per iteration");
            super::eval::charge_type(ty, self.ledger)?;
            let item = Typed {
                ty: (**ty).clone(),
                value,
            };
            let key = self.copy_string(variable)?;
            let binding = self.bindings.len();
            push(&mut self.bindings, (key, item), self.ledger)?;
            Some(binding)
        } else {
            None
        };
        let loop_site = self.site_ordinal(syntax::SiteKind::Loop, token.span)?;
        push(
            &mut self.scope,
            Iteration {
                index,
                item_binding,
                label: index.unwrap_or(variable),
                value,
            },
            self.ledger,
        )?;
        push(&mut self.loop_sites, loop_site, self.ledger)?;
        Ok(true)
    }

    pub(super) fn pop_iteration(&mut self) {
        self.scope.pop();
        self.loop_sites.pop();
    }

    pub(super) fn locate_loop(&self, mut error: TextError) -> TextError {
        if !self.scope.is_empty()
            && error
                .details
                .as_ref()
                .is_none_or(|details| details.iteration_context.is_empty())
        {
            error
                .details
                .get_or_insert_with(Default::default)
                .iteration_context = self
                .scope
                .iter()
                .map(|frame| (frame.label.to_owned(), frame.value))
                .collect();
            error.loop_iterations = self
                .scope
                .iter()
                .map(|frame| frame.value.legacy())
                .collect();
        }
        error
    }

    pub(super) fn name(&mut self, token: Token) -> Result<String, TextError> {
        let raw = token.text(self.source);
        let value = if token.kind == Kind::String {
            // String decoding cannot produce more bytes than the original token.
            self.ledger.charge_buffer(raw.len(), 2)?;
            serde_json::from_str::<String>(raw)
                .map_err(|error| TextError::invalid(token.span, error.to_string()))?
        } else {
            self.copy_string(raw)?
        };
        if value.contains(['{', '}']) {
            self.interpolate(&value, token.span)
        } else {
            Ok(value)
        }
    }

    fn interpolate(&mut self, mut rest: &str, span: TextSpan) -> Result<String, TextError> {
        let mut output = String::new();
        while let Some(index) = rest.find(['{', '}']) {
            self.append(&mut output, &rest[..index])?;
            rest = &rest[index..];
            if rest.starts_with("{{") || rest.starts_with("}}") {
                self.append(&mut output, &rest[..1])?;
                rest = &rest[2..];
            } else if let Some(stripped) = rest.strip_prefix('{') {
                let (name, tail) = stripped.split_once('}').ok_or_else(|| {
                    TextError::invalid(span, "unclosed interpolation; use `{{` for a literal brace")
                })?;
                if let Some(value) = self
                    .loop_value(name)
                    .or_else(|| super::super::parameters::interpolation_integer(name))
                {
                    reserve(&mut output, 20, self.ledger)?;
                    write!(output, "{value}").expect("writing to String");
                } else if let Some(value) = self.binding(name, span)? {
                    let Val::String(value) = value.value else {
                        return Err(TextError::invalid(
                            span,
                            format!("interpolation variable {name:?} must be a string"),
                        ));
                    };
                    self.append(&mut output, &value)?;
                } else {
                    return Err(TextError::invalid(
                        span,
                        format!("unknown loop variable {name:?} in interpolation"),
                    ));
                }
                rest = tail;
            } else {
                return Err(TextError::invalid(
                    span,
                    "unescaped `}`; use `}}` for a literal brace",
                ));
            }
        }
        self.append(&mut output, rest)?;
        Ok(output)
    }

    fn append(&mut self, output: &mut String, text: &str) -> Result<(), ModelError> {
        reserve(output, text.len(), self.ledger)?;
        output.push_str(text);
        Ok(())
    }

    pub(super) fn expression(
        &mut self,
        range: Range<usize>,
        dimension: Dimension,
        id: usize,
        span: TextSpan,
    ) -> Result<Json, TextError> {
        self.json_bytes.add(2)?;
        self.json_bytes.field("$expr", false)?;
        let mut expression = String::new();
        let mut map = Vec::new();
        let mut previous = None;
        let mut index = range.start;
        while index < range.end {
            self.control.check()?;
            let mut token = self.tokens[index];
            if token.kind == Kind::Newline {
                index += 1;
                continue;
            }
            let token_start = token.span.start;
            let explicit = token.kind == Kind::Mark;
            if explicit {
                index += 1;
                while self
                    .tokens
                    .get(index)
                    .is_some_and(|token| token.kind == Kind::Newline)
                {
                    index += 1;
                }
                token = *self
                    .tokens
                    .get(index)
                    .filter(|token| token.kind == Kind::Ident)
                    .ok_or_else(|| {
                        TextError::invalid(token.span, "expected a name after `$` in expression")
                    })?;
            }
            let source = TextSpan::new(token_start, token.span.end);
            if let Some((end, kind)) = previous {
                let gap = &self.source[end..token_start];
                if gap.is_empty()
                    && matches!(kind, Kind::Number | Kind::Ident)
                    && matches!(token.kind, Kind::Number | Kind::Ident)
                {
                    return Err(TextError::invalid(
                        source,
                        "adjacent operands in expression require an operator",
                    ));
                }
                if gap.bytes().all(|byte| byte.is_ascii_whitespace()) {
                    self.append(&mut expression, gap)?;
                } else {
                    self.append(&mut expression, " ")?;
                }
            }
            let start = expression.len();
            let raw = token.text(self.source);
            if token.kind == Kind::Ident {
                if !plain_ident(raw) {
                    return Err(TextError::invalid(
                        token.span,
                        "expected a plain identifier in expression",
                    ));
                }
                let next_is_call = self.tokens[index + 1..range.end]
                    .iter()
                    .find(|token| token.kind != Kind::Newline)
                    .is_some_and(|token| token.kind == Kind::OpenParen);
                if (explicit || !next_is_call)
                    && let Some(value) = self.loop_value(raw)
                {
                    reserve(&mut expression, 20, self.ledger)?;
                    write!(expression, "{value}").expect("writing to String");
                } else {
                    self.append(&mut expression, raw)?;
                }
            } else if token.kind == Kind::Number {
                self.check_unit(token, dimension)?;
                let (digits, unit) =
                    units::split(raw).map_err(|error| TextError::at(error, token.span))?;
                if unit.is_some() {
                    let value = units::decimal(digits, false, unit, self.ledger)
                        .map_err(|error| TextError::at(error, token.span))?;
                    reserve(&mut expression, 32, self.ledger)?;
                    write!(expression, "{value:?}").expect("writing to String");
                } else {
                    self.append(&mut expression, raw)?;
                }
            } else {
                self.append(&mut expression, raw)?;
            }
            check_limit(
                expression.len(),
                self.template_limits.max_expr_bytes,
                "expression bytes",
            )
            .map_err(|error| TextError::at(error, span))?;
            push(
                &mut map,
                ExpressionTokenSpan {
                    lowered: TextSpan::new(start, expression.len()),
                    source,
                },
                self.ledger,
            )?;
            previous = Some((source.end, token.kind));
            index += 1;
        }
        if expression.is_empty() {
            return Err(TextError::invalid(span, "empty numeric expression"));
        }
        self.json_bytes.value(&expression)?;
        self.map.set_expression_tokens(id, map);
        let mut object = Map::new();
        self.insert_fixed(&mut object, "$expr", Json::String(expression))?;
        Ok(Json::Object(object))
    }
}
