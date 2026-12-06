//! Iterative parsing of compound values at the full Recipe v1 nesting limit.

use super::*;
use crate::budget::product;

struct Frame {
    start: Token,
    child_depth: usize,
    contents: Contents,
}

enum Contents {
    Record {
        tag: Option<Token>,
        fields: Vec<Field>,
        pending: Option<Key>,
    },
    Array {
        repeat: Option<(Token, Range<u64>)>,
        items: Vec<Item<Value>>,
    },
    Call(Vec<Value>),
}

enum Complete {
    Value(Value),
    Repeat(Repeat<Value>),
}

impl Frame {
    fn end(&self) -> Kind {
        match self.contents {
            Contents::Record { .. }
            | Contents::Array {
                repeat: Some(_), ..
            } => Kind::CloseBrace,
            Contents::Array { repeat: None, .. } => Kind::CloseBracket,
            Contents::Call(_) => Kind::CloseParen,
        }
    }

    fn separator(&self, parser: &mut Parser<'_, '_>) -> Result<(), TextError> {
        match self.contents {
            Contents::Array {
                repeat: Some(_), ..
            } => {
                parser.take(Kind::Comma);
            }
            _ => {
                parser.expect(Kind::Comma, "expected `,` or the closing delimiter")?;
            }
        }
        Ok(())
    }

    fn append(&mut self, complete: Complete, ledger: &mut ModelLedger) -> Result<(), TextError> {
        match (&mut self.contents, complete) {
            (
                Contents::Record {
                    fields, pending, ..
                },
                Complete::Value(value),
            ) => {
                push(
                    fields,
                    Field {
                        key: pending.take().expect("record field name"),
                        value,
                    },
                    ledger,
                )?;
            }
            (Contents::Array { items, .. }, Complete::Value(value)) => {
                push(items, Item::Entry(value), ledger)?
            }
            (Contents::Array { items, .. }, Complete::Repeat(repeat)) => {
                push(items, Item::For(repeat), ledger)?
            }
            (Contents::Call(args), Complete::Value(value)) => push(args, value, ledger)?,
            _ => unreachable!("loop body belongs to an array"),
        }
        Ok(())
    }

    fn finish(self, end: usize) -> Complete {
        let kind = match self.contents {
            Contents::Record {
                tag: None, fields, ..
            } => Form::Record(fields),
            Contents::Record {
                tag: Some(tag),
                fields,
                ..
            } => Form::Tagged(tag, fields),
            Contents::Array {
                repeat: None,
                items,
            } => Form::Array(items),
            Contents::Array {
                repeat: Some((variable, range)),
                items,
            } => {
                return Complete::Repeat(Repeat {
                    variable,
                    range,
                    body: items,
                });
            }
            Contents::Call(args) => Form::Call(self.start, args),
        };
        Complete::Value(Value {
            kind,
            span: TextSpan::new(self.start.span.start, end),
        })
    }
}

impl Parser<'_, '_> {
    pub(super) fn value(&mut self, depth: usize) -> Result<Value, TextError> {
        let mut stack = Vec::new();
        let mut complete = self.begin_value(depth, &mut stack)?;
        while let Some(frame) = stack.last_mut() {
            let end = frame.end();
            if let Some(child) = complete.take() {
                frame.append(child, self.ledger)?;
                if self.take(end) {
                    complete = Some(stack.pop().expect("compound value").finish(self.last_end()));
                    continue;
                }
                frame.separator(self)?;
            }
            if self.take(end) {
                complete = Some(stack.pop().expect("compound value").finish(self.last_end()));
                continue;
            }
            let child_depth = frame.child_depth;
            if let Contents::Record { pending, .. } = &mut frame.contents {
                *pending = Some(Key::Token(self.name()?));
                self.expect(Kind::Colon, "expected `:` after field name")?;
            } else if matches!(frame.contents, Contents::Array { .. }) && self.loop_clause() {
                let (variable, range) = self.loop_header()?;
                self.depth(child_depth + 1)?;
                push(
                    &mut stack,
                    Frame {
                        start: variable,
                        child_depth: child_depth + 1,
                        contents: Contents::Array {
                            repeat: Some((variable, range)),
                            items: Vec::new(),
                        },
                    },
                    self.ledger,
                )?;
                continue;
            }
            complete = self.begin_value(child_depth, &mut stack)?;
        }
        let bytes = product(stack.capacity(), size_of::<Frame>())?;
        drop(stack);
        self.ledger.release_memory(bytes);
        let Some(Complete::Value(value)) = complete else {
            unreachable!("parsed value")
        };
        Ok(value)
    }

    fn begin_value(
        &mut self,
        depth: usize,
        stack: &mut Vec<Frame>,
    ) -> Result<Option<Complete>, TextError> {
        self.depth(depth)?;
        let start = self.next();
        let record = |tag| Contents::Record {
            tag,
            fields: Vec::new(),
            pending: None,
        };
        let compound = match start.kind {
            Kind::OpenBrace => Some(record(None)),
            Kind::OpenBracket => {
                self.depth(depth + 1)?;
                Some(Contents::Array {
                    repeat: None,
                    items: Vec::new(),
                })
            }
            Kind::Ident if !self.value_keyword(start) && self.take(Kind::OpenBrace) => {
                Some(record(Some(start)))
            }
            Kind::Ident if !self.value_keyword(start) && self.take(Kind::OpenParen) => {
                Some(Contents::Call(Vec::new()))
            }
            _ => None,
        };
        if let Some(contents) = compound {
            push(
                stack,
                Frame {
                    start,
                    child_depth: depth + 1,
                    contents,
                },
                self.ledger,
            )?;
            return Ok(None);
        }
        let kind = match start.kind {
            Kind::Ident | Kind::String => Form::Scalar(start),
            Kind::Number => Form::Number {
                token: start,
                negative: false,
            },
            Kind::Minus => Form::Number {
                token: self.expect(Kind::Number, "expected a number after `-`")?,
                negative: true,
            },
            Kind::Mark if self.take(Kind::OpenParen) => Form::Expr(self.expression(depth)?),
            Kind::Mark => Form::Param(self.name()?),
            _ => return Err(TextError::invalid(start.span, "expected a BZI value")),
        };
        Ok(Some(Complete::Value(Value {
            kind,
            span: TextSpan::new(start.span.start, self.last_end()),
        })))
    }

    fn last_end(&self) -> usize {
        self.tokens[self.cursor - 1].span.end
    }
}
