use crate::budget::ModelLedger;

use super::{TextError, TextParseBudget, TextSpan, check_limit, push};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Ident,
    String,
    Number,
    Mark,
    OpenBrace,
    CloseBrace,
    OpenBracket,
    CloseBracket,
    OpenParen,
    CloseParen,
    Colon,
    Comma,
    Equal,
    Pipe,
    Range,
    Plus,
    Minus,
    Star,
    Slash,
    Eof,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Token {
    pub(super) kind: Kind,
    pub(super) span: TextSpan,
}

impl Token {
    pub(super) fn text(self, source: &str) -> &str {
        &source[self.span.start..self.span.end]
    }
}

pub(super) fn lex(
    source: &str,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
) -> Result<Vec<Token>, TextError> {
    let mut lexer = Lexer {
        source,
        offset: if source.starts_with('\u{feff}') { 3 } else { 0 },
    };
    let mut tokens = Vec::new();
    loop {
        let token = lexer.token()?;
        if token.kind != Kind::Eof {
            check_limit(tokens.len() + 1, limits.max_tokens, "text tokens")
                .map_err(|error| TextError::at(error, token.span))?;
            ledger.charge_work(1)?;
        }
        push(&mut tokens, token, ledger)?;
        if token.kind == Kind::Eof {
            return Ok(tokens);
        }
    }
}

struct Lexer<'a> {
    source: &'a str,
    offset: usize,
}

impl Lexer<'_> {
    fn bytes(&self) -> &[u8] {
        self.source.as_bytes()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes().get(self.offset).copied()
    }

    fn starts_with(&self, prefix: &[u8]) -> bool {
        self.bytes()[self.offset..].starts_with(prefix)
    }

    fn trivia(&mut self) {
        loop {
            while self.peek().is_some_and(|byte| byte.is_ascii_whitespace()) {
                self.offset += 1;
            }
            if self.peek() != Some(b'#') && !self.starts_with(b"//") {
                break;
            }
            while self
                .peek()
                .is_some_and(|byte| !matches!(byte, b'\r' | b'\n'))
            {
                self.offset += 1;
            }
        }
    }

    fn token(&mut self) -> Result<Token, TextError> {
        self.trivia();
        let start = self.offset;
        let Some(byte) = self.peek() else {
            return Ok(Token {
                kind: Kind::Eof,
                span: TextSpan::new(start, start),
            });
        };
        self.offset += 1;
        let kind = match byte {
            b'{' => Kind::OpenBrace,
            b'}' => Kind::CloseBrace,
            b'[' => Kind::OpenBracket,
            b']' => Kind::CloseBracket,
            b'(' => Kind::OpenParen,
            b')' => Kind::CloseParen,
            b':' => Kind::Colon,
            b',' => Kind::Comma,
            b'=' => Kind::Equal,
            b'|' => Kind::Pipe,
            b'$' => Kind::Mark,
            b'+' => Kind::Plus,
            b'-' => Kind::Minus,
            b'*' => Kind::Star,
            b'/' => Kind::Slash,
            b'.' if self.peek() == Some(b'.') => {
                self.offset += 1;
                Kind::Range
            }
            b'0'..=b'9' | b'.' => {
                self.offset = start;
                self.number()?;
                Kind::Number
            }
            b'"' => {
                self.string(start)?;
                Kind::String
            }
            _ if ident_start(byte) => {
                self.identifier();
                Kind::Ident
            }
            _ => {
                let end = start
                    + self.source[start..]
                        .chars()
                        .next()
                        .expect("character")
                        .len_utf8();
                return Err(TextError::invalid(
                    TextSpan::new(start, end),
                    "unexpected text character",
                ));
            }
        };
        Ok(Token {
            kind,
            span: TextSpan::new(start, self.offset),
        })
    }

    fn number(&mut self) -> Result<(), TextError> {
        let start = self.offset;
        self.digits();
        if self.peek() == Some(b'.') && !self.starts_with(b"..") {
            self.offset += 1;
            let digits = self.offset;
            self.digits();
            if digits == self.offset && start == digits - 1 {
                return Err(TextError::invalid(
                    TextSpan::new(start, self.offset),
                    "expected decimal digits",
                ));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.offset += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.offset += 1;
            }
            let digits = self.offset;
            self.digits();
            if digits == self.offset {
                return Err(TextError::invalid(
                    TextSpan::new(start, self.offset),
                    "expected exponent digits",
                ));
            }
        }
        while self.peek().is_some_and(|byte| byte.is_ascii_alphabetic()) {
            self.offset += 1;
        }
        Ok(())
    }

    fn digits(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.offset += 1;
        }
    }

    fn string(&mut self, start: usize) -> Result<(), TextError> {
        let mut escaped = false;
        while let Some(byte) = self.peek() {
            self.offset += 1;
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                let raw = &self.source[start..self.offset];
                return serde_json::from_str::<&serde_json::value::RawValue>(raw)
                    .map(|_| ())
                    .map_err(|error| {
                        TextError::invalid(TextSpan::new(start, self.offset), error.to_string())
                    });
            }
        }
        Err(TextError::invalid(
            TextSpan::new(start, self.offset),
            "unterminated quoted string",
        ))
    }

    fn identifier(&mut self) {
        loop {
            if self.peek().is_some_and(ident_continue) {
                self.offset += 1;
            } else if self.peek() == Some(b'.')
                && self
                    .bytes()
                    .get(self.offset + 1)
                    .is_some_and(|b| ident_start(*b))
            {
                self.offset += 2;
            } else if self.peek() == Some(b'{') && self.braced_identifier() {
                continue;
            } else {
                break;
            }
        }
    }

    // Braces adjoining a name form interpolation when they delimit an identifier.
    // A doubled pair can also keep literal braces inside an unquoted name.
    fn braced_identifier(&mut self) -> bool {
        let tail = &self.bytes()[self.offset + 1..];
        let doubled = tail.first() == Some(&b'{');
        let content = if doubled { &tail[1..] } else { tail };
        if !content.first().is_some_and(|byte| ident_start(*byte)) {
            return false;
        }
        let length = content
            .iter()
            .take_while(|&&byte| ident_continue(byte))
            .count();
        let close: &[u8] = if doubled { b"}}" } else { b"}" };
        if !content[length..].starts_with(close) {
            return false;
        }
        self.offset += length + 2 * close.len();
        true
    }
}

pub(super) fn ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

pub(super) fn ident_continue(byte: u8) -> bool {
    ident_start(byte) || byte.is_ascii_digit()
}

pub(super) fn plain_ident(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes.next().is_some_and(ident_start) && bytes.all(ident_continue)
}

pub(super) fn is_keyword(text: &str) -> bool {
    matches!(
        text,
        "true"
            | "false"
            | "null"
            | "bzi"
            | "name"
            | "param"
            | "params"
            | "override"
            | "material"
            | "texture"
            | "skeleton"
            | "root"
            | "roots"
            | "animation"
            | "motion"
            | "for"
            | "in"
    )
}
