use crate::options::{ObjImportOptions, ObjTextDecodingMode};
use crate::{ObjFailure, mesh_builder, mtl, obj};
use baozi_import::{
    ConformedTextInput, DiagnosticByteRange, DiagnosticCode, DiagnosticSeverity, DiagnosticSource,
    ImportProgressPhase, ImportWorkClass, MeteredString, ParseContext, ParseFailure, ParseResult,
    TextConformanceViolation, TextConformanceViolationKind, TextDecodingMode, TextInputLine,
    TextInputOptions, TextInputRecoveryTracker,
};
use std::fmt;
use std::ops::Range;

pub(crate) const SCAN_CHUNK_BYTES: usize = 4 * 1024;

pub(crate) fn warn(
    context: &mut ParseContext<'_, '_>,
    code: &'static str,
    message: fmt::Arguments<'_>,
) -> ParseResult<()> {
    let code = DiagnosticCode::new(code).expect("static OBJ diagnostic code must be valid");
    context.emit_diagnostic(DiagnosticSeverity::Warning, code, message)
}

pub(crate) fn warn_at_token(
    context: &mut ParseContext<'_, '_>,
    line: &TextInputLine<'_, '_>,
    token: Range<usize>,
    code: &'static str,
    message: fmt::Arguments<'_>,
) -> ParseResult<()> {
    // The parser only allows text replacement in statement values after these tokens.
    let raw = line.raw_content_range().start();
    let location = DiagnosticByteRange::new(raw + token.start as u64, raw + token.end as u64)
        .ok()
        .and_then(|range| line.diagnostic_location(range))
        .ok_or_else(|| context.format_failure(ObjFailure::internal("diagnostic-token-range")))?;
    let code = DiagnosticCode::new(code).expect("static OBJ diagnostic code must be valid");
    context.emit_text_diagnostic_with(
        DiagnosticSeverity::Warning,
        code,
        ImportProgressPhase::Decode,
        location,
        None,
        |_| {},
        message,
    )
}

pub(crate) fn usize_amount(
    context: &ParseContext<'_, '_>,
    value: usize,
    resource: &'static str,
) -> ParseResult<u64> {
    u64::try_from(value).map_err(|_| context.allocation_failure(resource))
}

pub(crate) fn with_obj_text<'session, 'inv: 'session, 'source, T>(
    context: &mut ParseContext<'session, 'inv>,
    options: &ObjImportOptions,
    source: DiagnosticSource<'source>,
    resource: &'static str,
    action: impl for<'input> FnOnce(
        &mut ParseContext<'session, 'inv>,
        &'input ConformedTextInput<'session, 'source>,
        &mut TextInputRecoveryTracker<'input, 'session>,
    ) -> ParseResult<T>,
) -> ParseResult<T> {
    with_obj_text_options(context, source, obj_text_options(options, resource), action)
}

pub(crate) fn with_obj_dependency_text_limit<'session, 'inv: 'session, 'source, T>(
    context: &mut ParseContext<'session, 'inv>,
    options: &ObjImportOptions,
    source: DiagnosticSource<'source>,
    resource: &'static str,
    effective_raw_limit: u64,
    action: impl for<'input> FnOnce(
        &mut ParseContext<'session, 'inv>,
        &'input ConformedTextInput<'session, 'source>,
        &mut TextInputRecoveryTracker<'input, 'session>,
    ) -> ParseResult<T>,
) -> ParseResult<T> {
    let options = obj_text_options(options, resource).with_raw_limit(resource, effective_raw_limit);
    with_obj_text_options(context, source, options, action)
}

fn obj_text_options(options: &ObjImportOptions, resource: &'static str) -> TextInputOptions {
    let decoding_mode = match options.text_decoding_mode() {
        ObjTextDecodingMode::RejectInvalid => TextDecodingMode::RejectInvalid,
        ObjTextDecodingMode::ReplaceInvalidUtf8 => TextDecodingMode::ReplaceInvalidUtf8,
    };
    TextInputOptions::new(decoding_mode, resource)
        .with_decoded_resource("obj-decoded-utf8-bytes")
        .with_line_resource("line-bytes")
        .with_line_index_resource("obj-line-index-bytes")
}

