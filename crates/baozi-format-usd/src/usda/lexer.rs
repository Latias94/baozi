use std::borrow::Cow;
use std::cell::RefCell;
use std::str;

use baozi_core::ProgressCounter;
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits, SourceLocation};

use super::{MAX_IDENTIFIER_BYTES, MAX_NESTING};
use crate::ParseProgress;

const BLOCK: usize = 4096;
const TEXT: &str = "USDA decoded text";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Word,
    Number,
    String(usize),
    Asset(usize),
    Path,
    Punct(u8),
    End,
}

#[derive(Clone, Copy)]
pub(super) struct Token {
    pub(super) kind: Kind,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) line_break: bool,
    escaped: bool,
}

impl Token {
    pub(super) fn len(self) -> usize {
        self.end - self.start
    }

    pub(super) fn invalid(self, message: &'static str) -> ImportError {
        error(message, self.start, self.end)
    }
}

#[derive(Clone)]
pub(super) struct Lexer<'a, 'b, 'ctx> {
    bytes: &'a [u8],
    at: usize,
    next_poll: usize,
    budget: &'b DecodeBudget,
    ctx: &'b ImportContext<'ctx>,
    progress: &'b RefCell<ProgressCounter>,
    report: &'b ParseProgress<'b>,
}

impl<'a, 'b, 'ctx> Lexer<'a, 'b, 'ctx> {
    pub(super) fn new(
        bytes: &'a [u8],
        budget: &'b DecodeBudget,
        ctx: &'b ImportContext<'ctx>,
        progress: &'b RefCell<ProgressCounter>,
        report: &'b ParseProgress<'b>,
    ) -> Result<Self, ImportError> {
        let mut lexer = Self {
            bytes,
            at: 0,
            next_poll: 0,
            budget,
            ctx,
            progress,
            report,
        };
        lexer.header()?;
        validate_utf8(bytes, ctx)?;
        Ok(lexer)
    }

    fn header(&mut self) -> Result<(), ImportError> {
        self.ctx.check_cancelled()?;
        let bom = b"\xef\xbb\xbf";
        if self.bytes.starts_with(bom) {
            self.at = bom.len();
        }
        let start = self.at;
        let end = self.bytes.len().min(start + 9);
        let bad_header = || error("expected a USDA 1.0 layer header", start, end);
        if !self.rest().starts_with(b"#usda ") {
            return Err(bad_header());
        }
        self.at += 6;
        self.eat_while(|byte| byte == b' ')?;
        if !self.rest().starts_with(b"1.0") {
            return Err(bad_header());
        }
        self.at += 3;
        if self.byte().is_some_and(|byte| !is_space(byte)) {
            return Err(bad_header());
        }
        self.eat_while(|byte| !is_newline(byte))
    }

    pub(super) fn next(&mut self) -> Result<Token, ImportError> {
        let line_break = self.skip_trivia()?;
        let start = self.at;
        let mut escaped = false;
        let kind = match self.byte() {
            None => Kind::End,
            Some(quote @ (b'"' | b'\'')) => {
                let (width, needs_decode) = self.quoted_string(quote)?;
                escaped = needs_decode;
                Kind::String(width)
            }
            Some(b'@') => {
                let (width, needs_decode) = self.asset()?;
                escaped = needs_decode;
                Kind::Asset(width)
            }
            Some(b'<') => {
                self.path()?;
                Kind::Path
            }
            Some(b'+' | b'-' | b'0'..=b'9') => {
                self.number()?;
                Kind::Number
            }
            Some(b'.') if self.rest().get(1).is_some_and(u8::is_ascii_digit) => {
                self.number()?;
                Kind::Number
            }
            Some(byte) if word_start(byte) => {
                self.word()?;
                Kind::Word
            }
            Some(
                byte @ (b'(' | b')' | b'[' | b']' | b'{' | b'}' | b':' | b';' | b',' | b'.' | b'='),
            ) => {
                self.advance(1)?;
                Kind::Punct(byte)
            }
            Some(_) => {
                return Err(error(
                    "unexpected character in USDA layer",
                    start,
                    start + 1,
                ));
            }
        };
        Ok(Token {
            kind,
            start,
            end: self.at,
            line_break,
            escaped,
        })
    }

