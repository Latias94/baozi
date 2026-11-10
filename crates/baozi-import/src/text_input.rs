use crate::dependency::DependencyOriginIssuer;
use crate::descriptor::{
    TextBomPolicy, TextControlPolicy, TextDecodingMode, TextLexicalMode, TextNewline, TextProfile,
    TextSourceEncoding,
};
use crate::diagnostic::{
    DiagnosticByteRange, DiagnosticCode, DiagnosticLineColumn, DiagnosticSeverity,
    DiagnosticSource, TextDiagnosticLocation,
};
use crate::ledger::ImportProgressPhase;
use crate::metered_storage::{MeteredDecodedText, MeteredVec, metered_vec_replacement_plan};
use crate::scope::{
    ImportStorageClass, ImportWorkClass, METERED_COPY_POLL_INTERVAL, ParseContext, ParseFailure,
    ParseResult,
};
use std::fmt;
use std::marker::PhantomData;
use std::ops::Range;

const TEXT_INPUT_WORK_CHUNK_BYTES: usize = METERED_COPY_POLL_INTERVAL;

pub type TextConformanceResult<T> = Result<T, TextConformanceViolation>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextInputOptions {
    decoding_mode: TextDecodingMode,
    resource: &'static str,
    decoded_resource: &'static str,
    line_resource: &'static str,
    line_index_resource: &'static str,
    raw_base: u64,
    raw_end: Option<u64>,
    raw_limit: Option<TextRawLimit>,
    line_number_base: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextRawLimit {
    resource: &'static str,
    limit: u64,
}

impl TextInputOptions {
    pub const fn new(decoding_mode: TextDecodingMode, resource: &'static str) -> Self {
        Self {
            decoding_mode,
            resource,
            decoded_resource: resource,
            line_resource: resource,
            line_index_resource: resource,
            raw_base: 0,
            raw_end: None,
            raw_limit: None,
            line_number_base: 1,
        }
    }

    /// Selects the source suffix beginning at an absolute raw byte offset.
    ///
    /// BOM interpretation remains anchored at source byte zero. A BOM byte sequence at a nonzero
    /// offset is decoded as ordinary text.
    pub const fn with_raw_base(mut self, raw_base: u64) -> Self {
        self.raw_base = raw_base;
        self
    }

    /// Selects an exclusive absolute raw byte end for this conformance operation.
    ///
    /// The end must not precede [`Self::with_raw_base`] and both offsets must fall within the
    /// source capability. Omitting the end keeps the existing source-suffix behavior.
    pub const fn with_raw_end(mut self, raw_end: u64) -> Self {
        self.raw_end = Some(raw_end);
        self
    }

    pub const fn with_raw_limit(mut self, resource: &'static str, limit: u64) -> Self {
        self.raw_limit = Some(TextRawLimit { resource, limit });
        self
    }

    pub const fn with_decoded_resource(mut self, resource: &'static str) -> Self {
        self.decoded_resource = resource;
        self
    }

    pub const fn with_line_resource(mut self, resource: &'static str) -> Self {
        self.line_resource = resource;
        self
    }

    pub const fn with_line_index_resource(mut self, resource: &'static str) -> Self {
        self.line_index_resource = resource;
        self
    }

    const fn with_line_number_base(mut self, line_number_base: u64) -> Self {
        self.line_number_base = line_number_base;
        self
    }

    pub const fn decoding_mode(self) -> TextDecodingMode {
        self.decoding_mode
    }

    pub const fn resource(self) -> &'static str {
        self.resource
    }
}

pub struct ConformedTextInput<'scope> {
    text: MeteredDecodedText<'scope>,
    bom: Option<TextInputBom>,
    raw_start: u64,
    raw_end: u64,
    line_number_base: u64,
    primary_source: bool,
    line_starts: MeteredVec<'scope, TextInputLineStart>,
    replacements: MeteredVec<'scope, TextInputReplacement>,
}

impl fmt::Debug for ConformedTextInput<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ConformedTextInput")
            .field("text", &self.text.as_str())
            .field("bom", &self.bom)
            .field("raw_start", &self.raw_start)
            .field("raw_end", &self.raw_end)
            .field("line_number_base", &self.line_number_base)
            .field("primary_source", &self.primary_source)
            .field("line_starts", &self.line_starts.as_slice())
            .field("replacements", &self.replacements.as_slice())
            .finish()
    }
}

impl<'scope> ConformedTextInput<'scope> {
    pub fn text(&self) -> &str {
        self.text.as_str()
    }

    pub const fn bom(&self) -> Option<&TextInputBom> {
        self.bom.as_ref()
    }

    pub fn lines(&self) -> impl Iterator<Item = TextInputLine<'_, 'scope>> + '_ {
        TextInputLines {
            text: self.text.as_str(),
            raw_end: self.raw_end,
            line_number_base: self.line_number_base,
            primary_source: self.primary_source,
            line_starts: self.line_starts.as_slice(),
            replacements: self.replacements.as_slice(),
            line_index: 0,
            scope: PhantomData,
        }
    }
}

/// Source-bound incremental cursor over physical text records.
///
/// Each successful step conforms exactly one LF, CRLF, or CR terminated record, or the final
/// unterminated record. Stopping the cursor leaves every following byte untouched, which allows
/// mixed text/binary formats to transfer ownership at an exact record boundary.
/// Reject-invalid ASCII profiles stop an overlong record after the first byte beyond the shared
/// line limit. Aggregate decoded limits remain the format's responsibility when it intentionally
/// consumes only a prefix of the selected source range.
pub struct TextInputRecordCursor<'session, 'source> {
    issuer: &'session DependencyOriginIssuer,
    facts: TextProfileFacts,
    source: DiagnosticSource<'source>,
    options: TextInputOptions,
    raw_offset: u64,
    raw_end: u64,
    line_number: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextInputRecordBoundary {
    Complete(u64),
    Violation(TextConformanceViolation),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextInputRecordScanLimit {
    LineBytes { probe_len: usize, limit: usize },
}

impl TextInputRecordScanLimit {
    const fn probe_len(self) -> usize {
        match self {
            Self::LineBytes { probe_len, .. } => probe_len,
        }
    }
}

impl<'session, 'source> TextInputRecordCursor<'session, 'source> {
    fn new(
        context: &mut ParseContext<'session, '_>,
        facts: TextProfileFacts,
        source: DiagnosticSource<'source>,
        options: TextInputOptions,
    ) -> ParseResult<Self> {
        let range = text_input_range(context, &source, options)?;
        let raw_len = usize_to_u64(context, range.len(), options.resource)?;
        let raw_limit = options.raw_limit.unwrap_or(TextRawLimit {
            resource: options.resource,
            limit: context.limits().max_primary_asset_bytes,
        });
        context.enforce_resource_limit(raw_limit.resource, raw_len, raw_limit.limit)?;
        let raw_offset = usize_to_u64(context, range.start, options.resource)?;
        let raw_end = usize_to_u64(context, range.end, options.resource)?;
        Ok(Self {
            issuer: context.session_issuer(),
            facts,
            source,
            options,
            raw_offset,
            raw_end,
            line_number: 1,
        })
    }

    /// Returns the absolute raw offset where the next record begins.
    pub const fn raw_offset(&self) -> u64 {
        self.raw_offset
    }

    /// Conforms and processes the next physical record without allowing decoded borrows to escape.
    pub fn with_next_record<'inv: 'session, T>(
        &mut self,
        context: &mut ParseContext<'session, 'inv>,
        action: impl for<'input> FnOnce(
            &mut ParseContext<'session, 'inv>,
            &'input ConformedTextInput<'session>,
            &mut TextInputRecoveryTracker<'input, 'session>,
        ) -> ParseResult<T>,
    ) -> ParseResult<TextConformanceResult<Option<T>>> {
        context.check_session(self.issuer)?;
        context.poll()?;
        let Some(boundary) = self.next_record_boundary(context)? else {
            return Ok(Ok(None));
        };
        let raw_end = match boundary {
            TextInputRecordBoundary::Complete(raw_end) => raw_end,
            TextInputRecordBoundary::Violation(violation) => return Ok(Err(violation)),
        };
        let next_line_number = self
            .line_number
            .checked_add(1)
            .ok_or_else(|| context.resource_limit_exceeded("text-input-line-number", u64::MAX))?;
        let options = self
            .options
            .with_raw_base(self.raw_offset)
            .with_raw_end(raw_end)
            .with_line_number_base(self.line_number);
        let source = DiagnosticSource::new(
            self.source.authority().clone(),
            self.source.path(),
            self.source.bytes(),
        );
        let conformed = with_conformed_text_facts(context, self.facts, source, options, action)?;
        match conformed {
            Ok(value) => {
                self.raw_offset = raw_end;
                self.line_number = next_line_number;
                Ok(Ok(Some(value)))
            }
            Err(violation) => Ok(Err(violation)),
        }
    }

    fn next_record_boundary(
        &self,
        context: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Option<TextInputRecordBoundary>> {
        if self.raw_offset == self.raw_end {
            return Ok(None);
        }
        let start = usize::try_from(self.raw_offset).map_err(|_| {
            context.descriptor_contract_failure("text-input-source-offset-out-of-bounds")
        })?;
        let end = usize::try_from(self.raw_end).map_err(|_| {
            context.descriptor_contract_failure("text-input-source-offset-out-of-bounds")
        })?;
        let bytes = self.source.bytes().get(start..end).ok_or_else(|| {
            context.descriptor_contract_failure("text-input-source-offset-out-of-bounds")
        })?;
        let mut offset = 0usize;
        let mut admitted_end = 0usize;
        if self.raw_offset == 0 {
            admitted_end = 3.min(bytes.len());
            context.charge(ImportWorkClass::DecodeWork, admitted_end as u64)?;
            if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
                if self.facts.bom_policy == TextBomPolicy::Forbidden {
                    let raw_end = self.absolute_record_end(context, 3)?;
                    let range =
                        DiagnosticByteRange::new(self.raw_offset, raw_end).map_err(|_| {
                            context
                                .descriptor_contract_failure("text-input-record-bom-range-invalid")
                        })?;
                    return Ok(Some(TextInputRecordBoundary::Violation(
                        TextConformanceViolation::at(
                            TextConformanceViolationKind::ForbiddenBom,
                            range,
                        ),
                    )));
                }
                offset = 3;
            }
        }
        let input_start = offset;
        let scan_limit = self.record_scan_limit(context);
        let scan_end = scan_limit.map_or(bytes.len(), |limit| {
            input_start
                .saturating_add(limit.probe_len())
                .min(bytes.len())
        });
        while offset < scan_end {
            if offset >= admitted_end {
                admitted_end = offset
                    .saturating_add(TEXT_INPUT_WORK_CHUNK_BYTES)
                    .min(scan_end);
                context.charge(ImportWorkClass::DecodeWork, (admitted_end - offset) as u64)?;
            }
            let chunk_end = admitted_end.min(scan_end);
            let chunk = &bytes[offset..chunk_end];
            if let Some(relative) = chunk.iter().position(|byte| matches!(byte, b'\r' | b'\n')) {
                let newline = offset + relative;
                let next = newline + 1;
                let newline_len = if bytes[newline] == b'\r' && next < bytes.len() {
                    if next >= admitted_end {
                        context.charge(ImportWorkClass::DecodeWork, 1)?;
                    }
                    1 + usize::from(bytes[next] == b'\n')
                } else {
                    1
                };
                return self
                    .absolute_record_end(context, newline + newline_len)
                    .map(TextInputRecordBoundary::Complete)
                    .map(Some);
            }
            offset = chunk_end;
        }
        if let Some(TextInputRecordScanLimit::LineBytes { probe_len, limit }) = scan_limit
            && bytes.len().saturating_sub(input_start) >= probe_len
        {
            let limit = usize_to_u64(context, limit, self.options.line_resource)?;
            return Err(context.resource_limit_exceeded(self.options.line_resource, limit));
        }
        Ok(Some(TextInputRecordBoundary::Complete(self.raw_end)))
    }

    fn record_scan_limit(
        &self,
        context: &ParseContext<'_, '_>,
    ) -> Option<TextInputRecordScanLimit> {
        if self.options.decoding_mode != TextDecodingMode::RejectInvalid
            || self.facts.lexical_mode != TextLexicalMode::AsciiOnly
        {
            return None;
        }
        let limit = context.limits().max_line_bytes;
        Some(TextInputRecordScanLimit::LineBytes {
            probe_len: limit.checked_add(1)?,
            limit,
        })
    }

    fn absolute_record_end(
        &self,
        context: &ParseContext<'_, '_>,
        record_len: usize,
    ) -> ParseResult<u64> {
        let record_len = usize_to_u64(context, record_len, self.options.resource)?;
        let end = self
            .raw_offset
            .checked_add(record_len)
            .ok_or_else(|| context.resource_limit_exceeded(self.options.resource, u64::MAX))?;
        if end > self.raw_end {
            return Err(context.descriptor_contract_failure("text-input-record-end-out-of-bounds"));
        }
        Ok(end)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextInputLineStart {
    raw_offset: u64,
    decoded_offset: usize,
    replacement_index: usize,
}

#[derive(Debug)]
pub struct TextInputLine<'input, 'scope> {
    number: u64,
    text: &'input str,
    raw_content_range: DiagnosticByteRange,
    raw_record_range: DiagnosticByteRange,
    decoded_content_range: Range<usize>,
    decoded_record_range: Range<usize>,
    newline: Option<TextNewline>,
    replacements: &'input [TextInputReplacement],
    primary_source: bool,
    scope: PhantomData<&'scope ()>,
}

impl<'input, 'scope> TextInputLine<'input, 'scope> {
    pub const fn number(&self) -> u64 {
        self.number
    }

    /// Returns the decoded line text borrowed from the conformed input.
    ///
    /// The slice remains valid for the input borrow `'input`, even after this line view is
    /// dropped. It cannot outlive the conformed input.
    pub const fn text(&self) -> &'input str {
        self.text
    }

    pub const fn raw_content_range(&self) -> DiagnosticByteRange {
        self.raw_content_range
    }

    pub const fn raw_record_range(&self) -> DiagnosticByteRange {
        self.raw_record_range
    }

    pub fn decoded_content_range(&self) -> Range<usize> {
        self.decoded_content_range.clone()
    }

    pub fn decoded_record_range(&self) -> Range<usize> {
        self.decoded_record_range.clone()
    }

    pub const fn newline(&self) -> Option<TextNewline> {
        self.newline
    }

    pub const fn replacements(&self) -> &[TextInputReplacement] {
        self.replacements
    }

    pub fn start_diagnostic_location(&self) -> TextDiagnosticLocation<'scope> {
        let start = self.raw_content_range.start();
        let byte_range = DiagnosticByteRange::new(start, start)
            .expect("conformed line start must form a valid diagnostic range");
        let line_column = DiagnosticLineColumn::new(self.number, 1)
            .expect("conformed line number must form a valid diagnostic location");
        TextDiagnosticLocation::new(byte_range, line_column, self.primary_source)
    }

    pub fn diagnostic_location(
        &self,
        byte_range: DiagnosticByteRange,
    ) -> Option<TextDiagnosticLocation<'scope>> {
        if byte_range.start() < self.raw_content_range.start()
            || byte_range.end() > self.raw_content_range.end()
        {
            return None;
        }
        let column = byte_range
            .start()
            .checked_sub(self.raw_content_range.start())?
            .checked_add(1)?;
        let line_column = DiagnosticLineColumn::new(self.number, column).ok()?;
        Some(TextDiagnosticLocation::new(
            byte_range,
            line_column,
            self.primary_source,
        ))
    }
}

