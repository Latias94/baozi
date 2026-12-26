use std::mem::size_of;
use std::ops::Range;

use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelErrorKind;

use super::cst::{CstDocument, CstToken, FrozenSpan, OverrideSpan, token_range};
use super::lexer::{Kind, Token, lex, plain_ident};
use super::{TextError, TextParseBudget, TextSpan, check_limit, push};

mod arguments;
mod document;
mod lookahead;
mod type_expr;
mod value;

#[cfg(test)]
mod tests;

use lookahead::Look;
use value::Mode;

type BlockParser<P, T> = fn(&mut P, usize) -> Result<Vec<Item<T>>, TextError>;

#[derive(Debug)]
pub(crate) struct Value {
    pub(super) kind: Form,
    pub(super) span: TextSpan,
}

#[derive(Debug)]
pub(crate) enum Form {
    Scalar(Token),
    Number { token: Token, negative: bool },
    Record(Vec<Field>),
    Array(Vec<Item<Value>>),
    Tagged(Token, Vec<Field>),
    Call(Token, Vec<Value>),
    Param(Token),
    ParamType(super::types::Dim),
    Expr(Range<usize>),
    Unary(Kind, Box<Value>),
    Binary(Kind, Box<Value>, Box<Value>),
    Index(Box<Value>, Box<Value>),
    Access(Box<Value>, Token),
    If(Box<Conditional<Value>>),
    Pipe(Vec<Value>),
    NamedArg(Token, Box<Value>),
}

