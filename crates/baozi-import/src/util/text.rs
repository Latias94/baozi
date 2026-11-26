use std::borrow::Cow;

use memchr::memchr2;

use crate::{ImportError, ImportMode};

/// Prefix formats can check for when choosing how to handle a UTF-8 BOM.
pub const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// A line of decoded text without its terminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextLine<'a> {
    pub text: &'a str,
    /// One-based line number.
    pub number: usize,
    /// Zero-based offset of `text` in the scanner's input, including any BOM.
    pub byte_offset: usize,
}

/// Scans LF, CRLF, and bare CR lines, skipping one leading UTF-8 BOM.
/// A final line terminator does not create an additional empty line.
#[derive(Debug, Clone)]
pub struct TextScanner<'a> {
    text: &'a str,
    offset: usize,
    number: usize,
}

impl<'a> TextScanner<'a> {
    pub fn new(text: &'a str) -> Self {
        let offset = if text.as_bytes().starts_with(UTF8_BOM) {
            UTF8_BOM.len()
        } else {
            0
        };
        Self {
            text,
            offset,
            number: 1,
        }
    }
}

impl<'a> Iterator for TextScanner<'a> {
    type Item = TextLine<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let remaining = &self.text[self.offset..];
        if remaining.is_empty() {
            return None;
        }

        let end = memchr2(b'\n', b'\r', remaining.as_bytes()).unwrap_or(remaining.len());
        let (text, tail) = remaining.split_at(end);
        let terminator_len = match tail.as_bytes() {
            [b'\r', b'\n', ..] => 2,
            [] => 0,
            _ => 1,
        };
        let line = TextLine {
            text,
            number: self.number,
            byte_offset: self.offset,
        };
        self.offset += end + terminator_len;
        self.number += 1;
        Some(line)
    }
}

/// Decodes UTF-8, preserving its BOM for format-specific validation.
/// The boolean is `true` when lenient decoding replaces or transcodes bytes.
/// With `encoding_rs`, invalid UTF-8 falls back to BOM-marked UTF-16 or Windows-1252.
/// Otherwise, or when a UTF-8 BOM is present, lenient decoding uses UTF-8 replacement.
pub fn decode_text(bytes: &[u8], mode: ImportMode) -> Result<(Cow<'_, str>, bool), ImportError> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok((Cow::Borrowed(text), false)),
        Err(error) if mode == ImportMode::Strict => Err(ImportError::invalid_data(format!(
            "invalid UTF-8 text at byte {}",
            error.valid_up_to()
        ))),
        Err(_) => {
            #[cfg(feature = "encoding_rs")]
            if !bytes.starts_with(UTF8_BOM) {
                // A UTF-16 BOM overrides the Windows-1252 fallback in `decode`.
                return Ok((encoding_rs::WINDOWS_1252.decode(bytes).0, true));
            }

            Ok((String::from_utf8_lossy(bytes), true))
        }
    }
}