struct TextInputLines<'input, 'scope> {
    text: &'input str,
    raw_end: u64,
    line_number_base: u64,
    primary_source: bool,
    line_starts: &'input [TextInputLineStart],
    replacements: &'input [TextInputReplacement],
    line_index: usize,
    scope: PhantomData<&'scope ()>,
}

impl<'input, 'scope> Iterator for TextInputLines<'input, 'scope> {
    type Item = TextInputLine<'input, 'scope>;

    fn next(&mut self) -> Option<Self::Item> {
        let start = *self.line_starts.get(self.line_index)?;
        let next = self.line_starts.get(self.line_index + 1).copied();
        let terminated_decoded_end = next.map_or(self.text.len(), |line| line.decoded_offset);

        let record = self
            .text
            .get(start.decoded_offset..terminated_decoded_end)?;
        let (text, newline, raw_newline_len) = if let Some(text) = record.strip_suffix("\r\n") {
            (text, Some(TextNewline::CrLf), 2_u64)
        } else if let Some(text) = record.strip_suffix('\n') {
            (text, Some(TextNewline::Lf), 1)
        } else if let Some(text) = record.strip_suffix('\r') {
            (text, Some(TextNewline::Cr), 1)
        } else {
            (record, None, 0)
        };
        let decoded_end = start.decoded_offset.checked_add(text.len())?;
        let replacement_end = next.map_or(self.replacements.len(), |line| line.replacement_index);
        let replacements = self
            .replacements
            .get(start.replacement_index..replacement_end)?;
        if replacements.iter().any(|replacement| {
            replacement.decoded_start < start.decoded_offset
                || replacement.decoded_end > decoded_end
        }) {
            return None;
        }
        let raw_record_end = next.map_or(self.raw_end, |line| line.raw_offset);
        let raw_content_end = raw_record_end.checked_sub(raw_newline_len)?;
        if start.raw_offset > raw_content_end
            || raw_record_end > self.raw_end
            || (next.is_none() && raw_record_end != self.raw_end)
        {
            return None;
        }
        let raw_content_range = DiagnosticByteRange::new(start.raw_offset, raw_content_end).ok()?;
        let raw_record_range = DiagnosticByteRange::new(start.raw_offset, raw_record_end).ok()?;
        let number = self
            .line_number_base
            .checked_add(u64::try_from(self.line_index).ok()?)?;
        self.line_index = self.line_index.checked_add(1)?;
        Some(TextInputLine {
            number,
            text,
            raw_content_range,
            raw_record_range,
            decoded_content_range: start.decoded_offset..decoded_end,
            decoded_record_range: start.decoded_offset..terminated_decoded_end,
            newline,
            replacements,
            primary_source: self.primary_source,
            scope: PhantomData,
        })
    }
}

#[derive(Debug)]
pub struct TextInputBom {
    raw_range: DiagnosticByteRange,
    diagnostic_required: bool,
}

impl TextInputBom {
    const fn new(raw_range: DiagnosticByteRange, diagnostic_required: bool) -> Self {
        Self {
            raw_range,
            diagnostic_required,
        }
    }

    pub const fn raw_range(&self) -> DiagnosticByteRange {
        self.raw_range
    }

    pub const fn requires_diagnostic(&self) -> bool {
        self.diagnostic_required
    }
}

#[derive(Debug)]
pub struct TextInputReplacement {
    raw_range: DiagnosticByteRange,
    decoded_start: usize,
    decoded_end: usize,
}

impl TextInputReplacement {
    const fn new(raw_range: DiagnosticByteRange, decoded_start: usize, decoded_end: usize) -> Self {
        Self {
            raw_range,
            decoded_start,
            decoded_end,
        }
    }

    pub const fn raw_range(&self) -> DiagnosticByteRange {
        self.raw_range
    }

    pub const fn decoded_start(&self) -> usize {
        self.decoded_start
    }

    pub const fn decoded_end(&self) -> usize {
        self.decoded_end
    }
}

/// Tracks the format-owned disposition of text-input recovery obligations.
///
/// A successful text-input callback must emit any required BOM diagnostic before classifying
/// invalid UTF-8 replacements in source order. A replacement may be discarded only when its
/// decoded value did not influence format semantics; otherwise it must be authorized through
/// [`Self::record_format_recovery`]. Diagnostics and recovery evidence always use the source bound
/// to the conformance operation.
pub struct TextInputRecoveryTracker<'input, 'session> {
    issuer: &'session DependencyOriginIssuer,
    source: DiagnosticSource<'input>,
    line_number_base: u64,
    line_starts: &'input [TextInputLineStart],
    pending_bom_diagnostic: Option<&'input TextInputBom>,
    replacements: &'input [TextInputReplacement],
    next: usize,
}

impl fmt::Debug for TextInputRecoveryTracker<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TextInputRecoveryTracker")
            .field(
                "bom_diagnostic_pending",
                &self.pending_bom_diagnostic.is_some(),
            )
            .field("replacement_count", &self.replacements.len())
            .field("classified_count", &self.next)
            .finish()
    }
}

