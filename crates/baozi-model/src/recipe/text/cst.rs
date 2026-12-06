//! Lossless source coordinates, independent of the semantic AST.

use std::ops::Range;

use super::lexer::{Kind, Token};
use super::parser::{Item, Statement};
use super::{TextError, TextPosition, TextSpan};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trivia {
    Bom,
    Whitespace,
    Newline,
    HashComment,
    SlashComment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CstKind {
    Syntax(Kind),
    Trivia(Trivia),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CstToken {
    pub(crate) kind: CstKind,
    pub(crate) span: TextSpan,
}

#[derive(Debug, Clone)]
#[allow(dead_code, reason = "consumed by the Wave 1C override patcher")]
pub(crate) struct OverrideSpan {
    pub(crate) name: Token,
    pub(crate) statement: TextSpan,
    pub(crate) value: TextSpan,
    pub(crate) tokens: Range<usize>,
    pub(crate) value_tokens: Range<usize>,
}

#[derive(Debug, Clone)]
#[allow(dead_code, reason = "consumed by the Wave 1C source formatter")]
pub(crate) struct FrozenSpan {
    pub(crate) span: TextSpan,
    pub(crate) tokens: Range<usize>,
    pub(crate) contains_newline: bool,
}

#[derive(Debug)]
pub(crate) struct CstDocument {
    /// Parser tokens, including newlines and a terminal EOF. `Form::Expr`
    /// indexes this vector between its parentheses. Skip `Kind::Newline`
    /// when reconstructing the legacy expression from these tokens.
    pub(crate) tokens: Vec<Token>,
    /// Contiguous coverage of the original bytes, with no EOF sentinel.
    pub(crate) lossless: Vec<CstToken>,
    pub(crate) statements: Vec<Item<Statement>>,
    pub(crate) statement_tokens: Vec<Range<usize>>,
    pub(crate) errors: Vec<TextError>,
    pub(crate) overrides: Vec<OverrideSpan>,
    pub(crate) frozen: Vec<FrozenSpan>,
    pub(crate) line_offsets: Vec<usize>,
    pub(super) continuation_offsets: Vec<usize>,
}

impl CstDocument {
    pub(crate) fn position(&self, source: &str, offset: usize) -> Option<TextPosition> {
        position(
            source,
            offset,
            &self.line_offsets,
            &self.continuation_offsets,
        )
    }

    /// Returns the lossless records intersecting the given byte span.
    #[allow(dead_code, reason = "consumed by the Wave 1C source formatter")]
    pub(crate) fn token_range(&self, span: TextSpan) -> Range<usize> {
        token_range(&self.lossless, span)
    }
}

pub(super) fn position(
    source: &str,
    offset: usize,
    line_offsets: &[usize],
    continuation_offsets: &[usize],
) -> Option<TextPosition> {
    if !source.is_char_boundary(offset) {
        return None;
    }
    let line = line_offsets.partition_point(|&start| start <= offset);
    let start = *line_offsets.get(line.checked_sub(1)?)?;
    let offset_bytes = source.as_bytes();
    if offset_bytes.get(offset) == Some(&b'\n')
        && offset
            .checked_sub(1)
            .and_then(|prev| offset_bytes.get(prev))
            == Some(&b'\r')
    {
        return Some(TextPosition {
            line: line + 1,
            column: 1,
        });
    }
    let start = if start == 0 && source.starts_with('\u{feff}') && offset >= 3 {
        3
    } else {
        start
    };
    let continuation_count = |end| continuation_offsets.partition_point(|&position| position < end);
    Some(TextPosition {
        line,
        column: 1 + (offset - start) - (continuation_count(offset) - continuation_count(start)),
    })
}

pub(super) fn token_range(tokens: &[CstToken], span: TextSpan) -> Range<usize> {
    tokens.partition_point(|token| token.span.end <= span.start)
        ..tokens.partition_point(|token| token.span.start < span.end)
}
