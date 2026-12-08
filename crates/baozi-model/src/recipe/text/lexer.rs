use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

use super::cst::{CstDocument, CstKind, CstToken, Trivia};
use super::{TextError, TextParseBudget, TextSpan, check_limit, push};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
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
    Semicolon,
    Equal,
    EqualEqual,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Amp,
    AndAnd,
    OrOr,
    Bang,
    Pipe,
    Range,
    RangeInclusive,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    Arrow,
    Dot,
    Newline,
    Invalid,
    Eof,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) kind: Kind,
    pub(crate) span: TextSpan,
}

impl Token {
    pub(crate) fn text(self, source: &str) -> &str {
        &source[self.span.start..self.span.end]
    }
}

pub(super) fn lex(
    source: &str,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    control: CsgControl<'_>,
    recover: bool,
) -> Result<CstDocument, TextError> {
    control.check()?;
    check_limit(
        source.len(),
        limits
            .max_source_bytes
            .min(ledger.budget().max_recipe_bytes),
        "BZI source bytes",
    )?;
    let bom = if source.starts_with('\u{feff}') { 3 } else { 0 };
    let mut scanner = Lexer {
        source,
        offset: bom,
        control,
    };
    let header_end = scanner
        .header()
        .map_err(|error| error.with_source(source))?;
    scanner.offset = bom;
    let mut document = CstDocument {
        token_count: 0,
        tokens: Vec::new(),
        lossless: Vec::new(),
        statements: Vec::new(),
        statement_tokens: Vec::new(),
        errors: Vec::new(),
        overrides: Vec::new(),
        frozen: Vec::new(),
        line_offsets: Vec::new(),
        continuation_offsets: Vec::new(),
    };
    push(&mut document.line_offsets, 0, ledger)?;
    if bom != 0 {
        push(
            &mut document.lossless,
            CstToken {
                kind: CstKind::Trivia(Trivia::Bom),
                span: TextSpan::new(0, bom),
            },
            ledger,
        )?;
    }
    let mut syntax = 0;
    let mut name_end = 0;
    while scanner.offset < source.len() {
        control.check()?;
        let start = scanner.offset;
        let kind = if let Some(trivia) = scanner.trivia()? {
            CstKind::Trivia(trivia)
        } else {
            let kind = if start < header_end && scanner.peek() == Some(b'1') {
                scanner.offset += 1;
                Kind::Number
            } else {
                match scanner.token(start < name_end) {
                    Ok(kind) => kind,
                    Err(error) if recover && error.error.kind == ModelErrorKind::InvalidRecipe => {
                        ledger.charge_memory(
                            std::mem::size_of::<ModelError>() + error.error.message.len(),
                        )?;
                        push(&mut document.errors, error, ledger)?;
                        Kind::Invalid
                    }
                    Err(error) => return Err(error),
                }
            };
            CstKind::Syntax(kind)
        };
        let span = TextSpan::new(start, scanner.offset);
        match kind {
            CstKind::Syntax(kind) => {
                if start >= name_end {
                    syntax += 1;
                    check_limit(syntax, limits.max_tokens, "text tokens")
                        .map_err(|error| TextError::at(error, span))?;
                    if kind == Kind::Ident && scanner.peek() == Some(b'{') {
                        name_end = scanner.interpolated_name_end()?;
                    }
                }
                push(&mut document.tokens, Token { kind, span }, ledger)?;
            }
            CstKind::Trivia(Trivia::Newline) => {
                push(&mut document.line_offsets, span.end, ledger)?;
                push(
                    &mut document.tokens,
                    Token {
                        kind: Kind::Newline,
                        span,
                    },
                    ledger,
                )?;
            }
            CstKind::Trivia(_) => {}
        }
        if matches!(
            kind,
            CstKind::Syntax(Kind::String | Kind::Invalid)
                | CstKind::Trivia(Trivia::HashComment | Trivia::SlashComment)
        ) {
            for (relative, byte) in source.as_bytes()[span.start..span.end].iter().enumerate() {
                if relative.is_multiple_of(4096) {
                    control.check()?;
                }
                if byte & 0xc0 == 0x80 {
                    push(
                        &mut document.continuation_offsets,
                        span.start + relative,
                        ledger,
                    )?;
                }
            }
        }
        ledger.charge_work(1)?;
        push(&mut document.lossless, CstToken { kind, span }, ledger)?;
    }
    push(
        &mut document.tokens,
        Token {
            kind: Kind::Eof,
            span: TextSpan::new(source.len(), source.len()),
        },
        ledger,
    )?;
    document.token_count = syntax;
    Ok(document)
}