impl<'session> TextInputRecoveryTracker<'_, 'session> {
    pub fn record_bom_diagnostic(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        bom: &TextInputBom,
        code: DiagnosticCode,
        message: fmt::Arguments<'_>,
    ) -> ParseResult<()> {
        context.check_session(self.issuer)?;
        let Some(expected) = self.pending_bom_diagnostic else {
            return Err(
                context.descriptor_contract_failure("text-input-bom-diagnostic-overclassified")
            );
        };
        if !std::ptr::eq(expected, bom) {
            return Err(context.descriptor_contract_failure("text-input-bom-diagnostic-mismatch"));
        }
        let line_column = DiagnosticLineColumn::new(self.line_number_base, 1)
            .map_err(|_| context.descriptor_contract_failure("text-input-bom-location-invalid"))?;
        context.emit_diagnostic_with_location(
            DiagnosticSeverity::Warning,
            code,
            ImportProgressPhase::Decode,
            self.bound_source(),
            Some(bom.raw_range()),
            Some(line_column),
            None,
            |_| {},
            message,
        )?;
        self.pending_bom_diagnostic = None;
        Ok(())
    }

    pub fn discard_replacement(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        replacement: &TextInputReplacement,
    ) -> ParseResult<()> {
        self.classify_next(context, replacement)
    }

    pub fn discard_replacements(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        replacements: &[TextInputReplacement],
    ) -> ParseResult<()> {
        context.check_session(self.issuer)?;
        if replacements.is_empty() {
            return Ok(());
        }
        self.require_bom_diagnostic(context)?;
        let Some(end) = self.next.checked_add(replacements.len()) else {
            return Err(
                context.descriptor_contract_failure("text-input-replacement-overclassified")
            );
        };
        let Some(expected) = self.replacements.get(self.next..end) else {
            return Err(
                context.descriptor_contract_failure("text-input-replacement-overclassified")
            );
        };
        if !std::ptr::eq(expected.as_ptr(), replacements.as_ptr()) {
            return Err(context.descriptor_contract_failure("text-input-replacement-out-of-order"));
        }
        self.next = end;
        Ok(())
    }

    pub fn record_format_recovery(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        replacement: &TextInputReplacement,
        code: DiagnosticCode,
        message: fmt::Arguments<'_>,
    ) -> ParseResult<()> {
        self.expect_next(context, replacement)?;
        let line_column = self.line_column(replacement.raw_range()).map_err(|()| {
            context.descriptor_contract_failure("text-input-recovery-location-invalid")
        })?;
        context.record_format_recovery_with_location(
            code,
            self.bound_source(),
            replacement.raw_range(),
            Some(line_column),
            message,
        )?;
        self.next += 1;
        Ok(())
    }

    fn classify_next(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        replacement: &TextInputReplacement,
    ) -> ParseResult<()> {
        self.expect_next(context, replacement)?;
        self.next += 1;
        Ok(())
    }

    fn expect_next(
        &self,
        context: &ParseContext<'_, '_>,
        replacement: &TextInputReplacement,
    ) -> ParseResult<()> {
        self.require_bom_diagnostic(context)?;
        let Some(expected) = self.replacements.get(self.next) else {
            return Err(
                context.descriptor_contract_failure("text-input-replacement-overclassified")
            );
        };
        if !std::ptr::eq(expected, replacement) {
            return Err(context.descriptor_contract_failure("text-input-replacement-out-of-order"));
        }
        Ok(())
    }

    fn require_bom_diagnostic(&self, context: &ParseContext<'_, '_>) -> ParseResult<()> {
        context.check_session(self.issuer)?;
        if self.pending_bom_diagnostic.is_none() {
            return Ok(());
        }
        Err(context.descriptor_contract_failure("text-input-bom-diagnostic-unclassified"))
    }

    fn bound_source(&self) -> DiagnosticSource<'_> {
        DiagnosticSource::new(
            self.source.authority().clone(),
            self.source.path(),
            self.source.bytes(),
        )
    }

    fn line_column(&self, range: DiagnosticByteRange) -> Result<DiagnosticLineColumn, ()> {
        let line_index = self
            .line_starts
            .partition_point(|line| line.raw_offset <= range.start())
            .checked_sub(1)
            .ok_or(())?;
        let line = self.line_starts.get(line_index).ok_or(())?;
        let line_number = self
            .line_number_base
            .checked_add(u64::try_from(line_index).map_err(|_| ())?)
            .ok_or(())?;
        let column = range
            .start()
            .checked_sub(line.raw_offset)
            .and_then(|offset| offset.checked_add(1))
            .ok_or(())?;
        DiagnosticLineColumn::new(line_number, column).map_err(|_| ())
    }

    fn finish(self, context: &mut ParseContext<'session, '_>) -> ParseResult<()> {
        self.require_bom_diagnostic(context)?;
        if self.next == self.replacements.len() {
            return Ok(());
        }
        Err(context.descriptor_contract_failure("text-input-replacement-unclassified"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextConformanceViolationKind {
    MissingTextProfile,
    UnsupportedSourceEncoding,
    DecodingModeNotDeclared,
    ForbiddenBom,
    InvalidUtf8,
    UnsupportedNewline,
    ForbiddenControl,
    NonAscii,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextConformanceViolation {
    kind: TextConformanceViolationKind,
    raw_range: Option<DiagnosticByteRange>,
}

impl TextConformanceViolation {
    const fn without_range(kind: TextConformanceViolationKind) -> Self {
        Self {
            kind,
            raw_range: None,
        }
    }

    const fn at(kind: TextConformanceViolationKind, raw_range: DiagnosticByteRange) -> Self {
        Self {
            kind,
            raw_range: Some(raw_range),
        }
    }

    pub const fn kind(self) -> TextConformanceViolationKind {
        self.kind
    }

    pub const fn raw_range(self) -> Option<DiagnosticByteRange> {
        self.raw_range
    }
}

impl<'session, 'inv: 'session> ParseContext<'session, 'inv> {
    /// Conforms source text and lends its decoded views to one format callback.
    pub fn with_conformed_text_input<'source, T>(
        &mut self,
        source: DiagnosticSource<'source>,
        options: TextInputOptions,
        action: impl for<'input> FnOnce(
            &mut Self,
            &'input ConformedTextInput<'session>,
            &mut TextInputRecoveryTracker<'input, 'session>,
        ) -> ParseResult<T>,
    ) -> ParseResult<TextConformanceResult<T>> {
        self.poll()?;
        let _ = text_input_range(self, &source, options)?;
        let facts = match text_profile_facts(self.text_profile(), options.decoding_mode) {
            Ok(facts) => facts,
            Err(violation) => return Ok(Err(violation)),
        };
        with_conformed_text_facts(self, facts, source, options, action)
    }

    /// Creates an incremental cursor over physical records in the selected source range.
    pub fn text_input_record_cursor<'source>(
        &mut self,
        source: DiagnosticSource<'source>,
        options: TextInputOptions,
    ) -> ParseResult<TextConformanceResult<TextInputRecordCursor<'session, 'source>>> {
        self.poll()?;
        let _ = text_input_range(self, &source, options)?;
        let facts = match text_profile_facts(self.text_profile(), options.decoding_mode) {
            Ok(facts) => facts,
            Err(violation) => return Ok(Err(violation)),
        };
        TextInputRecordCursor::new(self, facts, source, options).map(Ok)
    }
}

fn with_conformed_text_facts<'session, 'inv: 'session, 'source, T>(
    context: &mut ParseContext<'session, 'inv>,
    facts: TextProfileFacts,
    source: DiagnosticSource<'source>,
    options: TextInputOptions,
    action: impl for<'input> FnOnce(
        &mut ParseContext<'session, 'inv>,
        &'input ConformedTextInput<'session>,
        &mut TextInputRecoveryTracker<'input, 'session>,
    ) -> ParseResult<T>,
) -> ParseResult<TextConformanceResult<T>> {
    let bytes = text_input_bytes(context, &source, options)?;
    let primary_source = context.diagnostic_source_is_primary(&source);
    let input = match conform_text_input(context, &facts, bytes, options, primary_source)? {
        Ok(input) => input,
        Err(violation) => return Ok(Err(violation)),
    };
    let mut recoveries = TextInputRecoveryTracker {
        issuer: context.session_issuer(),
        source: DiagnosticSource::new(source.authority().clone(), source.path(), source.bytes()),
        line_number_base: input.line_number_base,
        line_starts: input.line_starts.as_slice(),
        pending_bom_diagnostic: input.bom().filter(|bom| bom.requires_diagnostic()),
        replacements: input.replacements.as_slice(),
        next: 0,
    };
    let value = action(context, &input, &mut recoveries)?;
    recoveries.finish(context)?;
    Ok(Ok(value))
}

fn text_input_bytes<'source>(
    context: &ParseContext<'_, '_>,
    source: &'source DiagnosticSource<'_>,
    options: TextInputOptions,
) -> ParseResult<&'source [u8]> {
    let range = text_input_range(context, source, options)?;
    source.bytes().get(range).ok_or_else(|| {
        context.descriptor_contract_failure("text-input-source-offset-out-of-bounds")
    })
}

fn text_input_range(
    context: &ParseContext<'_, '_>,
    source: &DiagnosticSource<'_>,
    options: TextInputOptions,
) -> ParseResult<Range<usize>> {
    let start = usize::try_from(options.raw_base).map_err(|_| {
        context.descriptor_contract_failure("text-input-source-offset-out-of-bounds")
    })?;
    let end = match options.raw_end {
        Some(raw_end) => usize::try_from(raw_end).map_err(|_| {
            context.descriptor_contract_failure("text-input-source-offset-out-of-bounds")
        })?,
        None => source.bytes().len(),
    };
    if start > end || end > source.bytes().len() {
        return Err(context.descriptor_contract_failure("text-input-source-offset-out-of-bounds"));
    }
    Ok(start..end)
}

fn conform_text_input<'session>(
    context: &mut ParseContext<'session, '_>,
    facts: &TextProfileFacts,
    bytes: &[u8],
    options: TextInputOptions,
    primary_source: bool,
) -> ParseResult<TextConformanceResult<ConformedTextInput<'session>>> {
    let raw_len = usize_to_u64(context, bytes.len(), options.resource)?;
    let raw_limit = options.raw_limit.unwrap_or(TextRawLimit {
        resource: options.resource,
        limit: context.limits().max_primary_asset_bytes,
    });
    context.enforce_resource_limit(raw_limit.resource, raw_len, raw_limit.limit)?;

    let plan = match plan_text_input(context, facts, bytes, options) {
        Ok(plan) => plan,
        Err(TextInputScanError::Scope(failure)) => return Err(failure),
        Err(TextInputScanError::Violation(violation)) => return Ok(Err(violation)),
    };
    build_text_input(context, facts, bytes, options, plan, primary_source).map(Ok)
}

pub(crate) fn check_text_input_conformance(
    profile: &TextProfile,
    bytes: &[u8],
    decoding_mode: TextDecodingMode,
) -> TextConformanceResult<()> {
    let facts = text_profile_facts(Some(profile), decoding_mode)?;
    check_text_input_units(&facts, bytes, decoding_mode)
}

fn text_profile_facts(
    profile: Option<&TextProfile>,
    decoding_mode: TextDecodingMode,
) -> TextConformanceResult<TextProfileFacts> {
    let Some(profile) = profile else {
        return Err(TextConformanceViolation::without_range(
            TextConformanceViolationKind::MissingTextProfile,
        ));
    };
    if !profile
        .source_encodings()
        .any(|encoding| encoding == TextSourceEncoding::Utf8)
    {
        return Err(TextConformanceViolation::without_range(
            TextConformanceViolationKind::UnsupportedSourceEncoding,
        ));
    }
    if !profile.allows_decoding_mode(decoding_mode) {
        return Err(TextConformanceViolation::without_range(
            TextConformanceViolationKind::DecodingModeNotDeclared,
        ));
    }
    Ok(TextProfileFacts::new(profile))
}

