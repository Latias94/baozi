use std::ops::Range;

use super::*;
use crate::recipe::text::{ExpressionTokenSpan, MAX_TOTAL_LOOP_ITERATIONS, units};

impl<'a> Lowerer<'a, '_> {
    pub(super) fn expand<T>(
        &mut self,
        repeat: &Repeat<T>,
        mut expand: impl FnMut(&mut Self, &[Item<T>]) -> Result<(), TextError>,
    ) -> Result<(), TextError> {
        let name = repeat.variable.text(self.source);
        for value in repeat.range.clone() {
            self.ledger.charge_work(1)?;
            push(&mut self.scope, (name, value), self.ledger)?;
            expand(self, &repeat.body)?;
            self.scope.pop();
        }
        Ok(())
    }

    pub(super) fn loop_value(&self, name: &str) -> Option<u64> {
        self.scope
            .iter()
            .rev()
            .find_map(|(variable, value)| (*variable == name).then_some(*value))
    }

    pub(super) fn preflight(&mut self, statements: &[Item<Statement>]) -> Result<(), TextError> {
        let mut counter = LoopCounter {
            source: self.source,
            params: &self.parameters,
            active: Vec::new(),
            ledger: self.ledger,
            used: 0,
            limit: self
                .limits
                .max_total_loop_iterations
                .min(MAX_TOTAL_LOOP_ITERATIONS),
        };
        counter.items(statements, 1, LoopCounter::statement)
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
                let value = self.loop_value(name).ok_or_else(|| {
                    TextError::invalid(
                        span,
                        format!("unknown loop variable {name:?} in interpolation"),
                    )
                })?;
                reserve(&mut output, 20, self.ledger)?;
                write!(output, "{value}").expect("writing to String");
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
            let mut token = self.tokens[index];
            let token_start = token.span.start;
            let explicit = token.kind == Kind::Mark;
            if explicit {
                index += 1;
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

struct LoopCounter<'a> {
    source: &'a str,
    params: &'a BTreeMap<String, Dimension>,
    active: Vec<&'a str>,
    ledger: &'a mut ModelLedger,
    used: usize,
    limit: usize,
}

impl LoopCounter<'_> {
    fn items<T>(
        &mut self,
        items: &[Item<T>],
        multiplicity: usize,
        entry: fn(&mut Self, &T, usize) -> Result<(), TextError>,
    ) -> Result<(), TextError> {
        for item in items {
            match item {
                Item::Entry(value) => entry(self, value, multiplicity)?,
                Item::For(repeat) => {
                    let name = repeat.variable.text(self.source);
                    if self.params.contains_key(name) || self.active.contains(&name) {
                        return Err(TextError::invalid(
                            repeat.variable.span,
                            format!("loop variable {name:?} shadows an existing name"),
                        ));
                    }
                    let count =
                        usize::try_from(repeat.range.end.saturating_sub(repeat.range.start))
                            .map_err(|_| overflow())?;
                    let expanded = product(multiplicity, count)?;
                    self.used = self.used.checked_add(expanded).ok_or_else(overflow)?;
                    check_limit(self.used, self.limit, "total loop iterations")
                        .map_err(|error| TextError::at(error, repeat.variable.span))?;
                    push(&mut self.active, name, self.ledger)?;
                    self.items(&repeat.body, expanded, entry)?;
                    self.active.pop();
                }
            }
        }
        Ok(())
    }

    fn statement(&mut self, statement: &Statement, multiplicity: usize) -> Result<(), TextError> {
        match statement {
            Statement::Name(value)
            | Statement::Named { value, .. }
            | Statement::Append { value, .. }
            | Statement::Roots(value)
            | Statement::Params(value)
            | Statement::Override { value, .. } => self.value(value, multiplicity),
            Statement::Define { stages, .. } => {
                for stage in stages {
                    self.value(stage, multiplicity)?;
                }
                Ok(())
            }
        }
    }

    fn value(&mut self, value: &Value, multiplicity: usize) -> Result<(), TextError> {
        match &value.kind {
            Form::Array(values) => self.items(values, multiplicity, Self::value)?,
            Form::Record(fields) | Form::Tagged(_, fields) => {
                for field in fields {
                    self.value(&field.value, multiplicity)?;
                }
            }
            Form::Call(_, args) => {
                for arg in args {
                    self.value(arg, multiplicity)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