    pub(super) fn raw(&self, token: Token) -> &'a [u8] {
        let bytes = &self.bytes[token.start..token.end];
        // The integer range check uses the unsigned spelling for positive values.
        // Keep the sign in the token span for diagnostics.
        if token.kind == Kind::Number {
            bytes.strip_prefix(b"+").unwrap_or(bytes)
        } else {
            bytes
        }
    }

    pub(super) fn subrange(&self, start: usize, end: usize) -> Self {
        Self {
            bytes: &self.bytes[..end],
            at: start,
            next_poll: start,
            ..*self
        }
    }

    pub(super) fn text(&self, token: Token) -> Result<Cow<'a, str>, ImportError> {
        let (width, escape) = match token.kind {
            Kind::String(width) => (width, Escape::String),
            Kind::Asset(width) => (width, Escape::Asset),
            Kind::Path => (1, Escape::Asset),
            _ => (0, Escape::Asset),
        };
        let bytes = &self.bytes[token.start + width..token.end - width];
        if !token.escaped && bytes.len() <= BLOCK {
            return str::from_utf8(bytes)
                .map(Cow::Borrowed)
                .map_err(|_| token.invalid("invalid UTF-8 in USDA token"));
        }

        let mut value = allocate_text(bytes.len(), self.budget)?;
        let mut at = 0;
        let mut next_poll = 0;
        while at < bytes.len() {
            if at >= next_poll {
                self.ctx.check_cancelled()?;
                next_poll = at.saturating_add(BLOCK);
            }
            let mut end = utf8_boundary(bytes, at.saturating_add(BLOCK).min(bytes.len()));
            if token.escaped {
                let slash = bytes[at..end].iter().position(|&byte| byte == b'\\');
                if slash == Some(0) {
                    match escape {
                        Escape::String => {
                            string_escape(bytes, &mut at, &mut value).ok_or_else(|| {
                                token.invalid("invalid UTF-8 or escape in USDA string")
                            })?
                        }
                        Escape::Asset if bytes[at..].starts_with(b"\\@@@") => {
                            value.push_str("@@@");
                            at += 4;
                        }
                        Escape::Asset => {
                            value.push('\\');
                            at += 1;
                        }
                    }
                    continue;
                }
                if let Some(slash) = slash {
                    end = at + slash;
                }
            }
            value.push_str(
                str::from_utf8(&bytes[at..end])
                    .map_err(|_| token.invalid("invalid UTF-8 in USDA token"))?,
            );
            at = end;
        }
        Ok(Cow::Owned(value))
    }

    pub(super) fn joined(
        &self,
        start: Token,
        end: Token,
        length: usize,
    ) -> Result<Cow<'a, str>, ImportError> {
        if end.end - start.start == length {
            return self.text(Token {
                end: end.end,
                ..start
            });
        }

        // The parser has already checked these word and punctuation tokens. Walk the
        // span again to remove the intervening whitespace and comments.
        let mut lexer = self.subrange(start.start, end.end);
        let mut name = allocate_text(length, self.budget)?;
        loop {
            let token = lexer.next()?;
            if token.kind == Kind::End {
                return Ok(Cow::Owned(name));
            }
            let part = str::from_utf8(lexer.raw(token))
                .map_err(|_| token.invalid("invalid UTF-8 in USDA name"))?;
            name.push_str(part);
        }
    }

    fn quoted_string(&mut self, quote: u8) -> Result<(usize, bool), ImportError> {
        let start = self.at;
        let marker = [quote; 3];
        let width = if self.rest().starts_with(&marker) {
            3
        } else {
            1
        };
        self.advance(width)?;
        let mut escaped = false;
        while let Some(byte) = self.byte() {
            if self.rest().starts_with(&marker[..width]) {
                self.advance(width)?;
                return Ok((width, escaped));
            }
            if width == 1 && is_newline(byte) {
                break;
            }
            if byte == b'\\' {
                escaped = true;
                if self
                    .rest()
                    .get(1)
                    .is_some_and(|&next| next == b'\\' || next == quote)
                {
                    self.advance(2)?;
                    continue;
                }
            }
            self.advance(1)?;
        }
        Err(error("unterminated USDA string", start, self.at))
    }

    fn asset(&mut self) -> Result<(usize, bool), ImportError> {
        let start = self.at;
        let width = if self.rest().starts_with(b"@@@") {
            3
        } else {
            1
        };
        self.advance(width)?;
        let mut escaped = false;
        while let Some(byte) = self.byte() {
            if width == 3 && self.rest().starts_with(b"\\@@@") {
                escaped = true;
                self.advance(4)?;
            } else if self.rest().starts_with(&b"@@@"[..width]) {
                self.advance(width)?;
                if width == 3 {
                    for _ in 0..2 {
                        if self.byte() == Some(b'@') {
                            self.advance(1)?;
                        }
                    }
                }
                return Ok((width, escaped));
            } else if byte.is_ascii_control()
                || (byte == 0xc2 && matches!(self.rest().get(1), Some(0x80..=0x9f)))
            {
                return Err(error(
                    "control character in USDA asset path",
                    self.at,
                    self.at + 1,
                ));
            } else {
                self.advance(1)?;
            }
        }
        Err(error("unterminated USDA asset path", start, self.at))
    }

    fn path(&mut self) -> Result<(), ImportError> {
        let start = self.at;
        self.advance(1)?;
        // SdfPaths may contain variant selections and bracketed relationship targets.
        let mut closing = [0; MAX_NESTING];
        let mut depth = 0;
        while let Some(byte) = self.byte() {
            match byte {
                b'>' if depth == 0 => return self.advance(1),
                b'{' | b'[' => {
                    ImportLimits::check_count("USDA path nesting", depth + 1, MAX_NESTING)?;
                    closing[depth] = if byte == b'{' { b'}' } else { b']' };
                    depth += 1;
                }
                b'}' | b']' if depth != 0 && closing[depth - 1] == byte => depth -= 1,
                b' ' | b'\t' | b'=' | b'|' if depth != 0 && closing[depth - 1] == b'}' => {}
                b'.'
                | b'/'
                | b':'
                | b'-'
                | b'_'
                | b'A'..=b'Z'
                | b'a'..=b'z'
                | b'0'..=b'9'
                | 0x80..=0xff => {}
                _ => {
                    return Err(error(
                        "invalid character or delimiter in USDA path",
                        self.at,
                        self.at + 1,
                    ));
                }
            }
            self.advance(1)?;
        }
        Err(error("unterminated USDA path", start, self.at))
    }

    fn word(&mut self) -> Result<(), ImportError> {
        let start = self.at;
        loop {
            self.eat_while(|byte| word_start(byte) || byte.is_ascii_digit())?;
            let width = if self.rest().starts_with(b"::") { 2 } else { 1 };
            if self.byte() != Some(b':') || !self.rest().get(width).copied().is_some_and(word_start)
            {
                break;
            }
            self.advance(width)?;
        }
        ImportLimits::check_count(
            "USDA identifier bytes",
            self.at - start,
            MAX_IDENTIFIER_BYTES,
        )
    }

    fn number(&mut self) -> Result<(), ImportError> {
        let start = self.at;
        if matches!(self.byte(), Some(b'+' | b'-')) {
            self.advance(1)?;
            if matches!(self.rest().get(..3), Some(b"inf" | b"nan")) {
                return self.advance(3);
            }
        }
        let integer = self.at;
        self.eat_while(|byte| byte.is_ascii_digit())?;
        let mut has_digits = self.at != integer;
        if self.byte() == Some(b'.') {
            self.advance(1)?;
            let fraction = self.at;
            self.eat_while(|byte| byte.is_ascii_digit())?;
            has_digits |= self.at != fraction;
        }
        if !has_digits {
            return Err(error("invalid USDA number", start, self.at));
        }
        if matches!(self.byte(), Some(b'e' | b'E')) {
            self.advance(1)?;
            if matches!(self.byte(), Some(b'+' | b'-')) {
                self.advance(1)?;
            }
            let exponent = self.at;
            self.eat_while(|byte| byte.is_ascii_digit())?;
            if self.at == exponent {
                return Err(error("missing USDA exponent digits", start, self.at));
            }
        }
        ImportLimits::check_count("USDA numeric literal bytes", self.at - start, BLOCK)
    }

    fn skip_trivia(&mut self) -> Result<bool, ImportError> {
        let mut line_break = false;
        loop {
            if let Some(byte) = self.byte().filter(|&byte| is_space(byte)) {
                line_break |= is_newline(byte);
                self.advance(1)?;
            } else if self.byte() == Some(b'#') || self.rest().starts_with(b"//") {
                self.eat_while(|byte| !is_newline(byte))?;
            } else if self.rest().starts_with(b"/*") {
                let start = self.at;
                self.advance(2)?;
                while !self.rest().starts_with(b"*/") {
                    if self.byte().is_none() {
                        return Err(error("unterminated USDA block comment", start, self.at));
                    }
                    self.advance(1)?;
                }
                self.advance(2)?;
            } else {
                return Ok(line_break);
            }
        }
    }

    fn eat_while(&mut self, predicate: impl Fn(u8) -> bool) -> Result<(), ImportError> {
        while self.byte().is_some_and(&predicate) {
            self.advance(1)?;
        }
        Ok(())
    }

    fn advance(&mut self, count: usize) -> Result<(), ImportError> {
        self.at += count;
        if self.at >= self.next_poll {
            self.ctx.check_cancelled()?;
            self.next_poll = self.at.saturating_add(BLOCK);
            let fraction = self.progress.borrow_mut().advance(self.at as u64);
            if let Some(fraction) = fraction.filter(|&fraction| fraction < 1.0) {
                (self.report)(fraction)?;
            }
        }
        Ok(())
    }

    fn rest(&self) -> &'a [u8] {
        &self.bytes[self.at..]
    }

    fn byte(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }
}