fn check_text_input_units(
    facts: &TextProfileFacts,
    bytes: &[u8],
    decoding_mode: TextDecodingMode,
) -> TextConformanceResult<()> {
    let mut offset = 0usize;
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        if facts.bom_policy == TextBomPolicy::Forbidden {
            return Err(TextConformanceViolation::at(
                TextConformanceViolationKind::ForbiddenBom,
                detection_raw_range(0, 3),
            ));
        }
        offset = 3;
    }

    while offset < bytes.len() {
        match classify_text_unit(facts, decoding_mode, bytes, offset) {
            TextUnit::Valid { raw_len, .. } | TextUnit::Replacement { raw_len } => {
                offset += raw_len;
            }
            TextUnit::Violation { kind, raw_len } => {
                return Err(TextConformanceViolation::at(
                    kind,
                    detection_raw_range(offset, offset + raw_len),
                ));
            }
        }
    }
    Ok(())
}

fn detection_raw_range(start: usize, end: usize) -> DiagnosticByteRange {
    let start = u64::try_from(start).expect("bounded detector byte offset must fit in u64");
    let end = u64::try_from(end).expect("bounded detector byte offset must fit in u64");
    DiagnosticByteRange::new(start, end).expect("ordered detector byte range must be valid")
}

#[derive(Debug, Clone, Copy)]
struct TextProfileFacts {
    bom_policy: TextBomPolicy,
    lexical_mode: TextLexicalMode,
    control_policy: TextControlPolicy,
    allow_lf: bool,
    allow_crlf: bool,
    allow_cr: bool,
}

impl TextProfileFacts {
    fn new(profile: &TextProfile) -> Self {
        let mut facts = Self {
            bom_policy: profile.bom_policy(),
            lexical_mode: profile.lexical_mode(),
            control_policy: profile.control_policy(),
            allow_lf: false,
            allow_crlf: false,
            allow_cr: false,
        };
        for newline in profile.newlines() {
            match newline {
                TextNewline::Lf => facts.allow_lf = true,
                TextNewline::CrLf => facts.allow_crlf = true,
                TextNewline::Cr => facts.allow_cr = true,
            }
        }
        facts
    }

    const fn allows_newline(self, newline: TextNewline) -> bool {
        match newline {
            TextNewline::Lf => self.allow_lf,
            TextNewline::CrLf => self.allow_crlf,
            TextNewline::Cr => self.allow_cr,
        }
    }
}

#[derive(Debug)]
struct TextInputPlan {
    input_start: usize,
    decoded_len: usize,
    line_starts: InitialMeteredVecPlan,
    replacements: InitialMeteredVecPlan,
    line_index_limit_dirty: bool,
    bom: Option<TextInputBom>,
}

#[derive(Debug, Default)]
struct InitialMeteredVecPlan {
    len: usize,
    capacity: usize,
    envelope_bytes: u64,
}

impl InitialMeteredVecPlan {
    fn add<T>(
        &mut self,
        context: &ParseContext<'_, '_>,
        resource: &'static str,
    ) -> ParseResult<bool> {
        let len = checked_add_usize(context, self.len, 1, resource)?;
        if len <= self.capacity {
            self.len = len;
            return Ok(false);
        }

        let replacement_plan = metered_vec_replacement_plan::<T>(0, 0, len)
            .map_err(|_| context.resource_limit_exceeded(resource, u64::MAX))?;
        self.len = len;
        self.capacity = replacement_plan.envelope_capacity();
        self.envelope_bytes = replacement_plan
            .envelope_delta_bytes()
            .map_err(|_| context.resource_limit_exceeded(resource, u64::MAX))?;
        Ok(true)
    }
}

#[derive(Debug)]
enum TextInputScanError {
    Scope(ParseFailure),
    Violation(TextConformanceViolation),
}

impl From<ParseFailure> for TextInputScanError {
    fn from(failure: ParseFailure) -> Self {
        Self::Scope(failure)
    }
}

struct TextPlanCursor {
    offset: usize,
    line_len: usize,
}

fn scan_text_plan_chunk(
    context: &ParseContext<'_, '_>,
    facts: &TextProfileFacts,
    bytes: &[u8],
    options: TextInputOptions,
    plan: &mut TextInputPlan,
    cursor: &mut TextPlanCursor,
    chunk_end: usize,
) -> ParseResult<TextConformanceResult<()>> {
    while cursor.offset < chunk_end {
        let ascii_len = ascii_content_len(facts, &bytes[cursor.offset..chunk_end]);
        let unit = if ascii_len == 0 {
            classify_text_unit(facts, options.decoding_mode, bytes, cursor.offset)
        } else {
            TextUnit::Valid {
                raw_len: ascii_len,
                newline: None,
            }
        };
        let unit_end = checked_add_usize(context, cursor.offset, unit.raw_len(), options.resource)?;
        match unit {
            TextUnit::Valid { raw_len, newline } => {
                plan.decoded_len =
                    checked_add_usize(context, plan.decoded_len, raw_len, options.resource)?;
                enforce_usize_limit(
                    context,
                    plan.decoded_len,
                    options.decoded_resource,
                    context.limits().max_decoded_utf8_bytes,
                )?;
                if newline.is_some() {
                    enforce_usize_limit(
                        context,
                        cursor.line_len,
                        options.line_resource,
                        context.limits().max_line_bytes as u64,
                    )?;
                    if unit_end < bytes.len() {
                        plan.line_index_limit_dirty |= plan
                            .line_starts
                            .add::<TextInputLineStart>(context, options.line_index_resource)?;
                    }
                    enforce_line_index_limit(context, plan, options)?;
                    cursor.line_len = 0;
                } else {
                    cursor.line_len =
                        checked_add_usize(context, cursor.line_len, raw_len, options.resource)?;
                }
            }
            TextUnit::Replacement { .. } => {
                plan.decoded_len = checked_add_usize(
                    context,
                    plan.decoded_len,
                    '\u{fffd}'.len_utf8(),
                    options.resource,
                )?;
                enforce_usize_limit(
                    context,
                    plan.decoded_len,
                    options.decoded_resource,
                    context.limits().max_decoded_utf8_bytes,
                )?;
                plan.line_index_limit_dirty |= plan
                    .replacements
                    .add::<TextInputReplacement>(context, options.line_index_resource)?;
                cursor.line_len = checked_add_usize(
                    context,
                    cursor.line_len,
                    '\u{fffd}'.len_utf8(),
                    options.resource,
                )?;
                enforce_line_index_limit(context, plan, options)?;
            }
            TextUnit::Violation { kind, .. } => {
                return Ok(Err(TextConformanceViolation::at(
                    kind,
                    raw_range_parse(context, options, cursor.offset, unit_end)?,
                )));
            }
        }
        cursor.offset = unit_end;
    }
    Ok(Ok(()))
}

fn plan_text_input(
    context: &mut ParseContext<'_, '_>,
    facts: &TextProfileFacts,
    bytes: &[u8],
    options: TextInputOptions,
) -> Result<TextInputPlan, TextInputScanError> {
    let mut plan = TextInputPlan {
        input_start: 0,
        decoded_len: 0,
        line_starts: InitialMeteredVecPlan::default(),
        replacements: InitialMeteredVecPlan::default(),
        line_index_limit_dirty: false,
        bom: None,
    };
    let mut cursor = TextPlanCursor {
        offset: 0,
        line_len: 0,
    };
    let mut chunk_start = 0;
    let mut admitted_end = 0;
    while chunk_start < bytes.len() {
        let next_admitted_end = chunk_start
            .saturating_add(TEXT_INPUT_WORK_CHUNK_BYTES)
            .min(bytes.len());
        context.charge(
            ImportWorkClass::DecodeWork,
            (next_admitted_end - admitted_end) as u64,
        )?;
        admitted_end = next_admitted_end;
        let chunk_end = text_chunk_end(bytes, chunk_start);
        if chunk_start == 0 {
            if options.raw_base == 0 && bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
                let raw_range = raw_range_parse(context, options, 0, 3)?;
                if facts.bom_policy == TextBomPolicy::Forbidden {
                    return Err(TextInputScanError::Violation(TextConformanceViolation::at(
                        TextConformanceViolationKind::ForbiddenBom,
                        raw_range,
                    )));
                }
                plan.input_start = 3;
                plan.bom = Some(TextInputBom::new(
                    raw_range,
                    facts.bom_policy == TextBomPolicy::AcceptedWithDiagnostic,
                ));
                cursor.offset = 3;
            }
            if plan.input_start < bytes.len() {
                plan.line_index_limit_dirty = plan
                    .line_starts
                    .add::<TextInputLineStart>(context, options.line_index_resource)?;
            }
        }
        if let Err(violation) = scan_text_plan_chunk(
            context,
            facts,
            bytes,
            options,
            &mut plan,
            &mut cursor,
            chunk_end,
        )? {
            return Err(TextInputScanError::Violation(violation));
        }
        #[cfg(test)]
        tests::scanned_chunk(tests::ScanPass::Planning, chunk_end);
        chunk_start = chunk_end;
    }
    context.poll()?;
    enforce_usize_limit(
        context,
        cursor.line_len,
        options.line_resource,
        context.limits().max_line_bytes as u64,
    )?;
    enforce_line_index_limit(context, &mut plan, options)?;
    Ok(plan)
}