fn with_obj_text_options<'session, 'inv: 'session, 'source, T>(
    context: &mut ParseContext<'session, 'inv>,
    source: DiagnosticSource<'source>,
    options: TextInputOptions,
    action: impl for<'input> FnOnce(
        &mut ParseContext<'session, 'inv>,
        &'input ConformedTextInput<'session, 'source>,
        &mut TextInputRecoveryTracker<'input, 'session>,
    ) -> ParseResult<T>,
) -> ParseResult<T> {
    match context.with_conformed_text_input(source, options, action)? {
        Ok(value) => Ok(value),
        Err(violation) => Err(text_conformance_failure(context, violation)),
    }
}

pub(crate) fn authorize_line_recoveries<'session>(
    exec: &mut ParseContext<'session, '_>,
    recoveries: &mut TextInputRecoveryTracker<'_, 'session>,
    line: &TextInputLine<'_, '_>,
    allowed_value: Option<Range<usize>>,
    comment_start: Option<usize>,
) -> ParseResult<()> {
    if line.replacements().is_empty() {
        return Ok(());
    }

    let decoded_start = line.decoded_content_range().start;
    let semantic_replacement_count = match comment_start {
        Some(comment_start) => {
            let decoded_comment_start =
                decoded_start.checked_add(comment_start).ok_or_else(|| {
                    exec.format_failure(ObjFailure::internal("comment-offset-overflow"))
                })?;
            line.replacements()
                .partition_point(|replacement| replacement.decoded_start() < decoded_comment_start)
        }
        None => line.replacements().len(),
    };
    for replacement in &line.replacements()[..semantic_replacement_count] {
        let local_start = replacement
            .decoded_start()
            .checked_sub(decoded_start)
            .ok_or_else(|| exec.format_failure(ObjFailure::internal("replacement-before-line")))?;
        let local_end = replacement
            .decoded_end()
            .checked_sub(decoded_start)
            .ok_or_else(|| exec.format_failure(ObjFailure::internal("replacement-before-line")))?;
        let raw_range = replacement.raw_range();
        if allowed_value
            .as_ref()
            .is_some_and(|range| local_start >= range.start && local_end <= range.end)
        {
            let code = DiagnosticCode::new("obj.invalid_utf8_replaced").map_err(|_| {
                exec.format_failure(ObjFailure::internal("invalid-recovery-diagnostic-code"))
            })?;
            recoveries.record_format_recovery(
                exec,
                replacement,
                code,
                format_args!(
                    "invalid UTF-8 bytes {}..{} were replaced in an OBJ textual value",
                    raw_range.start(),
                    raw_range.end()
                ),
            )?;
            continue;
        }

        return Err(invalid_utf8_failure(exec, raw_range.start()));
    }
    recoveries.discard_replacements(exec, &line.replacements()[semantic_replacement_count..])?;
    Ok(())
}

fn text_conformance_failure(
    exec: &mut ParseContext<'_, '_>,
    violation: TextConformanceViolation,
) -> ParseFailure {
    let raw_offset = violation.raw_range().map(|range| range.start());
    match violation.kind() {
        TextConformanceViolationKind::InvalidUtf8 => match raw_offset {
            Some(offset) => invalid_utf8_failure(exec, offset),
            None => exec.format_failure(ObjFailure::internal("invalid-utf8-range-missing")),
        },
        TextConformanceViolationKind::UnsupportedNewline => document_byte_failure(
            exec,
            raw_offset,
            "unsupported-newline",
            "unsupported-newline-range-missing",
        ),
        TextConformanceViolationKind::ForbiddenControl => document_byte_failure(
            exec,
            raw_offset,
            "forbidden-control-character",
            "forbidden-control-range-missing",
        ),
        TextConformanceViolationKind::ForbiddenBom => document_byte_failure(
            exec,
            raw_offset,
            "forbidden-bom",
            "forbidden-bom-range-missing",
        ),
        TextConformanceViolationKind::NonAscii => {
            document_byte_failure(exec, raw_offset, "non-ascii", "non-ascii-range-missing")
        }
        TextConformanceViolationKind::MissingTextProfile
        | TextConformanceViolationKind::UnsupportedSourceEncoding
        | TextConformanceViolationKind::DecodingModeNotDeclared => {
            exec.format_failure(ObjFailure::internal("text-conformance-contract-violation"))
        }
        _ => exec.format_failure(ObjFailure::internal("unknown-text-conformance-violation")),
    }
}

