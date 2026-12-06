use crate::recipe::text::lexer::{ident_continue, ident_start};
use crate::recipe::text::types::{Typed, eval_binary, eval_builtin, eval_unary};

use super::constants::integer_type;
use super::*;

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn expression(&mut self, value: &'ast Value) -> Result<Fact, TextError> {
        self.nested(value.span, |analysis| analysis.expression_inner(value))
    }

    fn expression_inner(&mut self, value: &'ast Value) -> Result<Fact, TextError> {
        let fact = match &value.kind {
            Form::Number { token, negative } => self.number(*token, *negative)?,
            Form::Scalar(token) => self.scalar(*token)?,
            Form::Unary(kind, inner) => {
                self.natural(|analysis| analysis.unary(*kind, inner, value.span))?
            }
            Form::Binary(kind, left, right) => {
                self.natural(|analysis| analysis.binary(*kind, left, right, value.span))?
            }
            Form::Index(array, index) => self.natural(|analysis| analysis.index(array, index))?,
            Form::Array(items) => self.natural(|analysis| analysis.array(items))?,
            Form::If(branch) => {
                let constant = self.condition(&branch.condition)?;
                let yes = self.branch_value(&branch.yes, branch.condition.span)?;
                let no = self.branch_value(&branch.no, branch.condition.span)?;
                let fact = self.merge_branches(yes, no, constant, value.span)?;
                if let Some(ref symbol) = fact {
                    self.out
                        .remember_conditional_type(value.span, &symbol.ty, self.ledger)?;
                }
                fact
            }
            Form::Call(name, args) => self.call(*name, args, false)?,
            Form::Tagged(tag, fields) => self.tagged(*tag, fields, false, value.span)?,
            Form::Pipe(stages) => self.pipeline(stages, value.span)?,
            Form::Param(_) | Form::Expr(_) => {
                self.marker_error(value.span)?;
                None
            }
            Form::Record(_) | Form::NamedArg(_, _) => {
                self.error(
                    "bzi.type_mismatch",
                    value.span,
                    "value requires a typed record constructor or callable argument",
                )?;
                None
            }
        };
        if self.in_fn()
            && fact
                .as_ref()
                .is_some_and(|symbol| symbol.ty.contains_shape())
        {
            self.error(
                "bzi.impure_fn",
                value.span,
                "pure functions cannot use shape values",
            )?;
        }
        Ok(fact)
    }

    fn scalar(&mut self, token: Token) -> Result<Fact, TextError> {
        if token.kind == Kind::String {
            self.interpolation(token)?;
            return Ok(Symbol::of(Ty::String));
        }
        if token.kind == Kind::Number {
            return self.number(token, false);
        }
        let name = self.text(token);
        self.legacy_name(token)?;
        match name {
            "true" | "false" => Ok(Symbol::constant(
                Ty::Bool,
                Some(Constant::Bool(name == "true")),
            )),
            name => {
                if let Some((_, fact)) = self.lookup(name)? {
                    return Ok(fact);
                }
                if name == "pi" {
                    return Ok(Symbol::constant(
                        Ty::Number(Dim::FLOAT),
                        Some(Constant::Number(crate::recipe::text::math::PI)),
                    ));
                }
                self.error("bzi.unknown_binding", token.span, "unknown value binding")?;
                Ok(None)
            }
        }
    }

    pub(super) fn interpolation(&mut self, token: Token) -> Result<(), TextError> {
        let mut tail = self.name(token);
        while let Some((_, suffix)) = tail.split_once('{') {
            if let Some(escaped) = suffix.strip_prefix('{') {
                tail = escaped;
                continue;
            }
            let Some((name, rest)) = suffix.split_once('}') else {
                break;
            };
            self.tick(token.span)?;
            self.lookup(name)?;
            tail = rest;
        }
        Ok(())
    }

    pub(super) fn legacy_expression_references(&mut self, span: TextSpan) -> Result<(), TextError> {
        let raw = &self.source[span.start..span.end];
        let bytes = raw.as_bytes();
        let mut cursor = 0;
        while cursor < bytes.len() {
            let next = skip_legacy_trivia(bytes, cursor);
            if next != cursor {
                cursor = next;
                continue;
            }
            let Some(&first) = bytes.get(cursor) else {
                break;
            };
            if first == b'"' {
                cursor += 1;
                while let Some(&byte) = bytes.get(cursor) {
                    cursor += if byte == b'\\' { 2 } else { 1 };
                    if byte == b'"' {
                        break;
                    }
                }
            } else if first.is_ascii_digit() || first == b'.' {
                cursor = skip_legacy_number(bytes, cursor);
            } else if ident_start(first) {
                let start = cursor;
                cursor += 1;
                while bytes.get(cursor).is_some_and(|&byte| ident_continue(byte)) {
                    cursor += 1;
                }
                let name = &raw[start..cursor];
                self.tick(TextSpan::new(span.start + start, span.start + cursor))?;
                if bytes.get(skip_legacy_trivia(bytes, cursor)) != Some(&b'(') {
                    if self.lexical_role(name) == Some(Role::Loop) {
                        self.lookup(name)?;
                    } else if let Some(binding) = self.declared_parameters.get_mut(name) {
                        binding.mark_used();
                    }
                }
            } else {
                cursor += 1;
            }
        }
        Ok(())
    }

    fn branch_value(
        &mut self,
        items: &'ast [Item<Value>],
        span: TextSpan,
    ) -> Result<Fact, TextError> {
        self.with_scope(|analysis| {
            if let [Item::If(branch)] = items {
                let constant = analysis.condition(&branch.condition)?;
                let yes = analysis.branch_value(&branch.yes, branch.condition.span)?;
                let no = analysis.branch_value(&branch.no, branch.condition.span)?;
                return analysis.merge_branches(yes, no, constant, branch.condition.span);
            }
            let mut fact = None;
            let mut count = 0;
            let dynamic = analysis.visit_items(items, &mut |analysis, value| {
                count += 1;
                fact = analysis.expression(value)?;
                Ok(())
            })?;
            if count != 1 || dynamic {
                analysis.error(
                    "bzi.if_value",
                    span,
                    "an if expression needs one value in each branch",
                )?;
                return Ok(None);
            }
            Ok(fact)
        })
    }

    pub(super) fn visit_items(
        &mut self,
        items: &'ast [Item<Value>],
        visit: &mut impl FnMut(&mut Self, &'ast Value) -> Result<(), TextError>,
    ) -> Result<bool, TextError> {
        let mut dynamic = false;
        for item in items {
            match item {
                Item::Entry(value) => {
                    self.tick(value.span)?;
                    visit(self, value)?;
                }
                Item::Let { name, ty, value } => {
                    self.tick(name.span)?;
                    self.let_binding(*name, ty.as_ref(), value)?;
                }
                Item::Assert { condition, message } => {
                    self.tick(condition.span)?;
                    self.assertion(condition, message.as_ref())?;
                }
                Item::If(branch) => {
                    dynamic = true;
                    self.condition(&branch.condition)?;
                    self.with_scope(|analysis| analysis.visit_items(&branch.yes, visit))?;
                    self.with_scope(|analysis| analysis.visit_items(&branch.no, visit))?;
                }
                Item::For(repeat) => {
                    dynamic = true;
                    self.loop_body(repeat, |analysis| analysis.visit_items(&repeat.body, visit))?;
                }
            }
        }
        Ok(dynamic)
    }

    fn array(&mut self, items: &'ast [Item<Value>]) -> Result<Fact, TextError> {
        let mut element: Fact = None;
        let mut total = 0;
        let mut invalid = false;
        let dynamic = self.visit_items(items, &mut |analysis, value| {
            total += 1;
            if let Some(item) = analysis.expression(value)? {
                element = if let Some(previous) = element.take() {
                    analysis.charge_ty(&previous.ty)?;
                    analysis.charge_ty(&item.ty)?;
                    let ty = previous.ty.unify(&item.ty);
                    let mut fact = analysis.type_result(ty, value.span)?;
                    if let Some(symbol) = &mut fact {
                        symbol.inexact_integer = previous.inexact_integer || item.inexact_integer;
                        analysis.require(&symbol.ty, &Some(previous), value.span)?;
                        analysis.require(&symbol.ty, &Some(item), value.span)?;
                    } else {
                        invalid = true;
                    }
                    fact
                } else {
                    Some(item)
                };
            } else {
                invalid = true;
            }
            Ok(())
        })?;
        if invalid {
            return Ok(None);
        }
        if let Some(element) = element {
            self.ledger.charge_memory(size_of::<Ty>())?;
            return Ok(Some(Symbol {
                ty: Ty::Array(Box::new(element.ty), (!dynamic).then_some(total)),
                constant: None,
                inexact_integer: element.inexact_integer,
            }));
        }
        Ok(Symbol::of(Ty::EmptyArray))
    }

    fn index(&mut self, array: &'ast Value, index: &'ast Value) -> Result<Fact, TextError> {
        let array_fact = self.expression(array)?;
        let index_fact = self.expression(index)?;
        let length = match &array_fact {
            Some(Symbol {
                ty: Ty::Array(_, length),
                ..
            }) => *length,
            Some(Symbol {
                ty: Ty::EmptyArray, ..
            }) => Some(0),
            Some(_) => {
                self.error(
                    "bzi.type_mismatch",
                    array.span,
                    "only an array can be indexed",
                )?;
                None
            }
            None => None,
        };
        if let Some(index_fact) = index_fact {
            if !integer_type(&index_fact.ty) {
                self.error(
                    "bzi.type_mismatch",
                    index.span,
                    "array index must be an integer",
                )?;
            } else if let Some(value) = index_fact.constant.and_then(Constant::integer)
                && (value < 0 || length.is_some_and(|length| value >= length as i128))
            {
                self.error(
                    "bzi.index_out_of_bounds",
                    index.span,
                    "constant index is outside the array bounds",
                )?;
            }
        }
        Ok(match array_fact {
            Some(Symbol {
                ty: Ty::Array(element, _),
                ..
            }) => Symbol::of(*element),
            _ => None,
        })
    }

    fn unary(&mut self, kind: Kind, inner: &'ast Value, span: TextSpan) -> Result<Fact, TextError> {
        let Some(argument) = self.expression(inner)? else {
            return Ok(None);
        };
        let op = operator(kind);
        let result = type_unary(op, &argument.ty);
        let mut fact = self.type_result(result, span)?;
        if let Some(fact) = &mut fact
            && let Some(argument) = typed_constant(argument)
        {
            fact.constant = eval_unary(op, argument)
                .ok()
                .and_then(|typed| Constant::from_value(typed.value));
            fact.inexact_integer = fact.constant.is_some_and(Constant::inexact_integer);
        }
        Ok(fact)
    }

    fn binary(
        &mut self,
        kind: Kind,
        left: &'ast Value,
        right: &'ast Value,
        span: TextSpan,
    ) -> Result<Fact, TextError> {
        let left = self.expression(left)?;
        let right = self.expression(right)?;
        let (Some(left), Some(right)) = (left, right) else {
            return Ok(None);
        };
        let op = operator(kind);
        let result = type_binary(op, &left.ty, &right.ty);
        if result.is_ok()
            && matches!(kind, Kind::EqualEqual | Kind::NotEqual)
            && (matches!(left.ty, Ty::Number(_)) || matches!(right.ty, Ty::Number(_)))
        {
            self.lint(
                "bzi.float_equality",
                Severity::Warning,
                span,
                "exact equality on floating-point values can be brittle",
                Some("Use approx_eq(a, b, tolerance)."),
            )?;
        }
        let mut fact = self.type_result(result, span)?;
        if let Some(fact) = &mut fact {
            let constant = match (kind, left.constant, right.constant) {
                (Kind::AndAnd, Some(Constant::Bool(false)), _) => Some(Constant::Bool(false)),
                (Kind::OrOr, Some(Constant::Bool(true)), _) => Some(Constant::Bool(true)),
                _ => typed_constant(left)
                    .zip(typed_constant(right))
                    .and_then(|(left, right)| eval_binary(op, left, right).ok())
                    .and_then(|typed| Constant::from_value(typed.value)),
            };
            fact.constant = constant;
            fact.inexact_integer = constant.is_some_and(Constant::inexact_integer);
        }
        Ok(fact)
    }

    pub(super) fn builtin(
        &mut self,
        token: Token,
        arguments: &'ast [Value],
    ) -> Result<Fact, TextError> {
        let name = self.text(token);
        let mut types = Vec::new();
        let mut constants = Vec::new();
        for arg in arguments {
            let (name, arg) = named_argument(arg);
            if let Some(name) = name {
                self.error(
                    "bzi.named_argument",
                    name.span,
                    "built-ins use positional arguments",
                )?;
            }
            if let Some(symbol) = self.expression(arg)? {
                let constant = symbol.constant;
                if let Some(constant) = constant {
                    self.charge_ty(&symbol.ty)?;
                    push(
                        &mut constants,
                        Typed {
                            ty: symbol.ty.clone(),
                            value: constant.value(),
                        },
                        self.ledger,
                    )?;
                }
                push(&mut types, symbol.ty, self.ledger)?;
            }
        }
        if types.len() != arguments.len() {
            return Ok(None);
        }
        let result = type_builtin(name, &types);
        if result.is_ok()
            && matches!(name, "round" | "floor" | "ceil")
            && matches!(constants.as_slice(), [Typed { ty: Ty::Number(Dim::LENGTH), value: crate::recipe::text::types::Val::Number(value) }] if *value != 0.0 && value.abs() < 1.0)
        {
            self.lint(
                "bzi.submeter_rounding_hint",
                Severity::Info,
                arguments[0].span,
                "length rounding uses base meters",
                Some("To round in millimeters, use round(x / 1mm) * 1mm."),
            )?;
        }
        let mut fact = self.type_result(result, token.span)?;
        if let Some(fact) = &mut fact
            && constants.len() == arguments.len()
        {
            fact.constant = eval_builtin(name, constants)
                .ok()
                .and_then(|typed| Constant::from_value(typed.value));
            fact.inexact_integer = fact.constant.is_some_and(Constant::inexact_integer);
        }
        Ok(fact)
    }
}