#[derive(Debug)]
pub(crate) struct Field {
    pub(super) key: Key,
    pub(super) value: Value,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Key {
    Token(Token),
    Fixed(&'static str),
}

#[derive(Debug)]
pub(crate) enum Item<T> {
    Entry(T),
    For(Repeat<T>),
    If(Conditional<T>),
    Let {
        name: Token,
        ty: Option<TypeExpr>,
        value: Value,
    },
    Assert {
        condition: Value,
        message: Option<Value>,
    },
}

#[derive(Debug)]
pub(crate) struct Repeat<T> {
    pub(super) variable: Token,
    pub(super) input: RepeatInput,
    pub(super) body: Vec<Item<T>>,
}

#[derive(Debug)]
pub(crate) enum RepeatInput {
    Range {
        start: Value,
        end: Value,
        inclusive: bool,
    },
    Collection {
        index: Option<Token>,
        values: Value,
    },
}

impl RepeatInput {
    pub(super) fn expressions(&self) -> impl DoubleEndedIterator<Item = &Value> {
        let (first, end) = match self {
            Self::Range { start, end, .. } => (start, Some(end)),
            Self::Collection { values, .. } => (values, None),
        };
        std::iter::once(first).chain(end)
    }
}

#[derive(Debug)]
pub(crate) struct Conditional<T> {
    pub(super) condition: Value,
    pub(super) yes: Vec<Item<T>>,
    pub(super) no: Vec<Item<T>>,
}

#[derive(Debug)]
pub(crate) struct TypeExpr {
    pub(super) kind: TypeForm,
    pub(super) span: TextSpan,
}

#[derive(Debug)]
pub(crate) enum TypeForm {
    Named(Token),
    Dimension(super::types::Dim),
    Array(Box<TypeExpr>, Option<usize>),
    Record(Vec<(Token, TypeExpr)>),
}

#[derive(Debug)]
pub(crate) struct Callable {
    pub(super) name: Token,
    pub(super) parameters: Vec<Parameter>,
    pub(super) result: Option<TypeExpr>,
    pub(super) body: Vec<Item<Statement>>,
    pub(super) kind: CallableKind,
}

#[derive(Debug)]
pub(super) struct Parameter {
    pub(super) name: Token,
    pub(super) ty: TypeExpr,
    pub(super) default: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CallableKind {
    Function,
    Part,
    Assembly,
}

#[derive(Debug)]
pub(crate) enum Statement {
    Use {
        path: Token,
        alias: Token,
    },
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
    ChordTolerance(Value),
    UpAxis(Value),
    Override {
        name: Token,
        value: Value,
    },
    Let {
        name: Token,
        ty: Option<TypeExpr>,
        value: Value,
    },
    Assert {
        condition: Value,
        message: Option<Value>,
    },
    Callable(Callable),
    Expression(Value),
}

pub(super) fn parse_document(
    source: &str,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    control: CsgControl<'_>,
    recover: bool,
) -> Result<CstDocument, TextError> {
    let document =
        lex(source, ledger, limits, control, recover).map_err(|error| error.with_source(source))?;
    let mut document = parse_lexed(source, document, 0, ledger, limits, control, recover)
        .map_err(|error| error.with_source(source))?;
    for index in 0..document.errors.len() {
        let span = document.errors[index].span;
        let position = span.and_then(|span| document.position(source, span.start));
        document.errors[index].position = position;
    }
    document
        .errors
        .sort_unstable_by_key(|error| error.span.map(|span| span.start));
    Ok(document)
}

pub(super) fn parse_module_document(
    source: &str,
    offset: usize,
    token_base: usize,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    control: CsgControl<'_>,
) -> Result<CstDocument, TextError> {
    let shift = |span: TextSpan| TextSpan::new(span.start + offset, span.end + offset);
    let mut document =
        lex(&source[offset..], ledger, limits, control, false).map_err(|mut error| {
            error.span = error.span.map(shift);
            error
        })?;
    for token in &mut document.tokens {
        token.span = shift(token.span);
    }
    for token in &mut document.lossless {
        token.span = shift(token.span);
    }
    parse_lexed(source, document, token_base, ledger, limits, control, false)
}

fn parse_lexed(
    source: &str,
    mut document: CstDocument,
    token_base: usize,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    control: CsgControl<'_>,
    recover: bool,
) -> Result<CstDocument, TextError> {
    let look = Look::build(&document.tokens, ledger, control)?;
    let look_bytes = product(look.capacity(), size_of::<Look>())?;
    let result = Parser {
        source,
        tokens: &document.tokens,
        lossless: &document.lossless,
        statement_tokens: &mut document.statement_tokens,
        errors: &mut document.errors,
        overrides: &mut document.overrides,
        frozen: &mut document.frozen,
        ledger,
        limits,
        control,
        look: &look,
        cursor: 0,
        token_base,
        recover,
        allow_markers: true,
    }
    .document();
    drop(look);
    ledger.release_memory(look_bytes);
    document.statements = result?;
    Ok(document)
}

struct Parser<'source, 'ledger, 'control> {
    source: &'source str,
    tokens: &'source [Token],
    lossless: &'source [CstToken],
    statement_tokens: &'ledger mut Vec<Range<usize>>,
    errors: &'ledger mut Vec<TextError>,
    overrides: &'ledger mut Vec<OverrideSpan>,
    frozen: &'ledger mut Vec<FrozenSpan>,
    ledger: &'ledger mut ModelLedger,
    limits: &'source TextParseBudget,
    control: CsgControl<'control>,
    look: &'source [Look],
    cursor: usize,
    token_base: usize,
    recover: bool,
    allow_markers: bool,
}

impl Parser<'_, '_, '_> {
    fn at(&self, index: usize) -> Token {
        self.tokens
            .get(index)
            .copied()
            .unwrap_or(self.tokens[self.tokens.len() - 1])
    }

    fn peek(&self) -> Token {
        self.at(self.cursor)
    }

    fn next(&mut self) -> Token {
        let token = self.peek();
        if token.kind != Kind::Eof {
            self.cursor += 1;
        }
        token
    }

    fn last_end(&self) -> usize {
        self.at(self.cursor.saturating_sub(1)).span.end
    }

    fn significant(&self, index: usize) -> usize {
        self.look
            .get(index)
            .map_or(self.tokens.len() - 1, |look| look.significant)
    }

    fn lines(&mut self) {
        self.cursor = self.significant(self.cursor);
    }

    fn take(&mut self, kind: Kind) -> bool {
        if self.peek().kind != kind {
            return false;
        }
        self.next();
        true
    }

    fn take_lines(&mut self, kind: Kind) -> bool {
        let index = self.significant(self.cursor);
        if self.at(index).kind != kind {
            return false;
        }
        self.cursor = index;
        self.next();
        true
    }

    fn expect(&mut self, kind: Kind, message: &'static str) -> Result<Token, TextError> {
        let token = self.peek();
        if self.take(kind) {
            Ok(token)
        } else {
            Err(self.invalid(token.span, message))
        }
    }

    fn expect_lines(&mut self, kind: Kind, message: &'static str) -> Result<Token, TextError> {
        self.lines();
        self.expect(kind, message)
    }

    fn reserved_keyword(&mut self, span: TextSpan, message: &'static str) -> TextError {
        let error = self.invalid(span, message);
        if error.error.kind == ModelErrorKind::InvalidRecipe {
            error.with_code("bzi.reserved_keyword")
        } else {
            error
        }
    }

    fn invalid(&mut self, span: TextSpan, message: &'static str) -> TextError {
        self.ledger
            .charge_memory(size_of::<crate::error::ModelError>() + message.len())
            .map_or_else(TextError::from, |()| TextError::invalid(span, message))
    }

    fn keyword_at(&self, index: usize, word: &str) -> bool {
        let token = self.at(index);
        token.kind == Kind::Ident && token.text(self.source) == word
    }

    fn keyword(&self, word: &str) -> bool {
        self.keyword_at(self.cursor, word)
    }

    fn name(&mut self) -> Result<Token, TextError> {
        let (token, end) = self.joined_name(self.cursor);
        if !matches!(token.kind, Kind::Ident | Kind::String) {
            return Err(self.invalid(token.span, "expected an identifier or quoted name"));
        }
        self.cursor = end;
        Ok(token)
    }

    fn plain_name(&mut self, message: &'static str) -> Result<Token, TextError> {
        let token = self.expect(Kind::Ident, message)?;
        if !plain_ident(token.text(self.source)) {
            return Err(self.invalid(token.span, message));
        }
        Ok(token)
    }

    fn depth(&self, depth: usize) -> Result<(), TextError> {
        check_limit(
            depth,
            self.limits.max_nesting_depth.min(256),
            "text nesting depth",
        )
        .map_err(|error| TextError::at(error, self.peek().span))
    }

    fn step(&mut self) -> Result<(), TextError> {
        self.control.check()?;
        self.ledger.charge_work(1)?;
        Ok(())
    }

    fn boxed<T>(&mut self, value: T) -> Result<Box<T>, TextError> {
        self.ledger.charge_memory(size_of::<T>())?;
        Ok(Box::new(value))
    }

    fn without_markers<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<T, TextError>,
    ) -> Result<T, TextError> {
        let previous = std::mem::replace(&mut self.allow_markers, false);
        let result = parse(self);
        self.allow_markers = previous;
        result
    }