fn build_text_input<'session>(
    context: &mut ParseContext<'session, '_>,
    facts: &TextProfileFacts,
    bytes: &[u8],
    options: TextInputOptions,
    plan: TextInputPlan,
    primary_source: bool,
) -> ParseResult<ConformedTextInput<'session>> {
    let mut line_starts = context.vec(options.line_index_resource);
    line_starts.class = ImportStorageClass::LineIndex;
    context.reserve(&mut line_starts, plan.line_starts.len)?;
    let mut replacements = context.vec(options.line_index_resource);
    replacements.class = ImportStorageClass::LineIndex;
    context.reserve(&mut replacements, plan.replacements.len)?;
    let mut text = context.decoded_text(plan.decoded_len, options.decoded_resource)?;
    let raw_start = raw_offset(context, options, plan.input_start)?;
    let raw_end = raw_offset(context, options, bytes.len())?;
    if plan.line_starts.len != 0 {
        context.push(
            &mut line_starts,
            TextInputLineStart {
                raw_offset: raw_start,
                decoded_offset: 0,
                replacement_index: 0,
            },
        )?;
    }
    let mut offset = plan.input_start;
    let mut chunk_start = 0;
    let mut admitted_end = 0;
    while chunk_start < bytes.len() {
        let next_admitted_end = chunk_start
            .saturating_add(TEXT_INPUT_WORK_CHUNK_BYTES)
            .min(bytes.len());
        context.charge(
            ImportWorkClass::DecodeWork,
            (next_admitted_end - admitted_end) as u64,
        )?;
        admitted_end = next_admitted_end;
        let chunk_end = text_chunk_end(bytes, chunk_start);
        let mut valid_run_start = offset;
        while offset < chunk_end {
            let ascii_len = ascii_content_len(facts, &bytes[offset..chunk_end]);
            let unit = if ascii_len == 0 {
                TextEmission::read(bytes, offset)
            } else {
                TextEmission::Valid {
                    raw_len: ascii_len,
                    newline: false,
                }
            };
            let unit_end = checked_add_usize(context, offset, unit.raw_len(), options.resource)?;
            match unit {
                TextEmission::Valid { newline, .. } => {
                    if newline {
                        append_valid_run(context, &mut text, bytes, valid_run_start, unit_end)?;
                        if unit_end < bytes.len() {
                            let raw_offset = raw_offset(context, options, unit_end)?;
                            line_starts.try_push_reserved(TextInputLineStart {
                                raw_offset,
                                decoded_offset: text.len(),
                                replacement_index: replacements.len(),
                            })?;
                        }
                        valid_run_start = unit_end;
                    }
                }
                TextEmission::Replacement { .. } => {
                    append_valid_run(context, &mut text, bytes, valid_run_start, offset)?;
                    let raw_range = raw_range_parse(context, options, offset, unit_end)?;
                    let decoded_start = text.len();
                    text.try_push_str_reserved("\u{fffd}")?;
                    let decoded_end = text.len();
                    replacements.try_push_reserved(TextInputReplacement::new(
                        raw_range,
                        decoded_start,
                        decoded_end,
                    ))?;
                    valid_run_start = unit_end;
                }
            }
            offset = unit_end;
        }
        append_valid_run(context, &mut text, bytes, valid_run_start, offset)?;
        #[cfg(test)]
        tests::scanned_chunk(tests::ScanPass::Building, chunk_end);
        chunk_start = chunk_end;
    }
    let text = context.finish_decoded(text)?;
    if line_starts.len() != plan.line_starts.len || replacements.len() != plan.replacements.len {
        return Err(context.descriptor_contract_failure("text-input-plan-count-mismatch"));
    }
    Ok(ConformedTextInput {
        text,
        bom: plan.bom,
        raw_start,
        raw_end,
        line_number_base: options.line_number_base,
        primary_source,
        line_starts,
        replacements,
    })
}

fn append_valid_run(
    context: &ParseContext<'_, '_>,
    text: &mut MeteredDecodedText<'_>,
    bytes: &[u8],
    start: usize,
    end: usize,
) -> ParseResult<()> {
    if start == end {
        return Ok(());
    }
    let chunk = bytes
        .get(start..end)
        .ok_or_else(|| context.descriptor_contract_failure("text-input-copy-range-invalid"))?;
    let decoded = std::str::from_utf8(chunk)
        .map_err(|_| context.descriptor_contract_failure("text-input-copy-utf8-invalid"))?;
    // The caller has admitted this block and reserved its exact output capacity.
    text.try_push_str_reserved(decoded)
}

fn ascii_content_len(facts: &TextProfileFacts, bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|&&byte| {
            byte.is_ascii() && (!byte.is_ascii_control() || horizontal_tab_allowed(facts, byte))
        })
        .count()
}

/// Navigation over the same immutable input already accepted by the private planning pass.
/// Construction still validates actual output lengths, ranges and capacity separately.
#[derive(Debug, Clone, Copy)]
enum TextEmission {
    Valid { raw_len: usize, newline: bool },
    Replacement { raw_len: usize },
}

impl TextEmission {
    fn read(bytes: &[u8], offset: usize) -> Self {
        if let Some((_, raw_len)) = newline_at(bytes, offset) {
            return Self::Valid {
                raw_len,
                newline: true,
            };
        }
        if bytes.get(offset).is_some_and(u8::is_ascii) {
            return Self::Valid {
                raw_len: 1,
                newline: false,
            };
        }
        match classify_utf8_unit(bytes, offset) {
            Utf8Unit::Valid(raw_len) => Self::Valid {
                raw_len,
                newline: false,
            },
            Utf8Unit::Invalid(raw_len) => Self::Replacement { raw_len },
        }
    }