fn document_byte_failure(
    exec: &mut ParseContext<'_, '_>,
    raw_offset: Option<u64>,
    reason: &'static str,
    missing_range_reason: &'static str,
) -> ParseFailure {
    match raw_offset {
        Some(offset) => exec.format_failure(ObjFailure::invalid_document_byte(reason, offset)),
        None => exec.format_failure(ObjFailure::internal(missing_range_reason)),
    }
}

pub(crate) fn scan_token_ranges<'session, 'inv: 'session>(
    context: &mut ParseContext<'session, 'inv>,
    decoded_line: &TextInputLine<'_, '_>,
    resource: &'static str,
    mut visit: impl FnMut(&mut ParseContext<'session, 'inv>, usize, usize) -> ParseResult<()>,
) -> ParseResult<Option<usize>> {
    let line = decoded_line.text();
    let bytes = line.as_bytes();
    let mut token_start = None;
    let mut index = 0;
    while index < line.len() {
        let chunk_end = str_chunk_end(line, index);
        context.charge(
            ImportWorkClass::WorkUnits,
            usize_amount(context, chunk_end - index, resource)?,
        )?;
        while index < chunk_end {
            let byte = bytes[index];
            if byte == b'#' {
                if let Some(start) = token_start.take() {
                    visit(context, start, index)?;
                }
                return Ok(Some(index));
            }
            let (whitespace, width) = if byte.is_ascii() {
                // Match char::is_whitespace for ASCII, including vertical tab.
                (matches!(byte, b' ' | b'\t'..=b'\r'), 1)
            } else {
                let character = line[index..chunk_end]
                    .chars()
                    .next()
                    .expect("cursor points to a character in the admitted chunk");
                (character.is_whitespace(), character.len_utf8())
            };
            if whitespace {
                if let Some(start) = token_start.take() {
                    visit(context, start, index)?;
                }
                index += width;
            } else {
                token_start.get_or_insert(index);
                index += width;
                while index < chunk_end
                    && bytes[index].is_ascii()
                    && !matches!(bytes[index], b'#' | b' ' | b'\t'..=b'\r')
                {
                    index += 1;
                }
            }
        }
    }
    if let Some(start) = token_start {
        visit(context, start, line.len())?;
    }
    Ok(None)
}

pub(crate) fn read_obj(
    options: &ObjImportOptions,
    context: &mut ParseContext<'_, '_>,
) -> ParseResult<()> {
    let source = context.diagnostic_source();
    let parsed = with_obj_text(context, options, source, "obj-primary-text", obj::parse)?;
    let materials = mtl::load_libraries(context, options, parsed.mtllibs.as_slice())?;
    mesh_builder::scene_from_parsed(context, parsed, &materials)
}

fn invalid_utf8_failure(context: &mut ParseContext<'_, '_>, raw_offset: u64) -> ParseFailure {
    context.format_failure(ObjFailure::invalid_utf8_at(raw_offset))
}

pub(crate) fn max_text_value_bytes(context: &ParseContext<'_, '_>) -> usize {
    context.limits().max_string_bytes
}

pub(crate) fn enforce_text_value_limit(
    context: &ParseContext<'_, '_>,
    bytes: usize,
    _resource: &'static str,
) -> ParseResult<()> {
    context.enforce_resource_limit(
        "string-bytes",
        usize_amount(context, bytes, "string-bytes")?,
        usize_amount(context, context.limits().max_string_bytes, "string-bytes")?,
    )
}

pub(crate) fn owned_string<'session>(
    context: &mut ParseContext<'session, '_>,
    value: &str,
    resource: &'static str,
) -> ParseResult<MeteredString<'session>> {
    enforce_text_value_limit(context, value.len(), resource)?;
    let mut output = context.string(resource);
    let mut start = 0;
    while start < value.len() {
        let end = str_chunk_end(value, start);
        context.charge(
            ImportWorkClass::WorkUnits,
            usize_amount(context, end - start, resource)?,
        )?;
        context.append(&mut output, &value[start..end])?;
        start = end;
    }
    Ok(output)
}

fn str_chunk_end(text: &str, start: usize) -> usize {
    let mut end = start.saturating_add(SCAN_CHUNK_BYTES).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}