    fn loop_clause(&self) -> bool {
        let variable = self.significant(self.cursor + 1);
        let next = self.significant(variable + 1);
        self.keyword("for")
            && self.at(variable).kind == Kind::Ident
            && (self.keyword_at(next, "in") || self.at(next).kind == Kind::Comma)
    }

    fn loop_header(&mut self, depth: usize) -> Result<(Token, RepeatInput), TextError> {
        self.next();
        self.lines();
        let first = self.loop_variable()?;
        let (index, variable) = if self.take_lines(Kind::Comma) {
            self.lines();
            let variable = self.loop_variable()?;
            if variable.text(self.source) == first.text(self.source) {
                return Err(self.invalid(
                    variable.span,
                    "collection index and item must have different names",
                ));
            }
            (Some(first), variable)
        } else {
            (None, first)
        };
        self.lines();
        if !self.keyword("in") {
            return Err(self.invalid(self.peek().span, "expected `in` after loop bindings"));
        }
        self.next();
        let input = self.without_markers(|parser| {
            parser.lines();
            let first = parser.value(depth, Mode::HEADER)?;
            if let Some(inclusive) = parser.range_operator() {
                if let Some(index) = index {
                    return Err(parser.invalid(
                        index.span,
                        "only collection loops bind an index and an item",
                    ));
                }
                parser.lines();
                let end = parser.value(depth, Mode::HEADER)?;
                Ok(RepeatInput::Range {
                    start: first,
                    end,
                    inclusive,
                })
            } else {
                Ok(RepeatInput::Collection {
                    index,
                    values: first,
                })
            }
        })?;
        self.expect_lines(Kind::OpenBrace, "expected `{` after loop input")?;
        Ok((variable, input))
    }