    const fn raw_len(self) -> usize {
        match self {
            Self::Valid { raw_len, .. } | Self::Replacement { raw_len } => raw_len,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum TextUnit {
    Valid {
        raw_len: usize,
        newline: Option<TextNewline>,
    },
    Replacement {
        raw_len: usize,
    },
    Violation {
        kind: TextConformanceViolationKind,
        raw_len: usize,
    },
}

impl TextUnit {
    const fn raw_len(self) -> usize {
        match self {
            Self::Valid { raw_len, .. }
            | Self::Replacement { raw_len }
            | Self::Violation { raw_len, .. } => raw_len,
        }
    }
}

fn classify_text_unit(
    facts: &TextProfileFacts,
    decoding_mode: TextDecodingMode,
    bytes: &[u8],
    offset: usize,
) -> TextUnit {
    let Some(&byte) = bytes.get(offset) else {
        return TextUnit::Violation {
            kind: TextConformanceViolationKind::InvalidUtf8,
            raw_len: 1,
        };
    };
    if let Some((newline, raw_len)) = newline_at(bytes, offset) {
        return if facts.allows_newline(newline) {
            TextUnit::Valid {
                raw_len,
                newline: Some(newline),
            }
        } else {
            TextUnit::Violation {
                kind: TextConformanceViolationKind::UnsupportedNewline,
                raw_len,
            }
        };
    }
    if byte.is_ascii() {
        if byte.is_ascii_control() && !horizontal_tab_allowed(facts, byte) {
            return TextUnit::Violation {
                kind: TextConformanceViolationKind::ForbiddenControl,
                raw_len: 1,
            };
        }
        return TextUnit::Valid {
            raw_len: 1,
            newline: None,
        };
    }

    match classify_utf8_unit(bytes, offset) {
        Utf8Unit::Valid(raw_len) => {
            if facts.lexical_mode == TextLexicalMode::AsciiOnly {
                return TextUnit::Violation {
                    kind: TextConformanceViolationKind::NonAscii,
                    raw_len: 1,
                };
            }
            let Some(unit) = bytes.get(offset..offset.saturating_add(raw_len)) else {
                return TextUnit::Violation {
                    kind: TextConformanceViolationKind::InvalidUtf8,
                    raw_len,
                };
            };
            let Ok(text) = std::str::from_utf8(unit) else {
                return TextUnit::Violation {
                    kind: TextConformanceViolationKind::InvalidUtf8,
                    raw_len,
                };
            };
            let Some(character) = text.chars().next() else {
                return TextUnit::Violation {
                    kind: TextConformanceViolationKind::InvalidUtf8,
                    raw_len,
                };
            };
            if character.is_control() {
                return TextUnit::Violation {
                    kind: TextConformanceViolationKind::ForbiddenControl,
                    raw_len,
                };
            }
            TextUnit::Valid {
                raw_len,
                newline: None,
            }
        }
        Utf8Unit::Invalid(raw_len) => {
            if decoding_mode == TextDecodingMode::ReplaceInvalidUtf8 {
                TextUnit::Replacement { raw_len }
            } else {
                TextUnit::Violation {
                    kind: TextConformanceViolationKind::InvalidUtf8,
                    raw_len,
                }
            }
        }
    }
}

fn newline_at(bytes: &[u8], offset: usize) -> Option<(TextNewline, usize)> {
    match bytes.get(offset).copied()? {
        b'\r' if bytes.get(offset.saturating_add(1)) == Some(&b'\n') => {
            Some((TextNewline::CrLf, 2))
        }
        b'\r' => Some((TextNewline::Cr, 1)),
        b'\n' => Some((TextNewline::Lf, 1)),
        _ => None,
    }
}

const fn horizontal_tab_allowed(facts: &TextProfileFacts, byte: u8) -> bool {
    matches!(facts.control_policy, TextControlPolicy::AllowHorizontalTab) && byte == b'\t'
}

#[derive(Debug, Clone, Copy)]
enum Utf8Unit {
    Valid(usize),
    Invalid(usize),
}

fn classify_utf8_unit(bytes: &[u8], offset: usize) -> Utf8Unit {
    let Some(chunk) = bytes.get(offset..) else {
        return Utf8Unit::Invalid(1);
    };
    let Some(&lead) = chunk.first() else {
        return Utf8Unit::Invalid(1);
    };
    let (width, second_min, second_max) = match lead {
        0xc2..=0xdf => (2, 0x80, 0xbf),
        0xe0 => (3, 0xa0, 0xbf),
        0xe1..=0xec | 0xee..=0xef => (3, 0x80, 0xbf),
        0xed => (3, 0x80, 0x9f),
        0xf0 => (4, 0x90, 0xbf),
        0xf1..=0xf3 => (4, 0x80, 0xbf),
        0xf4 => (4, 0x80, 0x8f),
        _ => return Utf8Unit::Invalid(1),
    };
    let Some(&second) = chunk.get(1) else {
        return Utf8Unit::Invalid(1);
    };
    if !(second_min..=second_max).contains(&second) {
        return Utf8Unit::Invalid(1);
    }
    if width == 2 {
        return Utf8Unit::Valid(2);
    }
    let Some(&third) = chunk.get(2) else {
        return Utf8Unit::Invalid(2);
    };
    if !is_utf8_continuation(third) {
        return Utf8Unit::Invalid(2);
    }
    if width == 3 {
        return Utf8Unit::Valid(3);
    }
    let Some(&fourth) = chunk.get(3) else {
        return Utf8Unit::Invalid(3);
    };
    if !is_utf8_continuation(fourth) {
        return Utf8Unit::Invalid(3);
    }
    Utf8Unit::Valid(4)
}

const fn is_utf8_continuation(byte: u8) -> bool {
    byte & 0xc0 == 0x80
}

/// Keeps UTF-8 units and CRLF pairs within one admitted byte block.
fn text_chunk_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start
        .saturating_add(TEXT_INPUT_WORK_CHUNK_BYTES)
        .min(bytes.len());
    if end == bytes.len() {
        return end;
    }
    if bytes[end - 1] == b'\r' {
        end -= 1;
    }
    // Defer possible incomplete UTF-8 units without reading past the admitted bytes.
    let tail_start = end.saturating_sub(3).max(start);
    for (relative, &byte) in bytes[tail_start..end].iter().enumerate() {
        let offset = tail_start + relative;
        let width = match byte {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => 1,
        };
        if offset.saturating_add(width) > end {
            end = offset;
            break;
        }
    }
    end
}

fn enforce_usize_limit(
    context: &ParseContext<'_, '_>,
    value: usize,
    resource: &'static str,
    limit: u64,
) -> ParseResult<()> {
    if u64::try_from(value).is_ok_and(|attempted| attempted <= limit) {
        return Ok(());
    }
    Err(context.resource_limit_exceeded(resource, limit))
}

fn enforce_line_index_limit(
    context: &ParseContext<'_, '_>,
    plan: &mut TextInputPlan,
    options: TextInputOptions,
) -> ParseResult<()> {
    if !plan.line_index_limit_dirty {
        return Ok(());
    }
    let Some(bytes) = plan
        .line_starts
        .envelope_bytes
        .checked_add(plan.replacements.envelope_bytes)
    else {
        return Err(context.resource_limit_exceeded(options.line_index_resource, u64::MAX));
    };
    let limit = context.limits().max_line_index_bytes;
    if bytes > limit {
        return Err(context.resource_limit_exceeded(options.line_index_resource, limit));
    }
    plan.line_index_limit_dirty = false;
    Ok(())
}

fn raw_range_parse(
    context: &ParseContext<'_, '_>,
    options: TextInputOptions,
    start: usize,
    end: usize,
) -> ParseResult<DiagnosticByteRange> {
    let start = raw_offset(context, options, start)?;
    let end = raw_offset(context, options, end)?;
    DiagnosticByteRange::new(start, end)
        .map_err(|_| context.descriptor_contract_failure("text-input-raw-range-invalid"))
}

fn raw_offset(
    context: &ParseContext<'_, '_>,
    options: TextInputOptions,
    offset: usize,
) -> ParseResult<u64> {
    let offset = usize_to_u64(context, offset, options.resource)?;
    options
        .raw_base
        .checked_add(offset)
        .ok_or_else(|| context.resource_limit_exceeded(options.resource, u64::MAX))
}

fn checked_add_usize(
    context: &ParseContext<'_, '_>,
    left: usize,
    right: usize,
    resource: &'static str,
) -> ParseResult<usize> {
    left.checked_add(right)
        .ok_or_else(|| context.resource_limit_exceeded(resource, u64::MAX))
}

fn usize_to_u64(
    context: &ParseContext<'_, '_>,
    value: usize,
    resource: &'static str,
) -> ParseResult<u64> {
    u64::try_from(value).map_err(|_| context.resource_limit_exceeded(resource, u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authoring::{Presence, StaticSceneBuilder};
    use crate::{
        CapabilityStatus, ConformancePolicy, DetectionOutcome, DetectionResult, DetectionScope,
        Format, FormatCapability, FormatDescriptor, FormatEncoding, ImportCause,
        ImportConfigOverlay, ImportDimension, ImportFailure, ImportLossKind,
        ImportOperationControl, ImportRequest, ImportRequestLayer, LossPolicy, OptionCompileLimits,
        ReadConfidence, ReadHint, RegistryBuildLimits, RegistryBuilder, ResourceLimits,
        ResourceLimitsOverlay, ScopeAbortCause, TextHardCaps,
    };
    use baozi_core::FormatId;
    use baozi_io::AssetPath;
    use baozi_operation::{CancellationToken, ControlCause};
    use std::cell::RefCell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum ScanPass {
        Planning,
        Building,
    }

    struct ScanProbe {
        pass: ScanPass,
        token: CancellationToken,
        endpoints: Vec<usize>,
    }

    thread_local! {
        static SCAN_PROBE: RefCell<Option<ScanProbe>> = const { RefCell::new(None) };
    }

    struct ScanProbeGuard;

    impl ScanProbeGuard {
        fn install(pass: ScanPass, token: CancellationToken) -> Self {
            SCAN_PROBE.with(|slot| {
                assert!(slot.borrow().is_none());
                *slot.borrow_mut() = Some(ScanProbe {
                    pass,
                    token,
                    endpoints: Vec::new(),
                });
            });
            Self
        }

        fn endpoints(&self) -> Vec<usize> {
            SCAN_PROBE.with(|slot| slot.borrow().as_ref().unwrap().endpoints.clone())
        }
    }

    impl Drop for ScanProbeGuard {
        fn drop(&mut self) {
            SCAN_PROBE.with(|slot| *slot.borrow_mut() = None);
        }
    }

    pub(super) fn scanned_chunk(pass: ScanPass, completed: usize) {
        SCAN_PROBE.with(|slot| {
            let mut slot = slot.borrow_mut();
            if let Some(probe) = slot.as_mut()
                && probe.pass == pass
            {
                probe.endpoints.push(completed);
                probe.token.cancel();
            }
        });
    }

    struct TextImporter {
        profile: TextProfile,
        parse: fn(&mut ParseContext<'_, '_>) -> ParseResult<()>,
    }

    impl Format for TextImporter {
        type Options = crate::NoFormatOptions;

        fn compile_defaults(
            &self,
            scope: &mut crate::RegistryBuildScope<'_>,
        ) -> Result<crate::CompiledOptions<Self::Options>, crate::OptionCompileError> {
            crate::NoFormatOptions::compile_defaults(scope)
        }

        fn descriptor(&self) -> FormatDescriptor {
            FormatDescriptor::builder(
                FormatId::new("dev.baozi.test.direct-text").unwrap(),
                "Direct Text Input",
            )
            .extensions(["txt"])
            .encoding(FormatEncoding::Text)
            .text_profile(self.profile.clone())
            .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
            .build()
            .unwrap()
        }

        fn detect(
            &self,
            _probe: &crate::Probe<'_>,
            _hint: &ReadHint,
            _scope: &mut DetectionScope<'_, '_>,
        ) -> DetectionResult<DetectionOutcome> {
            Ok(DetectionOutcome::Match(ReadConfidence::Certain))
        }

        fn parse(
            &self,
            _options: &Self::Options,
            context: &mut ParseContext<'_, '_>,
        ) -> ParseResult<()> {
            (self.parse)(context)?;
            context.submit(StaticSceneBuilder::new(Presence::Present(&[]), &[]))
        }
    }

    fn profile(bom_policy: TextBomPolicy, lexical_mode: TextLexicalMode) -> TextProfile {
        TextProfile::builder(TextHardCaps::new(65_536, 65_536, 65_536, 65_536, 65_536).unwrap())
            .source_encodings([TextSourceEncoding::Utf8])
            .bom_policy(bom_policy)
            .newlines([TextNewline::Lf, TextNewline::CrLf, TextNewline::Cr])
            .lexical_mode(lexical_mode)
            .decoding_modes(
                [
                    TextDecodingMode::RejectInvalid,
                    TextDecodingMode::ReplaceInvalidUtf8,
                ]
                .into_iter()
                .filter(|mode| {
                    lexical_mode != TextLexicalMode::AsciiOnly
                        || *mode == TextDecodingMode::RejectInvalid
                }),
            )
            .control_policy(TextControlPolicy::AllowHorizontalTab)
            .build()
            .unwrap()
    }

    fn request(
        parse: fn(&mut ParseContext<'_, '_>) -> ParseResult<()>,
        profile: TextProfile,
        limits: ResourceLimits,
        recovery: bool,
    ) -> crate::ImportPlan {
        let mut registry = RegistryBuilder::new();
        registry.register(TextImporter { profile, parse }).unwrap();
        let config = ImportConfigOverlay::default()
            .with_resource_limits(ResourceLimitsOverlay::from_limits(limits))
            .with_conformance_policy(if recovery {
                ConformancePolicy::AllowDeclaredRecovery
            } else {
                ConformancePolicy::Strict
            })
            .with_loss_policy(if recovery {
                LossPolicy::preserve_or_fail().allow(ImportLossKind::FormatRecovery)
            } else {
                LossPolicy::preserve_or_fail()
            });
        registry
            .freeze(RegistryBuildLimits::default())
            .unwrap()
            .plan(
                &ImportRequest::new().with_caller_layer(ImportRequestLayer::new(config)),
                OptionCompileLimits::default(),
            )
            .unwrap()
    }

    fn text_options(mode: TextDecodingMode) -> TextInputOptions {
        TextInputOptions::new(mode, "test-text")
            .with_decoded_resource("test-decoded")
            .with_line_resource("test-line")
            .with_line_index_resource("test-line-index")
    }

    fn read_failure(plan: &crate::ImportPlan, bytes: &[u8]) -> ImportFailure {
        plan.read_bytes(
            AssetPath::new("input.txt").unwrap(),
            bytes,
            ImportOperationControl::default(),
        )
        .expect_err("the fixture must reject text input")
        .into_operation_failure()
        .expect("the fixture must initialize the import session")
    }

    fn assert_storage_released(failure: &ImportFailure) {
        assert_eq!(failure.ledger().current_live_bytes(), 0);
        assert_eq!(failure.ledger().active_reservations(), 0);
        assert_eq!(failure.ledger().committed_scene_publications(), 0);
    }

    #[test]
    fn mixed_text_preserves_bom_newlines_replacements_and_borrowed_line_views() {
        let plan = request(
            |context| {
                context
                    .with_conformed_text_input(
                        context.diagnostic_source(),
                        text_options(TextDecodingMode::ReplaceInvalidUtf8),
                        |context, input, recoveries| {
                            assert_eq!(input.text(), "a\t\u{1f4a9}\r\nb\u{fffd}z\rc\n");
                            let bom = input.bom().unwrap();
                            assert_eq!(bom.raw_range(), DiagnosticByteRange::new(0, 3).unwrap());
                            assert!(bom.requires_diagnostic());
                            recoveries.record_bom_diagnostic(
                                context,
                                bom,
                                DiagnosticCode::new("test.text.bom").unwrap(),
                                format_args!("accepted BOM"),
                            )?;
                            let lines = input.lines().collect::<Vec<_>>();
                            assert_eq!(lines.len(), 3);
                            for (line, (number, text, raw_start, raw_end, record_end, newline)) in
                                lines.iter().zip([
                                    (1, "a\t\u{1f4a9}", 3, 9, 11, TextNewline::CrLf),
                                    (2, "b\u{fffd}z", 11, 15, 16, TextNewline::Cr),
                                    (3, "c", 16, 17, 18, TextNewline::Lf),
                                ])
                            {
                                assert_eq!(line.number(), number);
                                assert_eq!(line.text(), text);
                                assert_eq!(
                                    line.raw_content_range(),
                                    DiagnosticByteRange::new(raw_start, raw_end).unwrap()
                                );
                                assert_eq!(
                                    line.raw_record_range(),
                                    DiagnosticByteRange::new(raw_start, record_end).unwrap()
                                );
                                assert_eq!(line.newline(), Some(newline));
                                let view = &input.text()[line.decoded_content_range()];
                                assert!(std::ptr::eq(line.text(), view));
                                for replacement in line.replacements() {
                                    assert_eq!(
                                        replacement.raw_range(),
                                        DiagnosticByteRange::new(12, 14).unwrap()
                                    );
                                    assert_eq!(
                                        (replacement.decoded_start(), replacement.decoded_end()),
                                        (9, 12)
                                    );
                                    recoveries.record_format_recovery(
                                        context,
                                        replacement,
                                        DiagnosticCode::new("test.text.replaced").unwrap(),
                                        format_args!("replaced malformed UTF-8"),
                                    )?;
                                }
                            }
                            Ok(())
                        },
                    )?
                    .expect("the declared text policy must accept the fixture");
                Ok(())
            },
            profile(
                TextBomPolicy::AcceptedWithDiagnostic,
                TextLexicalMode::Utf8Document,
            ),
            ResourceLimits::default(),
            true,
        );
        let report = plan
            .read_bytes(
                AssetPath::new("mixed.txt").unwrap(),
                b"\xef\xbb\xbfa\t\xf0\x9f\x92\xa9\r\nb\xe2\x82z\rc\n",
                ImportOperationControl::default(),
            )
            .unwrap();
        assert_eq!(report.loss_evidence().len(), 1);
        assert_eq!(report.diagnostics().len(), 2);
    }

    #[test]
    fn block_boundaries_preserve_whole_utf8_malformed_prefixes_and_crlf() {
        let facts = TextProfileFacts::new(&profile(
            TextBomPolicy::Accepted,
            TextLexicalMode::Utf8Document,
        ));
        for special in [
            b"\r\n".as_slice(),
            b"\xc3\xa9",
            b"\xe2\x82\xac",
            b"\xf0\x9f\x92\xa9",
            b"\xf0\x9f\x92x",
        ] {
            for prefix in 1..special.len() {
                let start = TEXT_INPUT_WORK_CHUNK_BYTES - prefix;
                let mut bytes = vec![b'a'; start];
                bytes.extend_from_slice(special);
                bytes.extend_from_slice(b"tail");
                let end = text_chunk_end(&bytes, 0);
                let raw_len =
                    classify_text_unit(&facts, TextDecodingMode::ReplaceInvalidUtf8, &bytes, start)
                        .raw_len();
                assert!(end == start || end == TEXT_INPUT_WORK_CHUNK_BYTES);
                assert!(end <= start || start + raw_len <= end);
                assert!(end <= TEXT_INPUT_WORK_CHUNK_BYTES);
            }
        }
    }

    #[test]
    fn real_block_scans_preserve_long_text_and_source_offsets() {
        let plan = request(
            |context| {
                context
                    .with_conformed_text_input(
                        context.diagnostic_source(),
                        text_options(TextDecodingMode::ReplaceInvalidUtf8),
                        |context, input, recoveries| {
                            assert_eq!(
                                input.text(),
                                String::from_utf8_lossy(&context.primary_bytes()[3..]),
                            );
                            let lines = input.lines().collect::<Vec<_>>();
                            assert_eq!(lines.len(), 3);
                            for (line, (raw_start, raw_end, decoded_start, decoded_end)) in
                                lines.iter().zip([
                                    (3, 8192, 0, 8189),
                                    (8192, 8496, 8189, 8494),
                                    (8496, 9096, 8494, 9094),
                                ])
                            {
                                assert_eq!(
                                    line.raw_record_range(),
                                    DiagnosticByteRange::new(raw_start, raw_end).unwrap(),
                                );
                                assert_eq!(line.decoded_record_range(), decoded_start..decoded_end);
                                recoveries.discard_replacements(context, line.replacements())?;
                            }
                            let replacement = &lines[1].replacements()[0];
                            assert_eq!(
                                replacement.raw_range(),
                                DiagnosticByteRange::new(8492, 8494).unwrap(),
                            );
                            assert_eq!(
                                (replacement.decoded_start(), replacement.decoded_end()),
                                (8489, 8492),
                            );
                            Ok(())
                        },
                    )?
                    .unwrap();
                Ok(())
            },
            profile(TextBomPolicy::Accepted, TextLexicalMode::Utf8Document),
            ResourceLimits::default(),
            false,
        );
        let mut bytes = b"\xef\xbb\xbf".to_vec();
        bytes.extend_from_slice(&vec![b'a'; 4092]);
        bytes.extend_from_slice(b"\xf0\x9f\x92\xa9");
        bytes.extend_from_slice(&vec![b'b'; 4091]);
        bytes.extend_from_slice(b"\r\n");
        bytes.extend_from_slice(&vec![b'c'; 300]);
        bytes.extend_from_slice(b"\xe2\x82z\r");
        bytes.extend_from_slice(&vec![b'd'; 600]);
        plan.read_bytes(
            AssetPath::new("long.txt").unwrap(),
            &bytes,
            ImportOperationControl::default(),
        )
        .unwrap();
    }

    #[test]
    fn bom_interpretation_stays_at_source_zero_for_selected_ranges() {
        let plan = request(
            |context| {
                context
                    .with_conformed_text_input(
                        context.diagnostic_source(),
                        text_options(TextDecodingMode::RejectInvalid)
                            .with_raw_base(2)
                            .with_raw_end(7),
                        |_, input, _| {
                            assert!(input.bom().is_none());
                            assert_eq!(input.text(), "\u{feff}a\n");
                            let line = input.lines().next().unwrap();
                            assert_eq!(
                                line.raw_record_range(),
                                DiagnosticByteRange::new(2, 7).unwrap(),
                            );
                            Ok(())
                        },
                    )?
                    .unwrap();
                Ok(())
            },
            profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document),
            ResourceLimits::default(),
            false,
        );
        plan.read_bytes(
            AssetPath::new("selected.txt").unwrap(),
            b"__\xef\xbb\xbfa\n\xff",
            ImportOperationControl::default(),
        )
        .unwrap();
    }

    #[test]
    fn empty_and_bom_only_input_do_not_invent_lines() {
        let plan = request(
            |context| {
                context
                    .with_conformed_text_input(
                        context.diagnostic_source(),
                        text_options(TextDecodingMode::RejectInvalid),
                        |context, input, _| {
                            assert!(input.text().is_empty());
                            assert_eq!(input.lines().count(), 0);
                            assert_eq!(input.bom().is_some(), !context.primary_bytes().is_empty());
                            Ok(())
                        },
                    )?
                    .unwrap();
                Ok(())
            },
            profile(TextBomPolicy::Accepted, TextLexicalMode::Utf8Document),
            ResourceLimits::default(),
            false,
        );
        for bytes in [b"".as_slice(), b"\xef\xbb\xbf"] {
            plan.read_bytes(
                AssetPath::new("empty.txt").unwrap(),
                bytes,
                ImportOperationControl::default(),
            )
            .unwrap();
        }
    }

    #[test]
    fn record_cursor_stops_before_binary_suffix_and_keeps_absolute_ranges() {
        let plan = request(
            |context| {
                let mut cursor = context
                    .text_input_record_cursor(
                        context.diagnostic_source(),
                        text_options(TextDecodingMode::RejectInvalid),
                    )?
                    .unwrap();
                for (number, text, start, record_end) in [(1, "a", 0, 3), (2, "", 3, 4)] {
                    cursor
                        .with_next_record(context, |_context, input, _recoveries| {
                            let line = input.lines().next().unwrap();
                            assert_eq!((line.number(), line.text()), (number, text));
                            assert_eq!(
                                line.raw_record_range(),
                                DiagnosticByteRange::new(start, record_end).unwrap()
                            );
                            assert!(std::ptr::eq(
                                line.text(),
                                &input.text()[line.decoded_content_range()]
                            ));
                            Ok(())
                        })?
                        .unwrap()
                        .unwrap();
                }
                assert_eq!(cursor.raw_offset(), 4);
                Ok(())
            },
            profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document),
            ResourceLimits::default(),
            false,
        );
        plan.read_bytes(
            AssetPath::new("prefix.txt").unwrap(),
            b"a\r\n\n\xff\x00binary",
            ImportOperationControl::default(),
        )
        .unwrap();
    }

    #[test]
    fn record_cursor_keeps_current_record_on_callback_panic_and_conformance_failure() {
        let plan = request(
            |context| {
                let mut cursor = context
                    .text_input_record_cursor(
                        context.diagnostic_source(),
                        text_options(TextDecodingMode::RejectInvalid),
                    )?
                    .unwrap();
                assert!(
                    catch_unwind(AssertUnwindSafe(|| {
                        cursor.with_next_record(context, |_, _, _| -> ParseResult<()> {
                            panic!("record callback panic")
                        })
                    }))
                    .is_err()
                );
                assert_eq!(cursor.raw_offset(), 0);
                cursor
                    .with_next_record(context, |_, input, _| {
                        assert_eq!(input.text(), "a\n");
                        Ok(())
                    })?
                    .unwrap()
                    .unwrap();
                assert_eq!(cursor.raw_offset(), 2);
                for _ in 0..2 {
                    let violation = cursor
                        .with_next_record(context, |_, _, _| -> ParseResult<()> {
                            panic!("invalid text cannot reach the callback")
                        })?
                        .unwrap_err();
                    assert_eq!(violation.kind(), TextConformanceViolationKind::InvalidUtf8);
                    assert_eq!(
                        violation.raw_range(),
                        Some(DiagnosticByteRange::new(2, 3).unwrap())
                    );
                    assert_eq!(cursor.raw_offset(), 2);
                }
                Ok(())
            },
            profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document),
            ResourceLimits::default(),
            false,
        );
        plan.read_bytes(
            AssetPath::new("transaction.txt").unwrap(),
            b"a\n\xff\n",
            ImportOperationControl::default(),
        )
        .unwrap();
    }

    #[test]
    fn bounded_cursor_does_not_consume_crlf_outside_its_source_range() {
        let plan = request(
            |context| {
                let mut cursor = context
                    .text_input_record_cursor(
                        context.diagnostic_source(),
                        text_options(TextDecodingMode::RejectInvalid)
                            .with_raw_base(2)
                            .with_raw_end(4),
                    )?
                    .unwrap();
                cursor
                    .with_next_record(context, |_, input, _| {
                        let line = input.lines().next().unwrap();
                        assert_eq!(line.text(), "x");
                        assert_eq!(line.newline(), Some(TextNewline::Cr));
                        assert_eq!(
                            line.raw_record_range(),
                            DiagnosticByteRange::new(2, 4).unwrap()
                        );
                        Ok(())
                    })?
                    .unwrap()
                    .unwrap();
                assert!(
                    cursor
                        .with_next_record(context, |_, _, _| -> ParseResult<()> {
                            panic!("an exhausted cursor cannot invoke the callback")
                        })?
                        .unwrap()
                        .is_none()
                );
                assert_eq!(cursor.raw_offset(), 4);
                Ok(())
            },
            profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document),
            ResourceLimits::default(),
            false,
        );
        plan.read_bytes(
            AssetPath::new("bounded.txt").unwrap(),
            b"__x\r\n\xff",
            ImportOperationControl::default(),
        )
        .unwrap();
    }