struct Lexer<'source, 'control> {
    source: &'source str,
    offset: usize,
    control: CsgControl<'control>,
}

impl Lexer<'_, '_> {
    fn bytes(&self) -> &[u8] {
        self.source.as_bytes()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes().get(self.offset).copied()
    }

    fn starts_with(&self, prefix: &[u8]) -> bool {
        self.bytes()[self.offset..].starts_with(prefix)
    }

    fn scan(&mut self, predicate: impl Fn(u8) -> bool) -> Result<(), TextError> {
        while self.peek().is_some_and(&predicate) {
            self.advance()?;
        }
        Ok(())
    }

    fn advance(&mut self) -> Result<(), TextError> {
        self.offset += 1;
        if self.offset.is_multiple_of(4096) {
            self.control.check()?;
        }
        Ok(())
    }

    fn skip_header_trivia(&mut self) -> Result<(), TextError> {
        while self.trivia()?.is_some() {}
        Ok(())
    }

    fn header(&mut self) -> Result<usize, TextError> {
        self.skip_header_trivia()?;
        let start = self.offset;
        if !self.starts_with(b"bzi")
            || !self.bytes().get(start + 3..).is_some_and(|rest| {
                rest.first()
                    .is_some_and(|&byte| byte.is_ascii_whitespace() || byte == b'\x0b')
                    || rest.starts_with(b"#")
                    || rest.starts_with(b"//")
            })
        {
            return Err(TextError::invalid(
                TextSpan::new(start, start),
                "expected a `bzi 1` header",
            ));
        }
        self.offset += 3;
        self.skip_header_trivia()?;
        let start = self.offset;
        self.scan(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_'))?;
        let span = TextSpan::new(start, self.offset);
        match &self.source[start..self.offset] {
            "1" => Ok(self.offset),
            "" => Err(TextError::invalid(span, "expected BZI version 1")),
            _ => Err(TextError::at(
                ModelError::new(
                    ModelErrorKind::UnsupportedSchemaVersion,
                    "supported BZI text version is 1",
                ),
                span,
            )),
        }
    }

    fn trivia(&mut self) -> Result<Option<Trivia>, TextError> {
        let trivia = match self.peek() {
            Some(b'\n' | b'\r') => {
                self.offset += if self.starts_with(b"\r\n") { 2 } else { 1 };
                Trivia::Newline
            }
            Some(byte) if horizontal(byte) => {
                self.scan(horizontal)?;
                Trivia::Whitespace
            }
            Some(b'#') => {
                self.scan(|byte| !matches!(byte, b'\r' | b'\n'))?;
                Trivia::HashComment
            }
            Some(b'/') if self.starts_with(b"//") => {
                self.scan(|byte| !matches!(byte, b'\r' | b'\n'))?;
                Trivia::SlashComment
            }
            _ => return Ok(None),
        };
        Ok(Some(trivia))
    }

    fn token(&mut self, in_interpolated_name: bool) -> Result<Kind, TextError> {
        let start = self.offset;
        let byte = self.bytes()[start];
        self.offset += 1;
        Ok(match byte {
            b'{' => Kind::OpenBrace,
            b'}' => Kind::CloseBrace,
            b'[' => Kind::OpenBracket,
            b']' => Kind::CloseBracket,
            b'(' => Kind::OpenParen,
            b')' => Kind::CloseParen,
            b':' => Kind::Colon,
            b',' => Kind::Comma,
            b';' => Kind::Semicolon,
            b'=' => self.pair(b'=', Kind::EqualEqual, Kind::Equal),
            b'!' => self.pair(b'=', Kind::NotEqual, Kind::Bang),
            b'<' => self.pair(b'=', Kind::LessEqual, Kind::Less),
            b'>' => self.pair(b'=', Kind::GreaterEqual, Kind::Greater),
            b'|' => self.pair(b'|', Kind::OrOr, Kind::Pipe),
            b'&' => self.pair(b'&', Kind::AndAnd, Kind::Amp),
            b'$' => Kind::Mark,
            b'+' => Kind::Plus,
            b'-' => self.pair(b'>', Kind::Arrow, Kind::Minus),
            b'*' => Kind::Star,
            b'/' => Kind::Slash,
            b'%' => Kind::Percent,
            b'^' => Kind::Caret,
            b'.' if self.peek() == Some(b'.') => {
                self.offset += 1;
                self.pair(b'=', Kind::RangeInclusive, Kind::Range)
            }
            b'.' if self.peek().is_some_and(ident_start) => Kind::Dot,
            b'0'..=b'9' if in_interpolated_name => {
                self.scan(ident_continue)?;
                Kind::Ident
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
                self.identifier()?;
                Kind::Ident
            }
            _ => {
                self.offset = start + self.source[start..].chars().next().unwrap().len_utf8();
                return Err(self.invalid(start, "unexpected text character"));
            }
        })
    }

    fn pair(&mut self, second: u8, paired: Kind, single: Kind) -> Kind {
        if self.peek() == Some(second) {
            self.offset += 1;
            paired
        } else {
            single
        }
    }

    fn number(&mut self) -> Result<(), TextError> {
        let start = self.offset;
        self.scan(digit)?;
        if self.peek() == Some(b'.') && !self.starts_with(b"..") {
            self.offset += 1;
            let digits = self.offset;
            self.scan(digit)?;
            if digits == self.offset && start == digits - 1 {
                return Err(self.invalid(start, "expected decimal digits"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let exponent = self.offset + 1;
            let sign = matches!(self.bytes().get(exponent), Some(b'+' | b'-'));
            if self
                .bytes()
                .get(exponent + usize::from(sign))
                .copied()
                .is_some_and(digit)
            {
                self.offset = exponent + usize::from(sign);
                self.scan(digit)?;
            }
        }
        // Only a known suffix can absorb whitespace or an operator.
        let digits_end = self.offset;
        self.scan(horizontal)?;
        if let Some(len) = super::units::suffix_prefix(&self.source[self.offset..]) {
            self.offset += len;
            return Ok(());
        }
        self.offset = digits_end;
        self.scan(|byte| byte.is_ascii_alphabetic())
    }

    fn string(&mut self, start: usize) -> Result<(), TextError> {
        let mut escaped = false;
        while let Some(byte) = self.peek() {
            if matches!(byte, b'\r' | b'\n') {
                break;
            }
            self.advance()?;
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                let raw = &self.source[start..self.offset];
                return serde_json::from_str::<&serde_json::value::RawValue>(raw)
                    .map(|_| ())
                    .map_err(|_| self.invalid(start, "invalid quoted string"));
            }
        }
        Err(self.invalid(start, "unterminated quoted string"))
    }

    fn identifier(&mut self) -> Result<(), TextError> {
        self.scan(ident_continue)?;
        while self.peek() == Some(b'.')
            && self
                .bytes()
                .get(self.offset + 1)
                .copied()
                .is_some_and(ident_start)
        {
            self.advance()?;
            self.scan(ident_continue)?;
        }
        Ok(())
    }

    // M6 counts the full name once. Keep its lexical pieces for parsing and layout.
    fn interpolated_name_end(&self) -> Result<usize, TextError> {
        let mut look = Self { ..*self };
        while look.peek() == Some(b'{') {
            let start = look.offset;
            let close: &[u8] = if look.starts_with(b"{{") { b"}}" } else { b"}" };
            look.offset += close.len();
            if !look.peek().is_some_and(ident_start) {
                return Ok(start);
            }
            look.scan(ident_continue)?;
            if !look.starts_with(close) {
                return Ok(start);
            }
            look.offset += close.len();
            look.identifier()?;
        }
        Ok(look.offset)
    }

    fn invalid(&self, start: usize, message: &str) -> TextError {
        TextError::invalid(TextSpan::new(start, self.offset), message)
    }
}

fn digit(byte: u8) -> bool {
    byte.is_ascii_digit()
}

fn horizontal(byte: u8) -> bool {
    (byte.is_ascii_whitespace() || byte == b'\x0b') && !matches!(byte, b'\n' | b'\r')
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

pub(super) fn is_reserved(text: &str) -> bool {
    matches!(
        text,
        "use" | "import" | "pub" | "as" | "match" | "return" | "while" | "loop"
    )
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
