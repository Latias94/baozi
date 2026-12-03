use baozi_core::ProgressCounter;
use baozi_import::{
    AssetPath, Diagnostic, ImportContext, ImportError, ImportLimits, SourceLocation,
    util::text::{TextLine, TextScanner},
};

use super::{STAGING_BYTES, reserve_string, uncomment_quoted};

const MAX_RECORD_BYTES: usize = 1024 * 1024;
const SCAN_CHUNK: usize = 64 * 1024;

pub(super) fn scan_statements<'a>(
    text: &str,
    has_original_offsets: bool,
    origin: &'a AssetPath,
    ctx: &mut ImportContext<'_>,
    mut visit: impl FnMut(&str, Location<'a>, &mut ImportContext<'_>) -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    let mut charge = ctx.budget().reserve(STAGING_BYTES, 0)?;
    let mut joined = String::new();
    let mut high_water = 0;
    let mut pending = None;
    let mut library_quotes = None;
    let mut next_poll = SCAN_CHUNK;
    let mut progress = ProgressCounter::new(text.len() as u64, 256 * 1024, 20);
    ctx.report_progress("obj-parse", Some(0.0))?;
    for line in TextScanner::new(text) {
        let end = line.byte_offset.saturating_add(line.text.len());
        if end >= next_poll {
            ctx.check_cancelled()?;
            if let Some(fraction) = progress.advance(line.byte_offset as u64) {
                ctx.report_progress("obj-parse", Some(fraction))?;
            }
            next_poll = end.saturating_add(SCAN_CHUNK);
        }
        ImportLimits::check_count("OBJ line bytes", line.text.len(), MAX_RECORD_BYTES)?;
        if pending.is_none() {
            library_quotes =
                (line.text.split_ascii_whitespace().next() == Some("mtllib")).then_some(false);
        }
        let piece = match &mut library_quotes {
            Some(quoted) => uncomment_quoted(line.text, quoted),
            None => uncomment(line.text),
        }
        .trim_ascii_end();
        let location = Location::new(origin, line, has_original_offsets);
        let continuation = piece.strip_suffix('\\');
        if let Some(start) = pending.or_else(|| continuation.map(|_| location)) {
            let segment = continuation.unwrap_or(piece).trim_ascii();
            let extra = segment.len() + usize::from(continuation.is_some());
            let length = joined.len() + extra;
            ImportLimits::check_count("OBJ record bytes", length, MAX_RECORD_BYTES)?;
            if length > high_water {
                charge.reserve_more(STAGING_BYTES, (length - high_water) as u64)?;
                high_water = length;
            }
            reserve_string(&mut joined, extra)?;
            joined.push_str(segment);
            if continuation.is_some() {
                joined.push(' ');
                pending = Some(start);
            } else {
                visit(&joined, start, ctx)?;
                joined.clear();
                pending = None;
            }
        } else {
            visit(piece, location, ctx)?;
        }
    }
    ctx.check_cancelled()?;
    if let Some(location) = pending {
        return Err(location.error("unterminated OBJ line continuation"));
    }
    ctx.report_progress("obj-parse", Some(1.0))
}

pub(super) fn uncomment(text: &str) -> &str {
    text.split_once('#').map_or(text, |(head, _)| head)
}

pub(super) fn statement(text: &str) -> (&str, &str) {
    let text = text.trim_ascii_start();
    let end = text
        .find(|ch: char| ch.is_ascii_whitespace())
        .unwrap_or(text.len());
    let (keyword, rest) = text.split_at(end);
    (keyword, rest.trim_ascii())
}

#[derive(Clone, Copy)]
pub(super) struct Location<'a> {
    pub(super) origin: &'a AssetPath,
    line: usize,
    column: usize,
    byte_span: Option<[usize; 2]>,
}

impl<'a> Location<'a> {
    fn new(origin: &'a AssetPath, line: TextLine<'_>, has_original_offsets: bool) -> Self {
        let indentation = line.text.len() - line.text.trim_ascii_start().len();
        Self {
            origin,
            line: line.number,
            column: 1 + indentation,
            byte_span: has_original_offsets.then_some([
                line.byte_offset + indentation,
                line.byte_offset + line.text.len(),
            ]),
        }
    }

    pub(super) fn source(self) -> SourceLocation {
        SourceLocation::new(self.origin.clone())
            .with_line(Some(self.line))
            .with_column(Some(self.column))
            .with_byte_span(self.byte_span.map(|[start, end]| start..end))
    }

    pub(super) fn error(self, message: impl Into<String>) -> ImportError {
        ImportError::invalid_at(message, self.source())
    }

    pub(super) fn warn(
        self,
        ctx: &mut ImportContext<'_>,
        code: &'static str,
        message: impl Into<String>,
    ) {
        ctx.warn(Diagnostic::warning(code, message).at(self.source()));
    }
}
