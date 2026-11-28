//! Text decoding and source-aware line scanning.

use std::borrow::Cow;

use memchr::memchr2;

use crate::{ImportError, ImportMode};

/// Prefix formats can check for when choosing how to handle a UTF-8 BOM.
pub const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// A line of decoded text without its terminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextLine<'a> {
    /// Decoded line contents.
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
    /// Scans decoded text from the first line, skipping a leading UTF-8 BOM.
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
/// Lenient decoding uses UTF-8 replacement by default. With `encoding_rs`
/// enabled, a UTF-16 BOM selects transcoding. Without a BOM, malformed UTF-8
/// falls back to Windows-1252 unless valid non-ASCII bytes outnumber invalid bytes.
pub fn decode_text(bytes: &[u8], mode: ImportMode) -> Result<(Cow<'_, str>, bool), ImportError> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok((Cow::Borrowed(text), false)),
        Err(error) if mode == ImportMode::Strict => Err(ImportError::invalid_data(format!(
            "invalid UTF-8 text at byte {}",
            error.valid_up_to()
        ))),
        Err(_) => {
            #[cfg(feature = "encoding_rs")]
            if !bytes.starts_with(UTF8_BOM)
                && (matches!(bytes, [0xff, 0xfe, ..] | [0xfe, 0xff, ..]) || !is_mostly_utf8(bytes))
            {
                return Ok((encoding_rs::WINDOWS_1252.decode(bytes).0, true));
            }

            Ok((String::from_utf8_lossy(bytes), true))
        }
    }
}

#[cfg(feature = "encoding_rs")]
fn is_mostly_utf8(bytes: &[u8]) -> bool {
    let mut valid_non_ascii_bytes = 0;
    let mut invalid_bytes = 0;
    for chunk in bytes.utf8_chunks() {
        valid_non_ascii_bytes += chunk
            .valid()
            .as_bytes()
            .iter()
            .filter(|byte| !byte.is_ascii())
            .count();
        invalid_bytes += chunk.invalid().len();
    }
    valid_non_ascii_bytes > invalid_bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ImportErrorKind;

    #[test]
    fn scanner_tracks_original_offsets_across_mixed_line_endings() {
        let lines: Vec<_> = TextScanner::new("\u{feff}ab\r\n\r\u{e9}\nlast\n")
            .map(|line| (line.text, line.number, line.byte_offset))
            .collect();
        assert_eq!(
            lines,
            [("ab", 1, 3), ("", 2, 7), ("\u{e9}", 3, 8), ("last", 4, 11)]
        );
        assert_eq!(TextScanner::new("\u{feff}").next(), None);
    }

    #[test]
    fn strict_utf8_borrows_valid_text_and_rejects_invalid_bytes() {
        assert!(matches!(
            decode_text(b"\xef\xbb\xbfmesh", ImportMode::Strict).unwrap(),
            (Cow::Borrowed("\u{feff}mesh"), false)
        ));
        let error = decode_text(b"mesh\xff", ImportMode::Strict).unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    }

    #[test]
    fn lenient_utf8_keeps_multibyte_names_after_local_damage() {
        let (text, recovered) = decode_text(
            b"o fixture-\xe2\x82\nmtllib \xe6\x9d\x90\xe8\xb4\xa8.mtl\n",
            ImportMode::Lenient,
        )
        .unwrap();
        assert_eq!(
            (text.as_ref(), recovered),
            ("o fixture-\u{fffd}\nmtllib \u{6750}\u{8d28}.mtl\n", true)
        );
    }

    #[test]
    fn lenient_utf8_bom_prevents_legacy_fallback() {
        let (text, recovered) = decode_text(b"\xef\xbb\xbfmesh\xff", ImportMode::Lenient).unwrap();
        assert_eq!((text.as_ref(), recovered), ("\u{feff}mesh\u{fffd}", true));
    }

    #[test]
    fn lenient_legacy_text_uses_the_configured_fallback() {
        let (text, recovered) = decode_text(b"caf\xe9.mtl", ImportMode::Lenient).unwrap();
        let expected = if cfg!(feature = "encoding_rs") {
            "caf\u{e9}.mtl"
        } else {
            "caf\u{fffd}.mtl"
        };
        assert_eq!((text.as_ref(), recovered), (expected, true));
    }

    #[cfg(feature = "encoding_rs")]
    #[test]
    fn lenient_legacy_fallback_honors_boms_and_rejects_weak_utf8_evidence() {
        for (bytes, expected) in [
            (b"\xff\xfe\xc3\xa9c\0", "\u{a9c3}c"),
            (b"\xfe\xff\xc3\xa9\0c", "\u{c3a9}c"),
        ] {
            let (text, recovered) = decode_text(bytes, ImportMode::Lenient).unwrap();
            assert_eq!((text.as_ref(), recovered), (expected, true));
        }
        let (text, recovered) = decode_text(b"\xe9\xe9\xe9\xc3\xa9", ImportMode::Lenient).unwrap();
        assert_eq!(
            (text.as_ref(), recovered),
            ("\u{e9}\u{e9}\u{e9}\u{c3}\u{a9}", true)
        );
    }

    #[cfg(feature = "encoding_rs")]
    #[test]
    fn lenient_obj_and_mtl_use_windows_1252_despite_a_long_ascii_header() {
        let header = "# Exported geometry and material names\n".repeat(128);
        for (body, expected) in [
            (
                &b"mtllib caf\xe9-\xc3\xa9.mtl\no pi\xe8ce\nv 0 0 0\n"[..],
                "mtllib caf\u{e9}-\u{c3}\u{a9}.mtl\no pi\u{e8}ce\nv 0 0 0\n",
            ),
            (
                &b"newmtl paint-\xc3\xa9\nmap_Kd tile-\xf0\x9f\x92.png\n"[..],
                "newmtl paint-\u{c3}\u{a9}\nmap_Kd tile-\u{f0}\u{178}\u{2019}.png\n",
            ),
        ] {
            let bytes = [header.as_bytes(), body].concat();
            let (text, recovered) = decode_text(&bytes, ImportMode::Lenient).unwrap();
            assert_eq!(
                (text.strip_prefix(header.as_str()), recovered),
                (Some(expected), true)
            );
        }
    }
}
