use std::ops::Range;

use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind};

use super::lexer::{Kind, Token, plain_ident};
use super::{TextError, TextParseBudget, TextSpan, check_limit, push};

mod document;
mod value;

pub(super) struct Value {
    pub(super) kind: Form,
    pub(super) span: TextSpan,
}

pub(super) enum Form {
    Scalar(Token),
    Number { token: Token, negative: bool },
    Record(Vec<Field>),
    Array(Vec<Item<Value>>),
    Tagged(Token, Vec<Field>),
    Call(Token, Vec<Value>),
    Param(Token),
    Expr(Range<usize>),
}

pub(super) struct Field {
    pub(super) key: Key,
    pub(super) value: Value,
}

#[derive(Clone, Copy)]
pub(super) enum Key {
    Token(Token),
    Fixed(&'static str),
}

pub(super) enum Item<T> {
    Entry(T),
    For(Repeat<T>),
}

pub(super) struct Repeat<T> {
    pub(super) variable: Token,
    pub(super) range: Range<u64>,
    pub(super) body: Vec<Item<T>>,
}

pub(super) enum Statement {
    Name(Value),
    Define {
        name: Token,
        stages: Vec<Value>,
    },
    Named {
        collection: &'static str,
        name: Token,
        value: Value,
    },
    Append {
        collection: &'static str,
        value: Value,
    },
    Roots(Value),
    Params(Value),
    Override {
        name: Token,
        value: Value,
    },
}

pub(super) fn parse(
    source: &str,
    tokens: &[Token],
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
) -> Result<Vec<Item<Statement>>, TextError> {
    Parser {
        source,
        tokens,
        ledger,
        limits,
        cursor: 0,
    }
    .document()
}

struct Parser<'a, 'ledger> {
    source: &'a str,
    tokens: &'a [Token],
    ledger: &'ledger mut ModelLedger,
    limits: &'a TextParseBudget,
    cursor: usize,
}

impl Parser<'_, '_> {
    fn peek(&self) -> Token {
        self.tokens[self.cursor]
    }

    fn next(&mut self) -> Token {
        let token = self.peek();
        if token.kind != Kind::Eof {
            self.cursor += 1;
        }
        token
    }

    fn take(&mut self, kind: Kind) -> bool {
        self.peek().kind == kind && {
            self.next();
            true
        }
    }

    fn expect(&mut self, kind: Kind, message: &str) -> Result<Token, TextError> {
        let token = self.next();
        if token.kind == kind {
            Ok(token)
        } else {
            Err(TextError::invalid(token.span, message))
        }
    }

    fn keyword(&self, word: &str) -> bool {
        let token = self.peek();
        token.kind == Kind::Ident && token.text(self.source) == word
    }

    fn value_keyword(&self, token: Token) -> bool {
        token.kind == Kind::Ident && matches!(token.text(self.source), "true" | "false" | "null")
    }

    fn name(&mut self) -> Result<Token, TextError> {
        let token = self.next();
        if matches!(token.kind, Kind::Ident | Kind::String) {
            Ok(token)
        } else {
            Err(TextError::invalid(
                token.span,
                "expected an identifier or quoted name",
            ))
        }
    }

    fn depth(&self, depth: usize) -> Result<(), TextError> {
        check_limit(
            depth,
            self.limits.max_nesting_depth.min(256),
            "text nesting depth",
        )
        .map_err(|error| TextError::at(error, self.peek().span))
    }

    fn expression(&mut self, depth: usize) -> Result<Range<usize>, TextError> {
        let start = self.cursor;
        let mut levels = 1usize;
        loop {
            self.depth(depth + levels)?;
            match self.next().kind {
                Kind::OpenParen => levels += 1,
                Kind::CloseParen => {
                    levels -= 1;
                    if levels == 0 {
                        return Ok(start..self.cursor - 1);
                    }
                }
                Kind::Ident
                | Kind::Number
                | Kind::Mark
                | Kind::Comma
                | Kind::Plus
                | Kind::Minus
                | Kind::Star
                | Kind::Slash => {}
                _ => {
                    return Err(TextError::invalid(
                        self.tokens[self.cursor.saturating_sub(1)].span,
                        "invalid or unclosed numeric expression",
                    ));
                }
            }
        }
    }

    fn loop_clause(&self) -> bool {
        self.keyword("for")
            && self
                .tokens
                .get(self.cursor + 1)
                .is_some_and(|token| token.kind == Kind::Ident)
    }

    fn loop_header(&mut self) -> Result<(Token, Range<u64>), TextError> {
        let start = self.next();
        let variable = self.expect(Kind::Ident, "expected a loop variable")?;
        let name = variable.text(self.source);
        if !plain_ident(name) || matches!(name, "true" | "false" | "null") {
            return Err(TextError::invalid(
                variable.span,
                "expected a plain loop variable",
            ));
        }
        if !self.keyword("in") {
            return Err(TextError::invalid(
                self.peek().span,
                "expected `in` after loop variable",
            ));
        }
        self.next();
        let first = self.loop_integer()?;
        self.expect(Kind::Range, "expected `..` in loop range")?;
        let last = self.loop_integer()?;
        check_limit(
            usize::try_from(last.saturating_sub(first)).unwrap_or(usize::MAX),
            self.limits
                .max_loop_iterations
                .min(super::MAX_LOOP_ITERATIONS),
            "iterations in one loop",
        )
        .map_err(|error| TextError::at(error, start.span))?;
        self.expect(Kind::OpenBrace, "expected `{` after loop range")?;
        Ok((variable, first..last))
    }

    fn loop_integer(&mut self) -> Result<u64, TextError> {
        let token = self.expect(Kind::Number, "expected a nonnegative integer loop bound")?;
        token.text(self.source).parse().map_err(|_| {
            TextError::invalid(token.span, "expected a nonnegative integer loop bound")
        })
    }
}
