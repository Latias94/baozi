use std::borrow::Cow;

use baozi_core::ProgressCounter;
use baozi_import::util::number::{parse_f64, parse_i64};
use baozi_import::{ImageLoadPolicy, ImportContext, ImportError};

use crate::invalid;
use crate::tree::{Array, FbxNode, FbxProperty, Parsed, check_depth, check_version, push};

const BOM: &[u8] = b"\xef\xbb\xbf";
const HEADER: &str = "FBXHeaderExtension";
const PROBE_BYTES: usize = 4096;
const POLL_BYTES: usize = 4096;

pub(crate) fn matches_header(bytes: &[u8]) -> bool {
    let bytes = &bytes[..bytes.len().min(PROBE_BYTES)];
    let mut bytes = bytes.strip_prefix(BOM).unwrap_or(bytes).trim_ascii_start();
    while bytes.starts_with(b";") {
        let end = bytes
            .iter()
            .position(|&byte| is_line_break(byte))
            .unwrap_or(bytes.len());
        if comment_version(&bytes[..end]).is_some() {
            return true;
        }
        bytes = bytes[end..].trim_ascii_start();
    }
    bytes
        .strip_prefix(HEADER.as_bytes())
        .is_some_and(|tail| tail.trim_ascii_start().starts_with(b":"))
}

pub(crate) fn parse<'a>(
    bytes: &'a [u8],
    context: &ImportContext<'_>,
) -> Result<Parsed<'a>, ImportError> {
    context.report_progress("fbx-parse", Some(0.0))?;
    let bom_len = if bytes.starts_with(BOM) { BOM.len() } else { 0 };
    let source = std::str::from_utf8(bytes).map_err(|error| {
        invalid(format_args!(
            "invalid ASCII FBX text at byte {}",
            error.valid_up_to()
        ))
    })?;
    let mut parser = Parser {
        source,
        offset: bom_len,
        poll_at: bom_len,
        progress: ProgressCounter::new(bytes.len() as u64, 256 * 1024, 20),
        start: bom_len,
        token: Token::End,
        context,
    };
    let mut banner_version = None;
    parser.skip_trivia(|comment| {
        if banner_version.is_none() {
            banner_version = comment_version(comment.as_bytes());
        }
    })?;
    parser.advance()?;

    let mut declared_version = None;
    let mut nodes = Vec::new();
    while let Token::Name(name) = parser.token {
        let node = parser.node(name, 1, false)?;
        if name == HEADER {
            for declaration in node.children_named("FBXVersion") {
                let ([FbxProperty::Integer(version)], []) = (
                    declaration.properties.as_slice(),
                    declaration.children.as_slice(),
                ) else {
                    return Err(invalid("invalid FBXVersion declaration"));
                };
                let version = u32::try_from(*version)
                    .map_err(|_| invalid("invalid FBXVersion declaration"))?;
                check_version(version)?;
                if declared_version.replace(version).is_some() {
                    return Err(invalid("duplicate FBXVersion declaration"));
                }
            }
        }
        push(&mut nodes, node, context)?;
    }
    if parser.token != Token::End {
        return Err(parser.error("unexpected token at document root"));
    }
    context.check_cancelled()?;
    let version = declared_version
        .or(banner_version)
        .ok_or_else(|| invalid("missing FBXVersion declaration or version comment"))?;
    check_version(version)?;
    if nodes.is_empty() {
        return Err(invalid("empty ASCII document"));
    }
    context.report_progress("fbx-parse", Some(1.0))?;
    Ok(Parsed { version, nodes })
}

fn is_line_break(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r')
}