    #[test]
    fn record_cursor_rejects_overlong_ascii_before_decoding_or_allocating() {
        let limits = ResourceLimits {
            max_line_bytes: 4,
            ..ResourceLimits::default()
        };
        let plan = request(
            |context| {
                let mut cursor = context
                    .text_input_record_cursor(
                        context.diagnostic_source(),
                        text_options(TextDecodingMode::RejectInvalid),
                    )?
                    .unwrap();
                let _ = cursor.with_next_record(context, |_, _, _| -> ParseResult<()> {
                    panic!("an overlong record cannot invoke the callback")
                })?;
                panic!("the shared line bound must reject the record")
            },
            profile(TextBomPolicy::Accepted, TextLexicalMode::AsciiOnly),
            limits,
            false,
        );
        let failure = read_failure(&plan, b"\xef\xbb\xbfabcdefghijklmnopqrstuvwxyz");
        assert!(
            matches!(failure.cause(), ImportCause::Scope(abort) if matches!(
                abort.cause(), ScopeAbortCause::ResourceLimit { resource: "test-line", limit: 4 }
            ))
        );
        let decode = failure
            .ledger()
            .dimension(ImportDimension::DecodeWork)
            .unwrap();
        assert!(decode.consumed() <= 8);
        assert_storage_released(&failure);
    }