fn allocate_text(length: usize, budget: &DecodeBudget) -> Result<String, ImportError> {
    // Converting an empty vector preserves its charged capacity without validating a payload.
    Ok(String::from_utf8(budget.array(length, TEXT)?).expect("empty UTF-8 buffer"))
}

fn validate_utf8(bytes: &[u8], ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    let mut at = 0;
    while at < bytes.len() {
        ctx.check_cancelled()?;
        let end = at.saturating_add(BLOCK).min(bytes.len());
        match str::from_utf8(&bytes[at..end]) {
            Ok(_) => at = end,
            Err(bad) => {
                at += bad.valid_up_to();
                if bad.error_len().is_some() || end == bytes.len() {
                    return Err(error(
                        "USDA layer is not UTF-8",
                        at,
                        bad.error_len().map_or(end, |len| at + len),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn utf8_boundary(bytes: &[u8], mut end: usize) -> usize {
    while bytes.get(end).is_some_and(|byte| byte & 0xc0 == 0x80) {
        end -= 1;
    }
    end
}

enum Escape {
    String,
    Asset,
}

fn string_escape(bytes: &[u8], at: &mut usize, output: &mut String) -> Option<()> {
    // An unrecognized escape drops the backslash and leaves the next character unchanged.
    if *bytes.get(*at + 1)? >= 0x80 {
        *at += 1;
        return Some(());
    }
    let first = escape_byte(bytes, at)?;
    if first.is_ascii() {
        output.push(char::from(first));
        return Some(());
    }
    let width = match first {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    let mut utf8 = [first; 4];
    for byte in &mut utf8[1..width] {
        *byte = escape_byte(bytes, at)?;
    }
    output.push_str(str::from_utf8(&utf8[..width]).ok()?);
    Some(())
}

fn escape_byte(bytes: &[u8], at: &mut usize) -> Option<u8> {
    if bytes.get(*at) != Some(&b'\\') {
        return None;
    }
    let byte = *bytes.get(*at + 1)?;
    *at += 2;
    Some(match byte {
        b'a' => 7,
        b'b' => 8,
        b'f' => 12,
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        b'v' => 11,
        b'x' => {
            let mut decoded = 0;
            for _ in 0..2 {
                let Some(digit) = bytes
                    .get(*at)
                    .and_then(|&byte| char::from(byte).to_digit(16))
                else {
                    break;
                };
                decoded = decoded * 16 + digit as u8;
                *at += 1;
            }
            decoded
        }
        b'0'..=b'7' => {
            let mut decoded = byte - b'0';
            for _ in 0..2 {
                let Some(&digit @ b'0'..=b'7') = bytes.get(*at) else {
                    break;
                };
                decoded = decoded.wrapping_mul(8).wrapping_add(digit - b'0');
                *at += 1;
            }
            decoded
        }
        _ => byte,
    })
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

fn is_newline(byte: u8) -> bool {
    matches!(byte, b'\r' | b'\n')
}

fn word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn error(message: &'static str, start: usize, end: usize) -> ImportError {
    ImportError::invalid_at(
        message,
        SourceLocation::default().with_byte_span(start..end),
    )
}