fn comment_version(comment: &[u8]) -> Option<u32> {
    let version = comment
        .strip_prefix(b";")?
        .trim_ascii_start()
        .strip_prefix(b"FBX")?;
    if !version.first()?.is_ascii_whitespace() {
        return None;
    }
    let [major, b'.', minor, b'.', patch, rest @ ..] = version.trim_ascii_start() else {
        return None;
    };
    if ![major, minor, patch].into_iter().all(u8::is_ascii_digit)
        || rest.first().is_some_and(|byte| !byte.is_ascii_whitespace())
    {
        return None;
    }
    Some(
        u32::from(major - b'0') * 1000
            + u32::from(minor - b'0') * 100
            + u32::from(patch - b'0') * 10,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Name(&'a str),
    Atom(&'a str),
    Quoted(&'a str),
    Open,
    Close,
    Comma,
    Star,
    End,
}

struct Parser<'a, 'context, 'io> {
    source: &'a str,
    offset: usize,
    poll_at: usize,
    progress: ProgressCounter,
    start: usize,
    token: Token<'a>,
    context: &'context ImportContext<'io>,
}

impl<'a> Parser<'a, '_, '_> {
    fn node(
        &mut self,
        name: &'a str,
        depth: usize,
        borrow_text: bool,
    ) -> Result<FbxNode<'a>, ImportError> {
        check_depth(depth, self.context)?;
        self.advance()?;
        let mut properties = Vec::new();
        // Writers can prefix embedded Content values with a comma.
        if self.token == Token::Comma {
            self.advance()?;
        }
        while let Some(property) = self.property(borrow_text)? {
            push(&mut properties, property, self.context)?;
            if self.token != Token::Comma {
                break;
            }
            self.advance()?;
        }

        let mut children = Vec::new();
        if self.token == Token::Open {
            self.advance()?;
            let skip_image = matches!(name, "Video" | "Texture")
                && self.context.image_load_policy() == ImageLoadPolicy::Skip;
            while let Token::Name(child) = self.token {
                let child = self.node(child, depth + 1, skip_image && child == "Content")?;
                push(&mut children, child, self.context)?;
            }
            self.expect(Token::Close, "expected closing brace for node")?;
        }
        Ok(FbxNode {
            name,
            properties,
            children,
        })
    }

    fn property(&mut self, borrow_text: bool) -> Result<Option<FbxProperty<'a>>, ImportError> {
        let property = match self.token {
            Token::Atom(word) => self.scalar(word)?,
            Token::Quoted(text) if borrow_text => FbxProperty::Text(Cow::Borrowed(text)),
            Token::Quoted(text) => FbxProperty::Text(self.text(text)?),
            Token::Star => return self.array().map(Some),
            _ => return Ok(None),
        };
        self.advance()?;
        Ok(Some(property))
    }

    fn scalar(&self, word: &'a str) -> Result<FbxProperty<'a>, ImportError> {
        match word {
            "T" | "Y" | "true" => Ok(FbxProperty::Bool(true)),
            "F" | "N" | "false" => Ok(FbxProperty::Bool(false)),
            _ if word.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.')) => {
                if word.contains(['.', 'e', 'E']) {
                    finite_real(word)
                        .map(FbxProperty::Real)
                        .ok_or_else(|| self.error("invalid ASCII real"))
                } else {
                    parse_i64(word)
                        .map(FbxProperty::Integer)
                        .map_err(|_| self.error("invalid ASCII integer"))
                }
            }
            _ if word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => {
                Ok(FbxProperty::Text(Cow::Borrowed(word)))
            }
            _ => Err(self.error("invalid ASCII property")),
        }
    }

    fn text(&self, text: &'a str) -> Result<Cow<'a, str>, ImportError> {
        let mut output = None;
        let mut copied = 0;
        let mut poll_at = 0;
        for (offset, _) in text.match_indices('&') {
            if offset >= poll_at {
                self.context.check_cancelled()?;
                poll_at = offset.saturating_add(POLL_BYTES);
            }
            let tail = &text[offset..];
            // FBX uses these entities in quoted values. Backslashes are literal.
            let Some((entity, replacement)) = [("&quot;", '"'), ("&cr;", '\r'), ("&lf;", '\n')]
                .into_iter()
                .find(|(entity, _)| tail.starts_with(entity))
            else {
                continue;
            };
            let decoded = match &mut output {
                Some(decoded) => decoded,
                None => {
                    const RESOURCE: &str = "FBX decoded string bytes";
                    let charge = self.context.reserve_bytes(RESOURCE, text.len() as u64)?;
                    let mut decoded = String::new();
                    decoded
                        .try_reserve_exact(text.len())
                        .map_err(|_| ImportError::allocation(RESOURCE, text.len()))?;
                    charge.commit();
                    output.insert(decoded)
                }
            };
            decoded.push_str(&text[copied..offset]);
            decoded.push(replacement);
            copied = offset + entity.len();
        }
        Ok(match output {
            Some(mut decoded) => {
                decoded.push_str(&text[copied..]);
                Cow::Owned(decoded)
            }
            None => Cow::Borrowed(text),
        })
    }

    fn array(&mut self) -> Result<FbxProperty<'a>, ImportError> {
        self.advance()?;
        let Token::Atom(declared) = self.token else {
            return Err(self.error("invalid ASCII array count"));
        };
        let count = declared
            .parse::<usize>()
            .map_err(|_| self.error("invalid ASCII array count"))?;
        self.advance()?;
        self.expect(Token::Open, "expected opening brace for ASCII array")?;
        if self.token != Token::Name("a") {
            return Err(self.error("expected a: in ASCII array"));
        }
        let start = self.offset;
        self.advance()?;
        let mut actual = 0;
        while self.token != Token::Close {
            let Token::Atom(value) = self.token else {
                return Err(self.error("invalid ASCII array value"));
            };
            if actual == count {
                return Err(self.error("ASCII array has more values than declared"));
            }
            if finite_real(value).is_none() {
                return Err(self.error("invalid ASCII array value"));
            }
            actual += 1;
            self.advance()?;
            if self.token == Token::Comma {
                self.advance()?;
            }
        }
        if actual != count {
            return Err(self.error("ASCII array has fewer values than declared"));
        }
        // Keep the original span for the typed decoder. Validation never allocates from `count`.
        let numbers = &self.source[start..self.start];
        self.advance()?;
        Ok(FbxProperty::Array(Array::Ascii { count, numbers }))
    }

    fn expect(&mut self, token: Token<'_>, message: &str) -> Result<(), ImportError> {
        if self.token != token {
            return Err(self.error(message));
        }
        self.advance()
    }

    fn advance(&mut self) -> Result<(), ImportError> {
        self.skip_trivia(|_| {})?;
        self.start = self.offset;
        let Some(first) = self.byte() else {
            self.token = Token::End;
            return Ok(());
        };
        let symbol = match first {
            b'{' => Some(Token::Open),
            b'}' => Some(Token::Close),
            b',' => Some(Token::Comma),
            b'*' => Some(Token::Star),
            _ => None,
        };
        self.token = if let Some(symbol) = symbol {
            self.offset += 1;
            symbol
        } else if first == b'"' {
            self.offset += 1;
            let text = self.scan(|byte| !matches!(byte, b'"' | 0))?;
            if self.byte() != Some(b'"') {
                return Err(self.error("unterminated ASCII string"));
            }
            self.offset += 1;
            self.name_or(text, Token::Quoted(text))?
        } else {
            let word = self.scan(|byte| {
                !byte.is_ascii_whitespace()
                    && !matches!(byte, b';' | b':' | b',' | b'{' | b'}' | b'*' | b'"' | 0)
            })?;
            if word.is_empty() {
                return Err(self.error("unexpected ASCII token"));
            }
            if first.is_ascii_alphabetic() || first == b'_' {
                self.name_or(word, Token::Atom(word))?
            } else {
                Token::Atom(word)
            }
        };
        Ok(())
    }

    fn name_or(&mut self, name: &'a str, other: Token<'a>) -> Result<Token<'a>, ImportError> {
        self.skip_trivia(|_| {})?;
        if self.byte() == Some(b':') {
            self.offset += 1;
            Ok(Token::Name(name))
        } else {
            Ok(other)
        }
    }

    fn skip_trivia(&mut self, mut on_comment: impl FnMut(&str)) -> Result<(), ImportError> {
        loop {
            self.scan(|byte| byte.is_ascii_whitespace())?;
            if self.byte() != Some(b';') {
                return Ok(());
            }
            on_comment(self.scan(|byte| !is_line_break(byte))?);
        }
    }

    fn scan(&mut self, accept: impl Fn(u8) -> bool) -> Result<&'a str, ImportError> {
        let start = self.offset;
        let bytes = self.source.as_bytes();
        while self.offset < bytes.len() {
            if self.offset >= self.poll_at {
                self.context.check_cancelled()?;
                if let Some(fraction) = self.progress.advance(self.offset as u64) {
                    self.context.report_progress("fbx-parse", Some(fraction))?;
                }
                self.poll_at = self.offset.saturating_add(POLL_BYTES);
            }
            let end = self.poll_at.min(bytes.len());
            if let Some(index) = bytes[self.offset..end]
                .iter()
                .position(|&byte| !accept(byte))
            {
                self.offset += index;
                break;
            }
            self.offset = end;
        }
        // All scan stopping bytes are ASCII, hence UTF-8 character boundaries.
        Ok(&self.source[start..self.offset])
    }

    fn byte(&self) -> Option<u8> {
        self.source.as_bytes().get(self.offset).copied()
    }

    fn error(&self, message: &str) -> ImportError {
        invalid(format_args!("{message} at byte {}", self.start))
    }
}

fn finite_real(value: &str) -> Option<f64> {
    parse_f64(value).ok().filter(|value| value.is_finite())
}