    fn range_operator(&mut self) -> Option<bool> {
        let index = self.significant(self.cursor);
        let inclusive = match self.at(index).kind {
            Kind::Range => false,
            Kind::RangeInclusive => true,
            _ => return None,
        };
        self.cursor = index + 1;
        Some(inclusive)
    }

    fn loop_variable(&mut self) -> Result<Token, TextError> {
        let token = self.plain_name("expected a plain loop variable")?;
        if matches!(token.text(self.source), "true" | "false" | "null") {
            return Err(self.invalid(token.span, "expected a plain loop variable"));
        }
        Ok(token)
    }

    fn conditional<T>(
        &mut self,
        depth: usize,
        block: BlockParser<Self, T>,
    ) -> Result<Conditional<T>, TextError> {
        self.depth(depth)?;
        self.next();
        self.lines();
        let condition = self.without_markers(|parser| parser.value(depth, Mode::HEADER))?;
        self.expect_lines(Kind::OpenBrace, "expected `{` after if condition")?;
        let yes = block(self, depth + 1)?;
        let mut no = Vec::new();
        let alternate = self.significant(self.cursor);
        let after_else = self.significant(alternate + 1);
        if self.keyword_at(alternate, "else") && !self.definition_at(alternate) {
            if self.at(after_else).kind == Kind::OpenBrace {
                self.cursor = after_else + 1;
                no = block(self, depth + 1)?;
            } else if self.if_clause_at(after_else) {
                self.cursor = after_else;
                let nested = self.conditional(depth + 1, block)?;
                push(&mut no, Item::If(nested), self.ledger)?;
            }
        }
        Ok(Conditional { condition, yes, no })
    }

    fn frozen(&mut self, mark: Token, open: Token, depth: usize) -> Result<Form, TextError> {
        let start = self.cursor;
        let mut levels = 1usize;
        let mut contains_newline = self.at(start - 2).kind == Kind::Newline;
        loop {
            self.step()?;
            self.depth(depth + levels)?;
            let token = self.next();
            match token.kind {
                Kind::Eof => {
                    return Err(self.invalid(open.span, "unclosed `$(...)` expression"));
                }
                Kind::Newline => contains_newline = true,
                Kind::OpenParen => levels += 1,
                Kind::CloseParen => {
                    levels -= 1;
                    if levels == 0 {
                        let span = TextSpan::new(mark.span.start, token.span.end);
                        push(
                            self.frozen,
                            FrozenSpan {
                                span,
                                tokens: token_range(self.lossless, span),
                                contains_newline,
                            },
                            self.ledger,
                        )?;
                        return Ok(Form::Expr(
                            start + self.token_base..self.cursor - 1 + self.token_base,
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    fn recover_error(&mut self, error: TextError) -> Result<(), TextError> {
        if !self.recover || error.error.kind != ModelErrorKind::InvalidRecipe {
            return Err(error);
        }
        let lexical = error
            .span
            .is_some_and(|span| self.peek().kind == Kind::Invalid && self.peek().span == span);
        if !lexical {
            push(self.errors, error, self.ledger)?;
        }
        Ok(())
    }
}