    fn conform_and_discard(context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        context
            .with_conformed_text_input(
                context.diagnostic_source(),
                text_options(TextDecodingMode::ReplaceInvalidUtf8),
                |context, input, recoveries| {
                    for line in input.lines() {
                        recoveries.discard_replacements(context, line.replacements())?;
                    }
                    Ok(())
                },
            )?
            .unwrap();
        Ok(())
    }

    #[test]
    fn cancellation_stops_each_real_text_pass_at_a_bounded_block() {
        let plan = request(
            conform_and_discard,
            profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document),
            ResourceLimits::default(),
            false,
        );
        for pass in [ScanPass::Planning, ScanPass::Building] {
            let mut bytes = vec![b'a'; 3 * TEXT_INPUT_WORK_CHUNK_BYTES + 8];
            bytes[TEXT_INPUT_WORK_CHUNK_BYTES - 1..TEXT_INPUT_WORK_CHUNK_BYTES + 3]
                .copy_from_slice(b"\xf0\x9f\x92\xa9");
            let token = CancellationToken::new();
            let probe = ScanProbeGuard::install(pass, token.clone());
            let failure = plan
                .read_bytes(
                    AssetPath::new("cancel.txt").unwrap(),
                    &bytes,
                    ImportOperationControl::default().with_cancellation(token),
                )
                .unwrap_err()
                .into_operation_failure()
                .unwrap();
            let endpoints = probe.endpoints();
            assert_eq!(endpoints.len(), 1);
            assert!(endpoints[0] <= TEXT_INPUT_WORK_CHUNK_BYTES);
            assert!(std::str::from_utf8(&bytes[..endpoints[0]]).is_ok());
            assert!(
                matches!(failure.cause(), ImportCause::Scope(abort) if matches!(
                    abort.cause(), ScopeAbortCause::Control(ControlCause::Cancelled { .. })
                ))
            );
            assert_storage_released(&failure);
        }
    }

    #[test]
    fn batch_work_admission_rejects_before_text_construction() {
        let limits = ResourceLimits {
            max_decode_work: TEXT_INPUT_WORK_CHUNK_BYTES as u64 - 1,
            ..ResourceLimits::default()
        };
        let plan = request(
            conform_and_discard,
            profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document),
            limits,
            false,
        );
        let failure = read_failure(&plan, &vec![b'a'; 2 * TEXT_INPUT_WORK_CHUNK_BYTES]);
        assert!(
            matches!(failure.cause(), ImportCause::Scope(abort) if matches!(
                abort.cause(), ScopeAbortCause::Ledger(_)
            ))
        );
        assert_storage_released(&failure);
        assert_eq!(
            failure
                .ledger()
                .dimension(ImportDimension::DecodedTextBytes)
                .map_or(0, |evidence| evidence.peak_live_bytes()),
            0
        );
    }

    #[test]
    fn text_limits_reject_decoded_growth_lines_and_index_before_allocation() {
        let cases = [
            (
                ResourceLimits {
                    max_decoded_utf8_bytes: 3,
                    ..ResourceLimits::default()
                },
                b"a\xff".as_slice(),
                "test-decoded",
            ),
            (
                ResourceLimits {
                    max_line_bytes: 3,
                    ..ResourceLimits::default()
                },
                b"a\xff".as_slice(),
                "test-line",
            ),
            (
                ResourceLimits {
                    max_line_index_bytes: 1,
                    ..ResourceLimits::default()
                },
                b"a".as_slice(),
                "test-line-index",
            ),
        ];
        for (limits, bytes, resource) in cases {
            let plan = request(
                conform_and_discard,
                profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document),
                limits,
                false,
            );
            let failure = read_failure(&plan, bytes);
            assert!(
                matches!(failure.cause(), ImportCause::Scope(abort) if matches!(
                    abort.cause(), ScopeAbortCause::ResourceLimit { resource: actual, .. } if *actual == resource
                ))
            );
            assert_storage_released(&failure);
            assert_eq!(
                failure
                    .ledger()
                    .dimension(ImportDimension::DecodedTextBytes)
                    .map_or(0, |evidence| evidence.peak_live_bytes()),
                0,
            );
        }
    }

    #[test]
    fn cursor_enforces_the_complete_selected_raw_limit_before_iteration() {
        let plan = request(
            |context| {
                let _ = context.text_input_record_cursor(
                    context.diagnostic_source(),
                    text_options(TextDecodingMode::RejectInvalid).with_raw_limit("selected-raw", 1),
                )?;
                panic!("a short record cannot bypass the selected raw bound")
            },
            profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document),
            ResourceLimits::default(),
            false,
        );
        let failure = read_failure(&plan, b"a\nb\n");
        assert!(
            matches!(failure.cause(), ImportCause::Scope(abort) if matches!(
                abort.cause(), ScopeAbortCause::ResourceLimit { resource: "selected-raw", limit: 1 }
            ))
        );
        assert_eq!(
            failure
                .ledger()
                .dimension(ImportDimension::DecodeWork)
                .map_or(0, |evidence| evidence.consumed()),
            0,
        );
        assert_storage_released(&failure);
    }

    #[test]
    fn line_index_allocation_failure_releases_all_text_storage() {
        let plan = request(
            |context| {
                crate::scope::inject_next_metered_allocation_failure();
                conform_and_discard(context)
            },
            profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document),
            ResourceLimits::default(),
            false,
        );
        let failure = read_failure(&plan, b"a");
        assert!(
            matches!(failure.cause(), ImportCause::Scope(abort) if matches!(
                abort.cause(), ScopeAbortCause::Allocation { resource: "test-line-index" }
            ))
        );
        assert_storage_released(&failure);
        assert!(failure.diagnostics().is_empty());
    }

    #[test]
    fn unclassified_replacement_and_bom_obligations_reject_success() {
        for (bom_policy, bytes, code) in [
            (
                TextBomPolicy::Forbidden,
                b"\xff".as_slice(),
                "text-input-replacement-unclassified",
            ),
            (
                TextBomPolicy::AcceptedWithDiagnostic,
                b"\xef\xbb\xbfa",
                "text-input-bom-diagnostic-unclassified",
            ),
        ] {
            let plan = request(
                |context| {
                    context
                        .with_conformed_text_input(
                            context.diagnostic_source(),
                            text_options(TextDecodingMode::ReplaceInvalidUtf8),
                            |_, _, _| Ok(()),
                        )?
                        .unwrap();
                    Ok(())
                },
                profile(bom_policy, TextLexicalMode::Utf8Document),
                ResourceLimits::default(),
                false,
            );
            let failure = read_failure(&plan, bytes);
            assert!(
                matches!(failure.cause(), ImportCause::Scope(abort) if matches!(
                    abort.cause(), ScopeAbortCause::DescriptorContract { code: actual } if *actual == code
                ))
            );
            assert_storage_released(&failure);
        }
    }

    #[test]
    fn replacement_recovery_requires_caller_authority() {
        let plan = request(
            |context| {
                context
                    .with_conformed_text_input(
                        context.diagnostic_source(),
                        text_options(TextDecodingMode::ReplaceInvalidUtf8),
                        |context, input, recoveries| {
                            let line = input.lines().next().unwrap();
                            recoveries.record_format_recovery(
                                context,
                                &line.replacements()[0],
                                DiagnosticCode::new("test.text.replaced").unwrap(),
                                format_args!("semantic replacement"),
                            )
                        },
                    )?
                    .unwrap();
                Ok(())
            },
            profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document),
            ResourceLimits::default(),
            false,
        );
        let failure = read_failure(&plan, b"\xff");
        assert!(
            matches!(failure.cause(), ImportCause::Scope(abort) if matches!(
                abort.cause(), ScopeAbortCause::FormatRecoveryRejectedByConformance { .. }
            ))
        );
        assert_storage_released(&failure);
    }

    #[test]
    fn conformance_retains_precise_violation_kinds_and_raw_ranges() {
        let utf8 = profile(TextBomPolicy::Forbidden, TextLexicalMode::Utf8Document);
        let ascii = profile(TextBomPolicy::Accepted, TextLexicalMode::AsciiOnly);
        for (profile, bytes, kind, start, end) in [
            (
                &utf8,
                b"\xef\xbb\xbfa".as_slice(),
                TextConformanceViolationKind::ForbiddenBom,
                0,
                3,
            ),
            (
                &utf8,
                b"a\xff",
                TextConformanceViolationKind::InvalidUtf8,
                1,
                2,
            ),
            (
                &utf8,
                b"a\x00",
                TextConformanceViolationKind::ForbiddenControl,
                1,
                2,
            ),
            (
                &utf8,
                b"a\xc2\x85",
                TextConformanceViolationKind::ForbiddenControl,
                1,
                3,
            ),
            (
                &ascii,
                b"a\xc3\xa9",
                TextConformanceViolationKind::NonAscii,
                1,
                2,
            ),
        ] {
            let violation =
                check_text_input_conformance(profile, bytes, TextDecodingMode::RejectInvalid)
                    .unwrap_err();
            assert_eq!(violation.kind(), kind);
            assert_eq!(
                violation.raw_range(),
                Some(DiagnosticByteRange::new(start, end).unwrap())
            );
        }
    }
}
