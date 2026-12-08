use super::*;
use crate::recipe::text::lexer::is_reserved;

impl Parser<'_, '_, '_> {
    pub(super) fn document(&mut self) -> Result<Vec<Item<Statement>>, TextError> {
        self.lines();
        self.expect(Kind::Ident, "expected a `bzi 1` header")?;
        self.expect_lines(Kind::Number, "expected BZI version 1")?;
        self.statements(1, Kind::Eof)
    }

    fn statements(&mut self, depth: usize, end: Kind) -> Result<Vec<Item<Statement>>, TextError> {
        self.depth(depth)?;
        let mut statements = Vec::new();
        loop {
            self.lines();
            if self.take(end) {
                return Ok(statements);
            }
            self.step()?;
            if self.peek().kind == Kind::Eof {
                let error = self.invalid(self.peek().span, "expected `}` to close block");
                self.recover_error(error)?;
                return Ok(statements);
            }
            let start = self.cursor;
            let override_count = self.overrides.len();
            let frozen_count = self.frozen.len();
            let parsed = self.statement_item(depth).and_then(|item| {
                let is_expression = matches!(item, Item::Entry(Statement::Expression(_)));
                if end != Kind::Eof && is_expression {
                    self.block_ambiguity()?;
                }
                let separator =
                    self.take(Kind::Semicolon) || end != Kind::Eof && self.take(Kind::Comma);
                if !separator
                    && !matches!(self.peek().kind, Kind::Newline)
                    && self.peek().kind != end
                    && (is_expression || !self.statement_anchor(self.cursor))
                {
                    return Err(self.invalid(self.peek().span, "expected a statement separator"));
                }
                Ok(item)
            });
            match parsed {
                Ok(item) => {
                    if depth == 1 {
                        let span = TextSpan::new(self.at(start).span.start, self.last_end());
                        push(
                            self.statement_tokens,
                            token_range(self.lossless, span),
                            self.ledger,
                        )?;
                    }
                    push(&mut statements, item, self.ledger)?;
                }
                Err(error) => {
                    self.overrides.truncate(override_count);
                    self.frozen.truncate(frozen_count);
                    self.recover_error(error)?;
                    self.synchronize(start, end)?;
                }
            }
        }
    }

    fn statement_block(&mut self, depth: usize) -> Result<Vec<Item<Statement>>, TextError> {
        self.statements(depth, Kind::CloseBrace)
    }

    fn statement_item(&mut self, depth: usize) -> Result<Item<Statement>, TextError> {
        if !self.definition_at(self.cursor) {
            if self.loop_clause() {
                let (variable, input) = self.loop_header(depth)?;
                let body = self.statement_block(depth + 1)?;
                return Ok(Item::For(Repeat {
                    variable,
                    input,
                    body,
                }));
            }
            if self.if_clause_at(self.cursor) {
                return self.conditional(depth, Self::statement_block).map(Item::If);
            }
        }
        self.statement(depth).map(Item::Entry)
    }

    fn statement(&mut self, depth: usize) -> Result<Statement, TextError> {
        let token = self.peek();
        let word = if token.kind == Kind::Ident {
            token.text(self.source)
        } else {
            ""
        };
        let next = self.significant(self.cursor + 1);
        let suffix = self.at(next).kind;
        if self.definition_at(self.cursor) {
            let name = self.name()?;
            self.expect_lines(Kind::Equal, "expected `=` after definition name")?;
            self.lines();
            let value = self.value(depth, Mode::NAMED)?;
            return match (name.text(self.source), &value.kind) {
                ("name", _) => Ok(Statement::Name(value)),
                ("roots", _) => Ok(Statement::Roots(value)),
                (binding, Form::Tagged(tag, _))
                    if depth == 1
                        && name.kind == Kind::Ident
                        && plain_ident(binding)
                        && tag.text(self.source) == "profile"
                        && tag.span.start == value.span.start =>
                {
                    Err(self.invalid(
                        name.span,
                        "profiles are bound with 'let', e.g. 'let p = profile { ... }'",
                    ))
                }
                _ => self.definition(name, value),
            };
        }

        match word {
            "use" if suffix == Kind::String => {
                if depth != 1 {
                    return Err(self.invalid(token.span, "module imports belong at document scope"));
                }
                let path = self.at(next);
                self.cursor = self.significant(next + 1);
                if !self.keyword("as") {
                    return Err(self.invalid(self.peek().span, "expected `as` after module path"));
                }
                self.next();
                self.lines();
                Ok(Statement::Use {
                    path,
                    alias: self.new_name()?,
                })
            }
            "option" if self.decl_name_before(next, &[Kind::Equal]) => {
                if depth != 1 {
                    return Err(self.invalid(token.span, "options belong at document scope"));
                }
                self.cursor = next;
                let name = self.plain_name("expected an option name")?;
                self.expect_lines(Kind::Equal, "expected `=` after option name")?;
                self.lines();
                match name.text(self.source) {
                    "chord_tol" => Ok(Statement::ChordTolerance(self.value(depth, Mode::NAMED)?)),
                    "up_axis" => Ok(Statement::UpAxis(self.value(depth, Mode::NAMED)?)),
                    _ => Err(self.invalid(name.span, "unknown document option")),
                }
            }
            "param" if self.decl_name_before(next, &[Kind::Colon, Kind::OpenBrace]) => {
                self.top_level_param(depth, token)?;
                self.cursor = next;
                self.param(depth)
            }
            "params" if suffix == Kind::OpenBrace => {
                self.top_level_param(depth, token)?;
                self.cursor = next;
                let value = self.value(depth, Mode::BLOCK)?;
                if !matches!(value.kind, Form::Record(_)) {
                    return Err(self.invalid(value.span, "expected a record after `params`"));
                }
                Ok(Statement::Params(value))
            }
            "override" if self.decl_name_before(next, &[Kind::Equal]) => {
                self.top_level_param(depth, token)?;
                self.cursor = next;
                self.override_statement(depth, token)
            }
            "let" if self.decl_name_before(next, &[Kind::Colon, Kind::Equal]) => {
                let (name, ty, value) = self.let_binding(depth)?;
                Ok(Statement::Let { name, ty, value })
            }
            "assert" if self.assert_clause() => {
                let (condition, message) = self.assertion(depth, false)?;
                Ok(Statement::Assert { condition, message })
            }
            "fn" | "part" if self.decl_name_before(next, &[Kind::OpenParen]) => {
                self.cursor = next;
                self.callable(depth, word == "part")
                    .map(Statement::Callable)
            }
            "material" | "skeleton" if self.decl_name_before(next, &[Kind::OpenBrace]) => {
                self.cursor = next;
                let name = self.name()?;
                self.lines();
                let collection = if word == "material" {
                    "materials"
                } else {
                    "skeletons"
                };
                Ok(Statement::Named {
                    collection,
                    name,
                    value: self.value(depth, Mode::BLOCK)?,
                })
            }
            "texture" if matches!(suffix, Kind::Ident | Kind::String) => {
                self.cursor = next;
                let name = self.name()?;
                self.take_lines(Kind::Equal);
                self.lines();
                Ok(Statement::Named {
                    collection: "textures",
                    name,
                    value: self.value(depth, Mode::NAMED)?,
                })
            }
            "root" | "place" | "node" | "animation" if suffix == Kind::OpenBrace => {
                self.cursor = next;
                let collection = if word == "animation" {
                    "animations"
                } else {
                    "roots"
                };
                Ok(Statement::Append {
                    collection,
                    value: self.value(depth, Mode::BLOCK)?,
                })
            }
            "motion" if matches!(suffix, Kind::Ident | Kind::String | Kind::OpenBrace) => {
                self.cursor = next;
                Ok(Statement::Append {
                    collection: "motions",
                    value: self.value(depth, Mode::NAMED)?,
                })
            }
            "roots" if matches!(suffix, Kind::OpenBracket | Kind::OpenBrace) => {
                self.cursor = next;
                Ok(Statement::Roots(self.value(depth, Mode::BLOCK)?))
            }
            _ if is_reserved(word)
                && next == self.cursor + 1
                && !matches!(
                    suffix,
                    Kind::Eof | Kind::CloseBrace | Kind::Semicolon | Kind::Comma
                ) =>
            {
                Err(self.invalid(token.span, "reserved keyword cannot start a declaration"))
            }
            _ => self.value(depth, Mode::BLOCK).map(Statement::Expression),
        }
    }

    fn top_level_param(&mut self, depth: usize, token: Token) -> Result<(), TextError> {
        if depth == 1 {
            Ok(())
        } else {
            Err(self.invalid(
                token.span,
                "parameter declarations and overrides belong at document scope",
            ))
        }
    }

    fn param(&mut self, depth: usize) -> Result<Statement, TextError> {
        let name = self.name()?;
        self.lines();
        if self.peek().kind == Kind::OpenBrace {
            return Ok(Statement::Named {
                collection: "params",
                name,
                value: self.value(depth, Mode::BLOCK)?,
            });
        }
        self.expect(Kind::Colon, "expected `:` after parameter name")?;
        let kind = self.expect_lines(Kind::Ident, "expected a parameter type")?;
        self.expect_lines(Kind::Equal, "expected `=` before parameter default")?;
        self.lines();
        let default = self.value(depth + 1, Mode::PARAM_DEFAULT)?;
        let mut fields = Vec::new();
        self.param_field(
            &mut fields,
            "type",
            Value {
                kind: Form::Scalar(kind),
                span: kind.span,
            },
        )?;
        self.param_field(&mut fields, "default", default)?;
        if self.take_lines(Kind::OpenBracket) {
            self.lines();
            let min = self.value(depth + 1, Mode::DELIMITED)?;
            self.expect_lines(Kind::Range, "expected `..` between parameter bounds")?;
            self.lines();
            let max = self.value(depth + 1, Mode::DELIMITED)?;
            self.expect_lines(Kind::CloseBracket, "expected `]` after parameter bounds")?;
            self.param_field(&mut fields, "min", min)?;
            self.param_field(&mut fields, "max", max)?;
        }
        Ok(Statement::Named {
            collection: "params",
            name,
            value: Value {
                kind: Form::Record(fields),
                span: TextSpan::new(name.span.start, self.last_end()),
            },
        })
    }

    fn param_field(
        &mut self,
        fields: &mut Vec<Field>,
        key: &'static str,
        value: Value,
    ) -> Result<(), TextError> {
        push(
            fields,
            Field {
                key: Key::Fixed(key),
                value,
            },
            self.ledger,
        )?;
        Ok(())
    }

    fn override_statement(&mut self, depth: usize, start: Token) -> Result<Statement, TextError> {
        let name = self.name()?;
        self.expect_lines(Kind::Equal, "expected `=` after override name")?;
        self.lines();
        let value = self.value(depth, Mode::NAMED)?;
        let statement = TextSpan::new(start.span.start, value.span.end);
        push(
            self.overrides,
            OverrideSpan {
                name,
                statement,
                value: value.span,
                tokens: token_range(self.lossless, statement),
                value_tokens: token_range(self.lossless, value.span),
            },
            self.ledger,
        )?;
        Ok(Statement::Override { name, value })
    }

    fn definition(&mut self, name: Token, value: Value) -> Result<Statement, TextError> {
        let stages = match value.kind {
            Form::Pipe(stages) => stages,
            _ => {
                check_limit(1, self.limits.max_pipe_stages, "definition pipe stages")
                    .map_err(|error| TextError::at(error, value.span))?;
                let mut stages = Vec::new();
                push(&mut stages, value, self.ledger)?;
                stages
            }
        };
        Ok(Statement::Define { name, stages })
    }

    pub(super) fn let_binding(
        &mut self,
        depth: usize,
    ) -> Result<(Token, Option<TypeExpr>, Value), TextError> {
        self.next();
        self.lines();
        let name = self.new_name()?;
        let ty = if self.take_lines(Kind::Colon) {
            Some(self.type_expr(depth + 1)?)
        } else {
            None
        };
        self.expect_lines(Kind::Equal, "expected `=` after let binding")?;
        self.lines();
        let value = self.without_markers(|parser| parser.value(depth, Mode::BLOCK))?;
        Ok((name, ty, value))
    }

    pub(super) fn assertion(
        &mut self,
        depth: usize,
        in_splice: bool,
    ) -> Result<(Value, Option<Value>), TextError> {
        self.next();
        self.lines();
        self.without_markers(|parser| {
            let condition = parser.value(depth, Mode::BLOCK)?;
            let comma = parser.peek().kind == Kind::Comma;
            let following = parser.at(parser.significant(parser.cursor + 1));
            let message = if comma && (!in_splice || following.kind == Kind::String) {
                parser.next();
                parser.lines();
                Some(parser.value(depth, Mode::BLOCK)?)
            } else {
                None
            };
            Ok((condition, message))
        })
    }

    fn callable(&mut self, depth: usize, is_part: bool) -> Result<Callable, TextError> {
        let name = self.new_name()?;
        self.expect_lines(Kind::OpenParen, "expected `(` after callable name")?;
        let mut parameters = Vec::new();
        while !self.take_lines(Kind::CloseParen) {
            self.step()?;
            self.lines();
            let parameter = self.new_name()?;
            self.expect_lines(Kind::Colon, "expected `:` after callable parameter")?;
            let ty = self.type_expr(depth + 1)?;
            push(&mut parameters, (parameter, ty), self.ledger)?;
            if self.take_lines(Kind::CloseParen) {
                break;
            }
            self.expect_lines(Kind::Comma, "expected `,` between callable parameters")?;
        }
        self.expect_lines(Kind::Arrow, "expected `->` before callable result type")?;
        let result = self.type_expr(depth + 1)?;
        self.expect_lines(Kind::OpenBrace, "expected callable body")?;
        let body = self.without_markers(|parser| parser.statement_block(depth + 1))?;
        Ok(Callable {
            name,
            parameters,
            result,
            body,
            is_part,
        })
    }

    fn type_expr(&mut self, depth: usize) -> Result<TypeExpr, TextError> {
        self.lines();
        self.depth(depth)?;
        self.step()?;
        let start = self.peek();
        let kind = if self.take(Kind::OpenBracket) {
            let element = self.type_expr(depth + 1)?;
            let length = if self.take_lines(Kind::Semicolon) {
                let token = self.expect_lines(Kind::Number, "expected a fixed-array length")?;
                Some(token.text(self.source).parse::<usize>().map_err(|_| {
                    self.invalid(token.span, "expected a nonnegative integer array length")
                })?)
            } else {
                None
            };
            self.expect_lines(Kind::CloseBracket, "expected `]` after array type")?;
            TypeForm::Array(self.boxed(element)?, length)
        } else if self.take(Kind::OpenBrace) {
            let mut fields = Vec::new();
            while !self.take_lines(Kind::CloseBrace) {
                self.lines();
                let field = self.plain_name("expected a record field name")?;
                self.expect_lines(Kind::Colon, "expected `:` after record field name")?;
                let ty = self.type_expr(depth + 1)?;
                push(&mut fields, (field, ty), self.ledger)?;
                if self.take_lines(Kind::CloseBrace) {
                    break;
                }
                self.expect_lines(Kind::Comma, "expected `,` between record fields")?;
            }
            TypeForm::Record(fields)
        } else {
            TypeForm::Named(self.plain_name("expected a type name")?)
        };
        Ok(TypeExpr {
            kind,
            span: TextSpan::new(start.span.start, self.last_end()),
        })
    }

    fn new_name(&mut self) -> Result<Token, TextError> {
        let token = self.plain_name("expected a plain binding name")?;
        let name = token.text(self.source);
        if name.contains("__") {
            Err(self.invalid(token.span, "new binding names cannot contain `__`"))
        } else if is_reserved(name) {
            Err(self.invalid(token.span, "reserved keyword cannot name a binding"))
        } else {
            Ok(token)
        }
    }

    pub(super) fn let_clause(&self) -> bool {
        self.keyword("let")
            && self.decl_name_before(
                self.significant(self.cursor + 1),
                &[Kind::Colon, Kind::Equal],
            )
    }

    pub(super) fn assert_clause(&self) -> bool {
        self.keyword("assert")
            && matches!(
                self.at(self.cursor + 1).kind,
                Kind::Ident
                    | Kind::String
                    | Kind::Number
                    | Kind::Minus
                    | Kind::Bang
                    | Kind::OpenParen
                    | Kind::OpenBracket
                    | Kind::Mark
            )
    }

    pub(super) fn block_ambiguity(&mut self) -> Result<(), TextError> {
        if self.peek().kind == Kind::Newline {
            let token = self.at(self.significant(self.cursor));
            if matches!(token.kind, Kind::Minus | Kind::OpenParen) {
                return Err(self.invalid(
                    token.span,
                    "ambiguous new expression; insert `;` or `,` before `(-expr)` or `(...)`, or keep the operator or call on the previous line",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn definition_at(&self, index: usize) -> bool {
        self.decl_name_before(index, &[Kind::Equal])
    }

    fn decl_name_before(&self, index: usize, following: &[Kind]) -> bool {
        if !matches!(self.at(index).kind, Kind::Ident | Kind::String) {
            return false;
        }
        let (_, end) = self.joined_name(index);
        following.contains(&self.at(self.significant(end)).kind)
    }

    fn statement_anchor(&self, index: usize) -> bool {
        self.definition_at(index)
            || self.at(index).kind == Kind::Ident
                && matches!(
                    self.at(index).text(self.source),
                    "param"
                        | "params"
                        | "override"
                        | "let"
                        | "assert"
                        | "fn"
                        | "part"
                        | "material"
                        | "texture"
                        | "skeleton"
                        | "root"
                        | "place"
                        | "node"
                        | "option"
                        | "roots"
                        | "animation"
                        | "motion"
                        | "if"
                        | "for"
                        | "use"
                        | "name"
                )
    }

    fn synchronize(&mut self, start: usize, end: Kind) -> Result<(), TextError> {
        self.cursor = self.cursor.max(start + 1);
        while self.peek().kind != Kind::Eof && self.peek().kind != end {
            self.step()?;
            if self.statement_anchor(self.cursor) {
                break;
            }
            if self.take(Kind::Semicolon) {
                break;
            }
            if let Some(end) = self.group_end(self.cursor) {
                self.cursor = end + 1;
            } else {
                self.next();
            }
        }
        Ok(())
    }
}