fn skip_legacy_number(bytes: &[u8], mut cursor: usize) -> usize {
    while bytes
        .get(cursor)
        .is_some_and(|byte| byte.is_ascii_digit() || *byte == b'.')
    {
        cursor += 1;
    }
    if matches!(bytes.get(cursor), Some(b'e' | b'E')) {
        cursor += 1;
        if matches!(bytes.get(cursor), Some(b'+' | b'-')) {
            cursor += 1;
        }
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
            cursor += 1;
        }
    }
    while bytes.get(cursor).is_some_and(u8::is_ascii_alphabetic) {
        cursor += 1;
    }
    cursor
}

fn skip_legacy_trivia(bytes: &[u8], mut cursor: usize) -> usize {
    while let Some(byte) = bytes.get(cursor) {
        if byte.is_ascii_whitespace() {
            cursor += 1;
        } else if *byte == b'#' || bytes[cursor..].starts_with(b"//") {
            while bytes
                .get(cursor)
                .is_some_and(|byte| !matches!(byte, b'\r' | b'\n'))
            {
                cursor += 1;
            }
        } else {
            break;
        }
    }
    cursor
}

pub(super) fn named_argument(value: &Value) -> (Option<Token>, &Value) {
    if let Form::NamedArg(name, inner) = &value.kind {
        (Some(*name), inner)
    } else {
        (None, value)
    }
}

fn typed_constant(symbol: Symbol) -> Option<Typed> {
    Some(Typed {
        ty: symbol.ty,
        value: symbol.constant?.value(),
    })
}

fn operator(kind: Kind) -> &'static str {
    match kind {
        Kind::Plus => "+",
        Kind::Minus => "-",
        Kind::Star => "*",
        Kind::Slash => "/",
        Kind::Bang => "!",
        Kind::EqualEqual => "==",
        Kind::NotEqual => "!=",
        Kind::Less => "<",
        Kind::LessEqual => "<=",
        Kind::Greater => ">",
        Kind::GreaterEqual => ">=",
        Kind::AndAnd => "&&",
        Kind::OrOr => "||",
        _ => "",
    }
}
