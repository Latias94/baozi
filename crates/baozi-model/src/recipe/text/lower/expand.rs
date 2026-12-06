use std::ops::Range;

use super::*;
use crate::recipe::text::lexer::plain_ident;
use crate::recipe::text::{
    ExpressionTokenSpan, MAX_LOOP_ITERATIONS, MAX_TOTAL_LOOP_ITERATIONS, units,
};

#[derive(Clone)]
pub(super) struct LoopRange {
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

impl<'a> Lowerer<'a, '_> {
    pub(super) fn expand<'v, T>(
        &mut self,
        repeat: &'v Repeat<T>,
        mut expand: impl FnMut(&mut Self, &'v [Item<T>]) -> Result<(), TextError>,
    ) -> Result<(), TextError> {
        for value in self.loop_range(repeat)? {
            self.push_iteration(repeat.variable, value)?;
            let result = self
                .with_scope(|this| expand(this, &repeat.body))
                .map_err(|error| self.locate_loop(error));
            self.pop_iteration();
            result?;
        }
        Ok(())
    }

    pub(super) fn loop_value(&self, name: &str) -> Option<LoopIterValue> {
        self.scope[self.loop_base..]
            .iter()
            .rev()
            .find_map(|(variable, value)| (*variable == name).then_some(*value))
    }

    pub(super) fn loop_range<T>(&mut self, repeat: &Repeat<T>) -> Result<LoopRange, TextError> {
        let name = repeat.variable.text(self.source);
        let span = repeat.variable.span;
        if self.parameters.contains_key(name) || self.loop_value(name).is_some() {
            return Err(TextError::invalid(
                span,
                format!("loop variable {name:?} shadows an existing name"),
            ));
        }
        let start = self.eval(&repeat.start)?;
        let end = self.eval(&repeat.end)?;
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
        let count = (last - first).max(0);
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
        Ok(LoopRange {
            next: first,
            end: last,
            unsigned,
        })
    }

    pub(super) fn push_iteration(
        &mut self,
        token: Token,
        value: LoopIterValue,
    ) -> Result<(), TextError> {
        self.control.check()?;
        push(
            &mut self.scope,
            (token.text(self.source), value),
            self.ledger,
        )?;
        let loop_site = self.site_ordinal(syntax::SiteKind::Loop, token.span);
        push(&mut self.loop_sites, loop_site, self.ledger)?;
        Ok(())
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
                .map(|&(name, value)| (name.to_owned(), value))
                .collect();
            error.loop_iterations = self
                .scope
                .iter()
                .map(|&(_, value)| value.legacy())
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
                if let Some(value) = self.loop_value(name) {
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
        let interior = range
            .start
            .checked_sub(1)
            .and_then(|open| self.tokens.get(open))
            .zip(self.tokens.get(range.end))
            .map_or(0, |(open, close)| {
                close.span.start.saturating_sub(open.span.end)
            });
        check_limit(
            interior,
            self.template_limits.max_expr_bytes,
            "expression bytes",
        )
        .map_err(|error| TextError::at(error, span))?;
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
            let next_is_call =
                index + 1 < range.end && self.tokens[index + 1].kind == Kind::OpenParen;
            if token.kind == Kind::Ident {
                if !plain_ident(raw) {
                    return Err(TextError::invalid(
                        token.span,
                        "expected a plain identifier in expression",
                    ));
                }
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
