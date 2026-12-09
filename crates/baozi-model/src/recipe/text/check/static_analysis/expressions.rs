use crate::recipe::text::lexer::{ident_continue, ident_start};
use crate::recipe::text::types::{
    Typed, builtin_arguments, eval_binary, eval_builtin, eval_unary, record_access_name,
};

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
            Form::Access(base, fields) => {
                let fact = self.expression(base)?;
                self.record_access(
                    fact,
                    record_access_name(self.source, base),
                    self.text(*fields),
                    fields.span,
                )?
            }
            Form::Array(items) => self.natural(|analysis| analysis.array(items, value.span))?,
            Form::If(branch) => {
                let constant = self.condition(&branch.condition)?;
                let yes = self.branch_value(&branch.yes, branch.condition.span)?;
                let no = self.branch_value(&branch.no, branch.condition.span)?;
                let fact = self.merge_branches(yes, no, constant, value.span)?;
                if let Some(ref symbol) = fact {
                    self.out
                        .remember_expression_type(value.span, &symbol.ty, self.ledger)?;
                }
                fact
            }
            Form::Call(name, args) => self.call(*name, args, false)?,
            Form::Tagged(tag, fields) => self.tagged(*tag, fields, false, value.span)?,
            Form::Pipe(stages) => self.pipe_expression(stages)?,
            Form::Param(_) | Form::Expr(_) => {
                self.marker_error(value.span)?;
                None
            }
            Form::Record(fields) => self.record_expression(fields)?,
            Form::NamedArg(_, _) | Form::ParamType(_) => {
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
        if let Some((file, path)) = self.modules.qualified(token.span, name) {
            let (name, fields) = path
                .split_once('.')
                .map_or((path, None), |(name, fields)| (name, Some(fields)));
            let fact = match self.modules.export(file, name) {
                Some(Export::Constant) => self
                    .exports
                    .get(&file)
                    .and_then(|scope| scope.get(name))
                    .and_then(|binding| binding.fact.clone()),
                Some(Export::Material) => Symbol::of(Ty::Material),
                Some(Export::Texture) => Symbol::of(Ty::String),
                _ => {
                    let error = self.modules.missing_export(file, name, token.span);
                    self.out.error(error, self.ledger)?;
                    return Ok(None);
                }
            };
            if let Some(symbol) = &fact {
                self.charge_ty(&symbol.ty)?;
            }
            return if let Some(fields) = fields {
                self.record_access(fact, name, fields, token.span)
            } else {
                Ok(fact)
            };
        }
        match name {
            "true" | "false" => Ok(Symbol::constant(
                Ty::Bool,
                Some(Constant::Bool(name == "true")),
            )),
            name => {
                let is_template = name.contains(['{', '}']);
                if is_template {
                    self.interpolation(token)?;
                }
                if let Some((role, fact)) = self.lookup(name)? {
                    if role == Role::Def
                        && !(self.in_part() && self.lexical_role(name) == Some(Role::Def))
                    {
                        self.definition_reference(token)?;
                    }
                    return Ok(fact);
                }
                if !is_template
                    && let Some((base, fields)) = name.split_once('.')
                    && let Some((_, fact)) = self.lookup(base)?
                {
                    return self.record_access(fact, base, fields, token.span);
                }
                if is_template {
                    return Ok(Symbol::of(Ty::Shape));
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

    fn record_expression(&mut self, fields: &'ast [Field]) -> Result<Fact, TextError> {
        let mut record = BTreeMap::new();
        let mut valid = true;
        for field in fields {
            let name = match crate::recipe::text::types::record_key(
                field.key,
                self.source,
                field.value.span,
            ) {
                Ok(name) => name,
                Err(error) => {
                    self.out.error(error, self.ledger)?;
                    valid = false;
                    continue;
                }
            };
            if let Some(symbol) = self.expression(&field.value)? {
                self.ledger.charge_memory(name.len())?;
                charge_map_entry::<String, Ty>(self.ledger)?;
                if record.insert(name.to_owned(), symbol.ty).is_some() {
                    self.error(
                        "bzi.duplicate_field",
                        field.value.span,
                        format!("duplicate record field `{name}`"),
                    )?;
                    valid = false;
                }
            } else {
                valid = false;
            }
        }
        Ok(valid.then(|| Symbol::of(Ty::Record(record))).flatten())
    }

    fn record_access<'record>(
        &mut self,
        mut fact: Fact,
        mut record: &'record str,
        fields: &'record str,
        span: TextSpan,
    ) -> Result<Fact, TextError> {
        for field in fields.split('.') {
            let Some(base) = fact else {
                return Ok(None);
            };
            self.tick(span)?;
            fact = self.type_result(base.ty.field(field, record), span)?;
            record = field;
        }
        Ok(fact)
    }

    pub(super) fn interpolation(&mut self, token: Token) -> Result<(), TextError> {
        let decoded = self.decoded_name(token)?;
        let mut tail = decoded.as_ref();
        while let Some(index) = tail.find(['{', '}']) {
            self.tick(token.span)?;
            tail = &tail[index..];
            if tail.starts_with("{{") || tail.starts_with("}}") {
                tail = &tail[2..];
                continue;
            }
            let Some((name, rest)) = tail.strip_prefix('{').and_then(|s| s.split_once('}')) else {
                return self.error(
                    "bzi.invalid_interpolation",
                    token.span,
                    "unmatched interpolation brace; double it for literal text",
                );
            };
            if crate::recipe::text::parameters::interpolation_integer(name).is_some() {
                tail = rest;
                continue;
            }
            match self.lookup_lexical(name)? {
                Some((_, Some(fact))) if fact.ty != Ty::String && !integer_type(&fact.ty) => {
                    self.error(
                        "bzi.type_mismatch",
                        token.span,
                        format!(
                            "interpolation requires a string or integer binding, found {}",
                            fact.ty
                        ),
                    )?;
                }
                Some(_) => {}
                None => self.error(
                    "bzi.unknown_binding",
                    token.span,
                    "unknown interpolation binding",
                )?,
            }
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
            let count = analysis.visit_items(items, &mut |analysis, value| {
                fact = analysis.expression(value)?;
                Ok(())
            })?;
            if count != Some(1)
                || items
                    .iter()
                    .any(|item| matches!(item, Item::If(_) | Item::For(_)))
            {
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
    ) -> Result<Option<usize>, TextError> {
        let mut count = Some(0usize);
        for item in items {
            let added = match item {
                Item::Entry(value) => {
                    self.tick(value.span)?;
                    visit(self, value)?;
                    Some(1)
                }
                Item::Let { name, ty, value } => {
                    self.tick(name.span)?;
                    self.let_binding(*name, ty.as_ref(), value)?;
                    Some(0)
                }
                Item::Assert { condition, message } => {
                    self.tick(condition.span)?;
                    self.assertion(condition, message.as_ref())?;
                    Some(0)
                }
                Item::If(branch) => {
                    let constant = self.condition(&branch.condition)?;
                    let yes = self.with_scope(|a| a.visit_items(&branch.yes, visit))?;
                    let no = self.with_scope(|a| a.visit_items(&branch.no, visit))?;
                    match constant {
                        Some(true) => yes,
                        Some(false) => no,
                        None if yes == no => yes,
                        None => None,
                    }
                }
                Item::For(repeat) => {
                    let (body, iterations) =
                        self.loop_body(repeat, |a| a.visit_items(&repeat.body, visit))?;
                    match (body, iterations) {
                        (Some(0), _) | (_, Some(0)) => Some(0),
                        (Some(body), Some(iterations)) => body.checked_mul(iterations),
                        _ => None,
                    }
                }
            };
            count = count.zip(added).and_then(|(a, b)| a.checked_add(b));
        }
        Ok(count)
    }

    fn array(&mut self, items: &'ast [Item<Value>], span: TextSpan) -> Result<Fact, TextError> {
        self.with_scope(|analysis| analysis.array_items(items, span))
    }

    fn array_items(
        &mut self,
        items: &'ast [Item<Value>],
        span: TextSpan,
    ) -> Result<Fact, TextError> {
        let mut element: Fact = None;
        let mut invalid = false;
        let count = self.visit_items(items, &mut |analysis, value| {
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
            let ty = Ty::Array(Box::new(element.ty), count);
            self.out.remember_expression_type(span, &ty, self.ledger)?;
            return Ok(Some(Symbol {
                ty,
                constant: None,
                inexact_integer: element.inexact_integer,
                collapsed_zero_vector: false,
                dimensional_divisor: false,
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
        if kind == Kind::Amp {
            self.error(
                "bzi.selector_operator",
                span,
                "`&` requires a face or edge selector slot",
            )?;
            return Ok(None);
        }
        // Parentheses around the whole division extend its span beyond the divisor.
        let follows_division = kind == Kind::Star
            && matches!(&left.kind, Form::Binary(Kind::Slash, _, divisor)
                if left.span.end == divisor.span.end);
        let left = self.expression(left)?;
        let right = self.expression(right)?;
        let (Some(left), Some(right)) = (left, right) else {
            return Ok(None);
        };
        let op = operator(kind);
        let result = type_binary(op, &left.ty, &right.ty);
        let dimensional_right = matches!(right.ty, Ty::Number(dim) if dim != Dim::FLOAT);
        if result.is_ok() && follows_division && (left.dimensional_divisor || dimensional_right) {
            self.lint(
                "bzi.ambiguous_division_chain",
                Severity::Warning,
                span,
                "this quantity expression divides and multiplies from left to right",
                Some(
                    "Write `(a / b) * c` or `a / (b * c)` to make the intended grouping explicit.",
                ),
            )?;
        }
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
            fact.dimensional_divisor = kind == Kind::Slash && dimensional_right;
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
        piped: bool,
    ) -> Result<Fact, TextError> {
        let name = self.text(token);
        let bound = match builtin_arguments(name, arguments, piped, self.source, token.span) {
            Ok(bound) => bound,
            Err(error) => {
                self.out.error(error, self.ledger)?;
                return Ok(None);
            }
        };
        self.builtin_types(token, bound, piped)
    }

    pub(super) fn builtin_types(
        &mut self,
        token: Token,
        bound: impl Iterator<Item = &'ast Value>,
        piped: bool,
    ) -> Result<Fact, TextError> {
        let name = self.text(token);
        let mut bound = bound.peekable();
        let first = bound.peek().map_or(token.span, |arg| arg.span);
        let mut types = Vec::new();
        let mut constants = Vec::new();
        let mut count = usize::from(piped);
        if piped {
            push(&mut types, Ty::Profile, self.ledger)?;
        }
        for arg in bound {
            count += 1;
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
        if types.len() != count {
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
                first,
                "length rounding uses base meters",
                Some("To round in millimeters, use round(x / 1mm) * 1mm."),
            )?;
        }
        let mut fact = self.type_result(result, token.span)?;
        if let Some(fact) = &mut fact
            && constants.len() == count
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
        Kind::Percent => "%",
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
