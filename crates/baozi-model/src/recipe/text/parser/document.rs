use super::*;

impl Parser<'_, '_> {
    pub(super) fn document(&mut self) -> Result<Vec<Item<Statement>>, TextError> {
        if !self.keyword("bzi") {
            return Err(TextError::invalid(
                self.peek().span,
                "expected a `bzi 1` header",
            ));
        }
        self.next();
        let version = self.expect(Kind::Number, "expected BZI version 1")?;
        if version.text(self.source) != "1" {
            return Err(TextError::at(
                ModelError::new(
                    ModelErrorKind::UnsupportedSchemaVersion,
                    "supported BZI text version is 1",
                ),
                version.span,
            ));
        }
        self.statements(1, Kind::Eof)
    }

    fn statements(&mut self, depth: usize, end: Kind) -> Result<Vec<Item<Statement>>, TextError> {
        self.depth(depth)?;
        let mut statements = Vec::new();
        while !self.take(end) {
            let item = if self.loop_clause() {
                let (variable, range) = self.loop_header()?;
                let body = self.statements(depth + 1, Kind::CloseBrace)?;
                Item::For(Repeat {
                    variable,
                    range,
                    body,
                })
            } else {
                Item::Entry(self.statement(depth)?)
            };
            push(&mut statements, item, self.ledger)?;
        }
        Ok(statements)
    }

    fn statement(&mut self, depth: usize) -> Result<Statement, TextError> {
        let token = self.name()?;
        let word = if token.kind == Kind::Ident {
            token.text(self.source)
        } else {
            ""
        };
        match word {
            "name" => {
                self.expect(Kind::Equal, "expected `=` after `name`")?;
                Ok(Statement::Name(self.value(depth)?))
            }
            "param" => {
                self.top_level_param(depth, token)?;
                self.param(depth)
            }
            "params" => {
                self.top_level_param(depth, token)?;
                Ok(Statement::Params(self.record(depth)?))
            }
            "override" => {
                self.top_level_param(depth, token)?;
                let name = self.name()?;
                self.expect(Kind::Equal, "expected `=` after override name")?;
                Ok(Statement::Override {
                    name,
                    value: self.value(depth)?,
                })
            }
            "material" | "texture" | "skeleton" => {
                let name = self.name()?;
                let (collection, value) = match word {
                    "material" => ("materials", self.record(depth)?),
                    "skeleton" => ("skeletons", self.record(depth)?),
                    _ => {
                        self.take(Kind::Equal);
                        ("textures", self.value(depth)?)
                    }
                };
                Ok(Statement::Named {
                    collection,
                    name,
                    value,
                })
            }
            "root" | "animation" | "motion" => {
                let (collection, value) = match word {
                    "root" => ("roots", self.record(depth)?),
                    "animation" => ("animations", self.record(depth)?),
                    _ => ("motions", self.value(depth)?),
                };
                Ok(Statement::Append { collection, value })
            }
            "roots" => {
                self.take(Kind::Equal);
                Ok(Statement::Roots(self.value(depth)?))
            }
            _ => self.definition(token, depth),
        }
    }

    fn top_level_param(&self, depth: usize, token: Token) -> Result<(), TextError> {
        if depth == 1 {
            Ok(())
        } else {
            Err(TextError::invalid(
                token.span,
                "parameter declarations and overrides belong at document scope",
            ))
        }
    }

    fn record(&mut self, depth: usize) -> Result<Value, TextError> {
        if self.peek().kind != Kind::OpenBrace {
            return Err(TextError::invalid(self.peek().span, "expected a record"));
        }
        self.value(depth)
    }

    fn param(&mut self, depth: usize) -> Result<Statement, TextError> {
        let name = self.name()?;
        // The record form exposes optional description metadata.
        if self.peek().kind == Kind::OpenBrace {
            return Ok(Statement::Named {
                collection: "params",
                name,
                value: self.record(depth)?,
            });
        }
        self.expect(Kind::Colon, "expected `:` after parameter name")?;
        let kind = self.expect(Kind::Ident, "expected a parameter type")?;
        self.expect(Kind::Equal, "expected `=` before parameter default")?;
        let default = self.value(depth + 1)?;
        let mut fields = Vec::new();
        for (key, value) in [
            (
                "type",
                Value {
                    kind: Form::Scalar(kind),
                    span: kind.span,
                },
            ),
            ("default", default),
        ] {
            push(
                &mut fields,
                Field {
                    key: Key::Fixed(key),
                    value,
                },
                self.ledger,
            )?;
        }
        if self.take(Kind::OpenBracket) {
            let min = self.value(depth + 1)?;
            self.expect(Kind::Range, "expected `..` between parameter bounds")?;
            let max = self.value(depth + 1)?;
            self.expect(Kind::CloseBracket, "expected `]` after parameter bounds")?;
            for (key, value) in [("min", min), ("max", max)] {
                push(
                    &mut fields,
                    Field {
                        key: Key::Fixed(key),
                        value,
                    },
                    self.ledger,
                )?;
            }
        }
        let span = TextSpan::new(name.span.start, self.tokens[self.cursor - 1].span.end);
        Ok(Statement::Named {
            collection: "params",
            name,
            value: Value {
                kind: Form::Record(fields),
                span,
            },
        })
    }

    fn definition(&mut self, name: Token, depth: usize) -> Result<Statement, TextError> {
        self.expect(Kind::Equal, "expected `=` after definition name")?;
        let mut stages = Vec::new();
        loop {
            check_limit(
                stages.len() + 1,
                self.limits.max_pipe_stages,
                "definition pipe stages",
            )
            .map_err(|error| TextError::at(error, self.peek().span))?;
            let stage = self.value(depth)?;
            if !matches!(stage.kind, Form::Tagged(..) | Form::Call(..)) {
                return Err(TextError::invalid(
                    stage.span,
                    "expected an operation with a record or positional arguments",
                ));
            }
            push(&mut stages, stage, self.ledger)?;
            if !self.take(Kind::Pipe) {
                return Ok(Statement::Define { name, stages });
            }
        }
    }
}
